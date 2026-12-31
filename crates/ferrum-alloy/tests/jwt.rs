//! JWT/JWKS verification against a real local JWKS endpoint.

#![cfg(feature = "jwt")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::response::IntoResponse;
use axum::routing::get;
use ferrum_alloy::config::{AlloyConfig, JwtSettings};
use ferrum_alloy::jwt::{JwtVerifier, Principal};
use http::{Request, StatusCode};
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use rcgen::{KeyPair, PKCS_ECDSA_P256_SHA256, PKCS_ECDSA_P384_SHA384, PKCS_ED25519};
use rustls_pki_types::PrivatePkcs1KeyDer;
use rustls_pki_types::pem::PemObject;
use serde_json::{Value, json};
use tower::ServiceExt;

fn b64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = match chunk.len() {
            3 => (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]),
            2 => (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8),
            _ => u32::from(chunk[0]) << 16,
        };
        let symbols = [(n >> 18) & 63, (n >> 12) & 63, (n >> 6) & 63, n & 63];
        for symbol in &symbols[..chunk.len() + 1] {
            out.push(ALPHABET[*symbol as usize] as char);
        }
    }
    out
}

struct SigningKey {
    kid: String,
    pair: KeyPair,
    /// `ES256` (P-256), `ES384` (P-384), or `EdDSA` (Ed25519).
    alg: Algorithm,
}

impl SigningKey {
    /// A P-256 key for `ES256`.
    fn new(kid: &str) -> Self {
        Self {
            kid: kid.into(),
            pair: KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap(),
            alg: Algorithm::ES256,
        }
    }

    /// A P-384 key for `ES384`.
    fn p384(kid: &str) -> Self {
        Self {
            kid: kid.into(),
            pair: KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap(),
            alg: Algorithm::ES384,
        }
    }

    /// An Ed25519 key for `EdDSA`.
    fn ed25519(kid: &str) -> Self {
        Self {
            kid: kid.into(),
            pair: KeyPair::generate_for(&PKCS_ED25519).unwrap(),
            alg: Algorithm::EdDSA,
        }
    }

    fn jwk(&self) -> Value {
        if self.alg == Algorithm::EdDSA {
            let raw = self.pair.public_key_raw();
            assert_eq!(raw.len(), 32, "Ed25519 public key");
            return json!({
                "kty": "OKP", "crv": "Ed25519", "use": "sig", "alg": "EdDSA", "kid": self.kid,
                "x": b64url(raw),
            });
        }
        let (crv, alg, len) = match self.alg {
            Algorithm::ES384 => ("P-384", "ES384", 48),
            _ => ("P-256", "ES256", 32),
        };
        let raw = self.pair.public_key_raw();
        assert_eq!(raw.len(), 1 + 2 * len, "{crv} point");
        assert_eq!(raw[0], 4, "uncompressed {crv} point");
        json!({
            "kty": "EC", "crv": crv, "use": "sig", "alg": alg, "kid": self.kid,
            "x": b64url(&raw[1..=len]), "y": b64url(&raw[len + 1..]),
        })
    }

    /// The key's JWK with `fields` merged in; a `null` field is removed.
    fn jwk_with(&self, fields: &Value) -> Value {
        let mut jwk = self.jwk();
        let object = jwk.as_object_mut().unwrap();
        for (name, value) in fields.as_object().unwrap() {
            if value.is_null() {
                object.remove(name);
            } else {
                object.insert(name.clone(), value.clone());
            }
        }
        jwk
    }

    fn encoding_key(&self) -> EncodingKey {
        let der = self.pair.serialize_der();
        if self.alg == Algorithm::EdDSA {
            EncodingKey::from_ed_der(&der)
        } else {
            EncodingKey::from_ec_der(&der)
        }
    }

    fn sign(&self, claims: &Value, kid: Option<&str>) -> String {
        let mut header = Header::new(self.alg);
        header.kid = kid.map(str::to_owned);
        encode(&header, claims, &self.encoding_key()).unwrap()
    }

    /// Signs with a header adjusted by `mutate`, for header-policy tests.
    fn sign_with_header(
        &self,
        claims: &Value,
        kid: Option<&str>,
        mutate: impl FnOnce(&mut Header),
    ) -> String {
        let mut header = Header::new(self.alg);
        header.kid = kid.map(str::to_owned);
        mutate(&mut header);
        encode(&header, claims, &self.encoding_key()).unwrap()
    }
}

// A static RSA-2048 test key pair, generated nowhere at test time. Both
// halves are jsonwebtoken 11.1.0's own test fixtures: the private key is
// `tests/rsa/private_rsa_key_pkcs1.pem`, and the modulus is the `n` that its
// `rsa_modulus_exponent` test pairs with that file (the exponent is `AQAB`).
// Test material only; it protects nothing.
const RSA_PKCS1_PEM: &str = "-----BEGIN RSA PRIVATE KEY-----
MIIEpAIBAAKCAQEAyRE6rHuNR0QbHO3H3Kt2pOKGVhQqGZXInOduQNxXzuKlvQTL
UTv4l4sggh5/CYYi/cvI+SXVT9kPWSKXxJXBXd/4LkvcPuUakBoAkfh+eiFVMh2V
rUyWyj3MFl0HTVF9KwRXLAcwkREiS3npThHRyIxuy0ZMeZfxVL5arMhw1SRELB8H
oGfG/AtH89BIE9jDBHZ9dLelK9a184zAf8LwoPLxvJb3Il5nncqPcSfKDDodMFBI
Mc4lQzDKL5gvmiXLXB1AGLm8KBjfE8s3L5xqi+yUod+j8MtvIj812dkS4QMiRVN/
by2h3ZY8LYVGrqZXZTcgn2ujn8uKjXLZVD5TdQIDAQABAoIBAHREk0I0O9DvECKd
WUpAmF3mY7oY9PNQiu44Yaf+AoSuyRpRUGTMIgc3u3eivOE8ALX0BmYUO5JtuRNZ
Dpvt4SAwqCnVUinIf6C+eH/wSurCpapSM0BAHp4aOA7igptyOMgMPYBHNA1e9A7j
E0dCxKWMl3DSWNyjQTk4zeRGEAEfbNjHrq6YCtjHSZSLmWiG80hnfnYos9hOr5Jn
LnyS7ZmFE/5P3XVrxLc/tQ5zum0R4cbrgzHiQP5RgfxGJaEi7XcgherCCOgurJSS
bYH29Gz8u5fFbS+Yg8s+OiCss3cs1rSgJ9/eHZuzGEdUZVARH6hVMjSuwvqVTFaE
8AgtleECgYEA+uLMn4kNqHlJS2A5uAnCkj90ZxEtNm3E8hAxUrhssktY5XSOAPBl
xyf5RuRGIImGtUVIr4HuJSa5TX48n3Vdt9MYCprO/iYl6moNRSPt5qowIIOJmIjY
2mqPDfDt/zw+fcDD3lmCJrFlzcnh0uea1CohxEbQnL3cypeLt+WbU6kCgYEAzSp1
9m1ajieFkqgoB0YTpt/OroDx38vvI5unInJlEeOjQ+oIAQdN2wpxBvTrRorMU6P0
7mFUbt1j+Co6CbNiw+X8HcCaqYLR5clbJOOWNR36PuzOpQLkfK8woupBxzW9B8gZ
mY8rB1mbJ+/WTPrEJy6YGmIEBkWylQ2VpW8O4O0CgYEApdbvvfFBlwD9YxbrcGz7
MeNCFbMz+MucqQntIKoKJ91ImPxvtc0y6e/Rhnv0oyNlaUOwJVu0yNgNG117w0g4
t/+Q38mvVC5xV7/cn7x9UMFk6MkqVir3dYGEqIl/OP1grY2Tq9HtB5iyG9L8NIam
QOLMyUqqMUILxdthHyFmiGkCgYEAn9+PjpjGMPHxL0gj8Q8VbzsFtou6b1deIRRA
2CHmSltltR1gYVTMwXxQeUhPMmgkMqUXzs4/WijgpthY44hK1TaZEKIuoxrS70nJ
4WQLf5a9k1065fDsFZD6yGjdGxvwEmlGMZgTwqV7t1I4X0Ilqhav5hcs5apYL7gn
PYPeRz0CgYALHCj/Ji8XSsDoF/MhVhnGdIs2P99NNdmo3R2Pv0CuZbDKMU559LJH
UvrKS8WkuWRDuKrz1W/EQKApFjDGpdqToZqriUFQzwy7mR3ayIiogzNtHcvbDHx8
oFnGY0OFksX/ye0/XGpy2SFxYRwGU98HPYeBvAQQrVjdkzfy7BmXQQ==
-----END RSA PRIVATE KEY-----
";

/// The public modulus of [`RSA_PKCS1_PEM`], base64url without padding.
const RSA_N: &str = "yRE6rHuNR0QbHO3H3Kt2pOKGVhQqGZXInOduQNxXzuKlvQTLUTv4l4sggh5_CYYi_cvI-SXVT9kP\
    WSKXxJXBXd_4LkvcPuUakBoAkfh-eiFVMh2VrUyWyj3MFl0HTVF9KwRXLAcwkREiS3npThHRyIxuy0ZMeZfxVL5a\
    rMhw1SRELB8HoGfG_AtH89BIE9jDBHZ9dLelK9a184zAf8LwoPLxvJb3Il5nncqPcSfKDDodMFBIMc4lQzDKL5gv\
    miXLXB1AGLm8KBjfE8s3L5xqi-yUod-j8MtvIj812dkS4QMiRVN_by2h3ZY8LYVGrqZXZTcgn2ujn8uKjXLZVD5TdQ";

/// The static RSA key's JWK, with `kid` and `alg` when given.
fn rsa_jwk(kid: Option<&str>, alg: Option<&str>) -> Value {
    let mut jwk = json!({ "kty": "RSA", "use": "sig", "n": RSA_N, "e": "AQAB" });
    if let Some(kid) = kid {
        jwk["kid"] = json!(kid);
    }
    if let Some(alg) = alg {
        jwk["alg"] = json!(alg);
    }
    jwk
}

/// A token signed with the static RSA key.
fn rsa_sign(alg: Algorithm, kid: Option<&str>) -> String {
    let pem = RSA_PKCS1_PEM.as_bytes();
    let der = PrivatePkcs1KeyDer::from_pem_slice(pem).unwrap();
    let mut header = Header::new(alg);
    header.kid = kid.map(str::to_owned);
    encode(
        &header,
        &claims(),
        &EncodingKey::from_rsa_der(der.secret_pkcs1_der()),
    )
    .unwrap()
}

/// The challenge sent with a rejected token.
const INVALID_TOKEN: &str = "Bearer error=\"invalid_token\"";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn claims() -> Value {
    json!({ "iss": "https://issuer.test", "aud": "orders-api", "sub": "user-1", "exp": now() + 300, "scope": "orders:read" })
}

struct Jwks {
    addr: SocketAddr,
    body: Arc<Mutex<String>>,
    /// `Cache-Control` sent with the JWKS, if any.
    cache_control: Arc<Mutex<Option<String>>>,
    /// Response status; set a 5xx to simulate an outage.
    status: Arc<Mutex<StatusCode>>,
    /// How long each response is held back.
    delay: Arc<Mutex<Duration>>,
    fetches: Arc<AtomicUsize>,
}

impl Jwks {
    fn serve(&self, keys: &[&SigningKey]) {
        *self.body.lock().unwrap() = key_set(keys);
    }

    /// Serves `jwks` as given, for JWK metadata tests.
    fn serve_jwks(&self, jwks: &[Value]) {
        *self.body.lock().unwrap() = json!({ "keys": jwks }).to_string();
    }

    /// Serves `body` in place of a key set.
    fn serve_body(&self, body: &str) {
        *self.body.lock().unwrap() = body.to_owned();
    }

    fn fetches(&self) -> usize {
        self.fetches.load(Ordering::SeqCst)
    }

    fn set_delay(&self, delay: Duration) {
        *self.delay.lock().unwrap() = delay;
    }

    /// Waits until the JWKS has been requested `count` times, for fetches
    /// that run in the background.
    async fn wait_for_fetches(&self, count: usize) {
        for _ in 0..500 {
            if self.fetches() >= count {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("expected {count} JWKS fetches, saw {}", self.fetches());
    }
}

fn key_set(keys: &[&SigningKey]) -> String {
    json!({ "keys": keys.iter().map(|k| k.jwk()).collect::<Vec<_>>() }).to_string()
}

async fn jwks_server(keys: &[&SigningKey]) -> Jwks {
    let body = Arc::new(Mutex::new(key_set(keys)));
    let cache_control = Arc::new(Mutex::new(None::<String>));
    let status = Arc::new(Mutex::new(StatusCode::OK));
    let delay = Arc::new(Mutex::new(Duration::ZERO));
    let fetches = Arc::new(AtomicUsize::new(0));
    let (b, c, s, d, f) = (
        Arc::clone(&body),
        Arc::clone(&cache_control),
        Arc::clone(&status),
        Arc::clone(&delay),
        Arc::clone(&fetches),
    );
    let app = Router::new().route(
        "/jwks",
        get(move || {
            let (b, c, s, d, f) = (
                Arc::clone(&b),
                Arc::clone(&c),
                Arc::clone(&s),
                Arc::clone(&d),
                Arc::clone(&f),
            );
            async move {
                f.fetch_add(1, Ordering::SeqCst);
                let delay = *d.lock().unwrap();
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let status = *s.lock().unwrap();
                let mut response = (status, b.lock().unwrap().clone()).into_response();
                if let Some(value) = c.lock().unwrap().clone() {
                    response
                        .headers_mut()
                        .insert(http::header::CACHE_CONTROL, value.parse().unwrap());
                }
                response
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });
    Jwks {
        addr,
        body,
        cache_control,
        status,
        delay,
        fetches,
    }
}

fn settings(jwks: SocketAddr, refresh_ms: u64) -> JwtSettings {
    let mut jwt = JwtSettings::new("https://issuer.test", vec!["orders-api".into()]);
    jwt.algorithms = vec!["ES256".into()];
    jwt.jwks_url = Some(format!("http://127.0.0.1:{}/jwks", jwks.port()));
    jwt.jwks_min_refresh_interval_ms = refresh_ms;
    jwt.jwks_max_age_ms = 300_000;
    jwt.jwks_max_stale_ms = 300_000;
    jwt.jwks_max_bytes = 64 * 1024;
    jwt.jwks_timeout_ms = 2_000;
    jwt.leeway_seconds = 0;
    jwt
}

/// `settings` that also remember verified tokens.
fn remembering(jwks: SocketAddr, refresh_ms: u64) -> JwtSettings {
    let mut jwt = settings(jwks, refresh_ms);
    jwt.max_remembered_tokens = 1_024;
    jwt
}

fn protected(verifier: &JwtVerifier) -> Router {
    Router::new()
        .route(
            "/me",
            get(|principal: Principal| async move { principal.subject.unwrap_or_default() }),
        )
        .route_layer(verifier.layer())
}

async fn call(router: &Router, token: Option<&str>) -> (StatusCode, String, http::HeaderMap) {
    let mut request = Request::get("/me");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned(), headers)
}

#[tokio::test]
async fn valid_tokens_are_accepted_and_invalid_ones_rejected() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap();
    let router = protected(&verifier);

    let (status, body, _) = call(&router, Some(&key.sign(&claims(), Some("k1")))).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, "user-1");

    let (status, _, headers) = call(&router, None).await;
    assert_eq!(status, 401);
    assert_eq!(headers["www-authenticate"], "Bearer");

    let mut expired = claims();
    expired["exp"] = json!(now() - 10);
    let mut wrong_aud = claims();
    wrong_aud["aud"] = json!("billing-api");
    let mut wrong_iss = claims();
    wrong_iss["iss"] = json!("https://evil.test");
    let mut no_exp = claims();
    no_exp.as_object_mut().unwrap().remove("exp");
    // Wrongly typed registered claims are refused, never skipped.
    let mut numeric_aud = claims();
    numeric_aud["aud"] = json!(1234);
    let mut numeric_iss = claims();
    numeric_iss["iss"] = json!(1234);
    let mut string_exp = claims();
    string_exp["exp"] = json!((now() + 300).to_string());
    let mut string_nbf = claims();
    string_nbf["nbf"] = json!(now().to_string());
    let mut numeric_sub = claims();
    numeric_sub["sub"] = json!(42);
    let mut null_sub = claims();
    null_sub["sub"] = Value::Null;
    for (name, claims) in [
        ("expired", expired),
        ("audience", wrong_aud),
        ("issuer", wrong_iss),
        ("no exp", no_exp),
        ("numeric audience", numeric_aud),
        ("numeric issuer", numeric_iss),
        ("string exp", string_exp),
        ("string nbf", string_nbf),
        ("numeric subject", numeric_sub),
        ("null subject", null_sub),
    ] {
        let (status, _, headers) = call(&router, Some(&key.sign(&claims, Some("k1")))).await;
        assert_eq!(status, 401, "{name}");
        assert_eq!(
            headers["www-authenticate"], "Bearer error=\"invalid_token\"",
            "{name}"
        );
    }

    // A token signed by a different key with the same kid.
    let impostor = SigningKey::new("k1");
    let (status, _, _) = call(&router, Some(&impostor.sign(&claims(), Some("k1")))).await;
    assert_eq!(status, 401);
    assert_eq!(jwks.fetches.load(Ordering::SeqCst), 1, "keys are cached");
}

/// `sub` is optional: a token without one authenticates, with no subject.
#[tokio::test]
async fn a_token_without_a_subject_is_accepted() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap();
    let router = Router::new()
        .route(
            "/me",
            get(|principal: Principal| async move {
                format!("{:?} {:?}", principal.subject, principal.scopes)
            }),
        )
        .route_layer(verifier.layer());
    let mut anonymous = claims();
    anonymous.as_object_mut().unwrap().remove("sub");
    let (status, body, _) = call(&router, Some(&key.sign(&anonymous, Some("k1")))).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, r#"None ["orders:read"]"#);
}

async fn call_with(router: &Router, authorization: &[&str]) -> (StatusCode, http::HeaderMap) {
    let mut request = Request::get("/me");
    for value in authorization {
        request = request.header("authorization", *value);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    (response.status(), response.headers().clone())
}

/// JWT verification reads the request's only `Authorization` header, with a
/// case-insensitive `Bearer` scheme and a trimmed credential. Several
/// `Authorization` headers are refused with `invalid_request` before any is
/// verified (management and diagnostic retrieval refuse them too), and an
/// empty credential is no credential.
#[tokio::test]
async fn exactly_one_bearer_authorization_header_is_verified() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let router = protected(&JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap());
    let token = key.sign(&claims(), Some("k1"));
    let bearer = format!("Bearer {token}");
    let lower = format!("bearer {token}");
    let padded = format!("Bearer   {token}");
    let basic = format!("Basic {token}");

    for value in [&bearer, &lower, &padded] {
        assert_eq!(call_with(&router, &[value]).await.0, 200, "{value:.10}");
    }
    let (status, headers) = call_with(&router, &[&basic]).await;
    assert_eq!(status, 401, "only the bearer scheme");
    assert_eq!(headers["www-authenticate"], "Bearer", "reported as missing");
    for empty in ["Bearer", "Bearer ", "Bearer    "] {
        let (status, headers) = call_with(&router, &[empty]).await;
        assert_eq!(status, 401, "{empty:?}");
        assert_eq!(
            headers["www-authenticate"], "Bearer",
            "{empty:?} is missing"
        );
    }

    let invalid_request = "Bearer error=\"invalid_request\"";
    for pair in [
        [bearer.as_str(), "Bearer not-a-token"],
        ["Bearer not-a-token", bearer.as_str()],
        [bearer.as_str(), bearer.as_str()],
        [basic.as_str(), bearer.as_str()],
        [bearer.as_str(), basic.as_str()],
    ] {
        let (status, headers) = call_with(&router, &pair).await;
        assert_eq!(status, 401, "several Authorization headers are refused");
        assert_eq!(headers["www-authenticate"], invalid_request);
    }
}

#[tokio::test]
async fn algorithm_confusion_and_unsigned_tokens_are_rejected() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let router = protected(&JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap());

    let payload = b64url(claims().to_string().as_bytes());
    let none = format!("{}.{payload}.", b64url(br#"{"alg":"none","typ":"JWT"}"#));
    assert_eq!(call(&router, Some(&none)).await.0, 401);

    // HS256 signed with the public key bytes (classic RS/HS confusion shape).
    let mut header = Header::new(Algorithm::HS256);
    header.kid = Some("k1".into());
    let hs = encode(
        &header,
        &claims(),
        &EncodingKey::from_secret(key.pair.public_key_raw()).unwrap(),
    )
    .unwrap();
    assert_eq!(call(&router, Some(&hs)).await.0, 401);

    assert_eq!(call(&router, Some("not.a.token")).await.0, 401);
    assert_eq!(call(&router, Some(&"a".repeat(20_000))).await.0, 401);
}

#[tokio::test]
async fn unknown_kids_refresh_at_most_once_per_interval() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let router = protected(&JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap());
    assert_eq!(
        call(&router, Some(&key.sign(&claims(), Some("k1"))))
            .await
            .0,
        200
    );
    for i in 0..10 {
        let (status, _, _) = call(
            &router,
            Some(&key.sign(&claims(), Some(&format!("unknown-{i}")))),
        )
        .await;
        assert_eq!(status, 401);
    }
    assert_eq!(
        jwks.fetches.load(Ordering::SeqCst),
        1,
        "unknown kids cannot force refresh floods"
    );
}

#[tokio::test]
async fn rotated_keys_are_picked_up_after_the_refresh_interval() {
    let old = SigningKey::new("old");
    let jwks = jwks_server(&[&old]).await;
    let router = protected(&JwtVerifier::new(&settings(jwks.addr, 50)).unwrap());
    assert_eq!(
        call(&router, Some(&old.sign(&claims(), Some("old"))))
            .await
            .0,
        200
    );

    let new = SigningKey::new("new");
    *jwks.body.lock().unwrap() = json!({ "keys": [new.jwk()] }).to_string();
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let (status, body, _) = call(&router, Some(&new.sign(&claims(), Some("new")))).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(jwks.fetches.load(Ordering::SeqCst), 2);
}

/// A verifier with a short key-set lifetime for the expiry tests.
fn short_lived(jwks: SocketAddr, max_age_ms: u64, max_stale_ms: u64) -> JwtVerifier {
    aging(
        settings(jwks, max_age_ms.min(500)),
        max_age_ms,
        max_stale_ms,
    )
}

/// The verifier `config` describes, with this key-set lifetime.
fn aging(mut config: JwtSettings, max_age_ms: u64, max_stale_ms: u64) -> JwtVerifier {
    config.jwks_max_age_ms = max_age_ms;
    config.jwks_max_stale_ms = max_stale_ms;
    JwtVerifier::new(&config).unwrap()
}

async fn status_of(verifier: &JwtVerifier, token: &str) -> StatusCode {
    call(&protected(verifier), Some(token)).await.0
}

#[tokio::test]
async fn removed_keys_stop_verifying_after_the_max_age() {
    let old = SigningKey::new("old");
    let jwks = jwks_server(&[&old]).await;
    let verifier = short_lived(jwks.addr, 2_000, 0);
    let token = || old.sign(&claims(), Some("old"));
    assert_eq!(status_of(&verifier, &token()).await, 200);

    // The issuer retires `old`. Within the max age the cached set is used.
    let new = SigningKey::new("new");
    jwks.serve(&[&new]);
    assert_eq!(status_of(&verifier, &token()).await, 200);
    assert_eq!(jwks.fetches(), 1, "fresh keys are cached");

    // After the max age, the known kid alone forces revalidation, and the
    // removed key is no longer trusted.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(status_of(&verifier, &token()).await, 401);
    assert_eq!(jwks.fetches(), 2, "expired keys are revalidated");
    for _ in 0..3 {
        assert_eq!(status_of(&verifier, &token()).await, 401);
    }
    let fresh = new.sign(&claims(), Some("new"));
    assert_eq!(status_of(&verifier, &fresh).await, 200);
    assert_eq!(jwks.fetches(), 2, "the refreshed set is cached again");
}

/// One of two keys is removed, or marked as no longer for signatures. A token
/// it signed is refused after the refresh although it verified repeatedly,
/// and the other key goes on.
#[tokio::test]
async fn a_withdrawn_key_ends_the_repeated_use_of_its_tokens() {
    for removed in [true, false] {
        let (gone, kept) = (SigningKey::new("gone"), SigningKey::new("kept"));
        let jwks = jwks_server(&[&gone, &kept]).await;
        let verifier = aging(remembering(jwks.addr, 500), 2_000, 0);
        let gone_token = gone.sign(&claims(), Some("gone"));
        let kept_token = kept.sign(&claims(), Some("kept"));
        for _ in 0..3 {
            assert_eq!(status_of(&verifier, &gone_token).await, 200);
            assert_eq!(status_of(&verifier, &kept_token).await, 200);
        }
        let mut withdrawn = gone.jwk();
        withdrawn["use"] = json!("enc");
        if removed {
            jwks.serve(&[&kept]);
        } else {
            jwks.serve_jwks(&[withdrawn, kept.jwk()]);
        }
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        for _ in 0..3 {
            assert_eq!(status_of(&verifier, &gone_token).await, 401);
            assert_eq!(status_of(&verifier, &kept_token).await, 200);
        }
    }
}

#[tokio::test]
async fn a_replaced_key_with_the_same_kid_is_picked_up_after_the_max_age() {
    let first = SigningKey::new("k1");
    let jwks = jwks_server(&[&first]).await;
    let verifier = short_lived(jwks.addr, 2_000, 0);
    let first_token = first.sign(&claims(), Some("k1"));
    assert_eq!(status_of(&verifier, &first_token).await, 200);

    let second = SigningKey::new("k1");
    jwks.serve(&[&second]);
    let second_token = second.sign(&claims(), Some("k1"));
    assert_eq!(status_of(&verifier, &second_token).await, 401, "cached");
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(status_of(&verifier, &second_token).await, 200);
    assert_eq!(status_of(&verifier, &first_token).await, 401);
    assert_eq!(jwks.fetches(), 2);
}

#[tokio::test]
async fn cache_control_max_age_shortens_but_never_extends_the_lifetime() {
    // (Cache-Control, configured max age ms, refresh interval ms, sleep ms)
    for (cache_control, max_age_ms, refresh_ms, sleep_ms) in [
        // max-age=1 under a 60 s maximum: revalidated after 1 s.
        ("public, max-age=1", 60_000, 20, 1_300),
        // max-age=3600 over a 2 s maximum: the maximum wins.
        ("max-age=3600", 2_000, 20, 2_500),
        // no-store: bounded below by the 250 ms refresh interval.
        ("no-store", 60_000, 250, 600),
    ] {
        let old = SigningKey::new("old");
        let jwks = jwks_server(&[&old]).await;
        *jwks.cache_control.lock().unwrap() = Some(cache_control.into());
        let mut config = settings(jwks.addr, refresh_ms);
        config.jwks_max_age_ms = max_age_ms;
        config.jwks_max_stale_ms = 0;
        let verifier = JwtVerifier::new(&config).unwrap();
        let token = old.sign(&claims(), Some("old"));
        assert_eq!(status_of(&verifier, &token).await, 200, "{cache_control}");
        jwks.serve(&[&SigningKey::new("new")]);
        tokio::time::sleep(Duration::from_millis(sleep_ms)).await;
        assert_eq!(status_of(&verifier, &token).await, 401, "{cache_control}");
        assert_eq!(jwks.fetches(), 2, "{cache_control}");
    }
}

#[tokio::test]
async fn failed_refreshes_serve_stale_keys_only_within_the_grace_period() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = short_lived(jwks.addr, 300, 1_500);
    let token = || key.sign(&claims(), Some("k1"));
    assert_eq!(status_of(&verifier, &token()).await, 200);

    // Expired but within the grace period: the stale set keeps verifying
    // while the background refresh fails.
    *jwks.status.lock().unwrap() = StatusCode::INTERNAL_SERVER_ERROR;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(status_of(&verifier, &token()).await, 200);
    jwks.wait_for_fetches(2).await;
    assert_eq!(status_of(&verifier, &token()).await, 200);

    // Past max age + grace: fail closed with 503.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let (status, body, _) = call(&protected(&verifier), Some(&token())).await;
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("auth-unavailable"), "{body}");

    // The issuer recovers: the next request refreshes and succeeds.
    *jwks.status.lock().unwrap() = StatusCode::OK;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(status_of(&verifier, &token()).await, 200);
}

#[tokio::test]
async fn a_zero_grace_period_fails_closed_at_the_max_age() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = short_lived(jwks.addr, 300, 0);
    let token = key.sign(&claims(), Some("k1"));
    assert_eq!(status_of(&verifier, &token).await, 200);
    *jwks.status.lock().unwrap() = StatusCode::SERVICE_UNAVAILABLE;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(status_of(&verifier, &token).await, 503);
}

#[tokio::test]
async fn stale_keys_answer_known_kids_without_waiting_for_a_slow_refresh() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let mut config = settings(jwks.addr, 20);
    config.jwks_max_age_ms = 300;
    config.jwks_max_stale_ms = 60_000;
    config.jwks_timeout_ms = 30_000;
    let verifier = JwtVerifier::new(&config).unwrap();
    let token = key.sign(&claims(), Some("k1"));
    assert_eq!(status_of(&verifier, &token).await, 200);

    // The JWKS becomes very slow and the cached set goes stale.
    jwks.set_delay(Duration::from_secs(20));
    tokio::time::sleep(Duration::from_millis(500)).await;
    for _ in 0..5 {
        let request = status_of(&verifier, &token);
        let answered = tokio::time::timeout(Duration::from_secs(5), request).await;
        assert_eq!(
            answered.expect("a known kid does not wait for the refresh"),
            200
        );
    }
    jwks.wait_for_fetches(2).await;
    assert_eq!(jwks.fetches(), 2, "one background refresh");
}

#[tokio::test]
async fn a_refresh_outlives_the_caller_that_started_it() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    jwks.set_delay(Duration::from_millis(1_000));
    // A long refresh interval: an attempt that was never recorded would lock
    // every caller out for a minute.
    let verifier = JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap();
    let token = key.sign(&claims(), Some("k1"));

    // The first caller gives up while the fetch is in flight.
    let gave_up = tokio::time::timeout(Duration::from_millis(100), verifier.verify(&token)).await;
    assert!(gave_up.is_err(), "the first caller was cancelled mid-fetch");

    // The fetch still completes and its keys are recorded for later callers.
    jwks.wait_for_fetches(1).await;
    tokio::time::sleep(Duration::from_millis(2_000)).await;
    let (status, body, _) = call(&protected(&verifier), Some(&token)).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(jwks.fetches(), 1, "the cancelled caller's refresh was kept");
}

#[tokio::test]
async fn a_slow_successful_refresh_is_used_even_past_its_lifetime() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    // Every fetch takes longer than the 100 ms key-set lifetime.
    jwks.set_delay(Duration::from_millis(700));
    let verifier = short_lived(jwks.addr, 100, 0);
    let token = key.sign(&claims(), Some("k1"));
    let (status, body, _) = call(&protected(&verifier), Some(&token)).await;
    assert_eq!(status, 200, "first fetch: {body}");
    let (status, body, _) = call(&protected(&verifier), Some(&token)).await;
    assert_eq!(status, 200, "revalidation: {body}");
    assert_eq!(jwks.fetches(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_requests_on_an_expired_set_refresh_once() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = short_lived(jwks.addr, 400, 0);
    let token = key.sign(&claims(), Some("k1"));
    verifier.verify(&token).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;

    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..32 {
        let (verifier, token) = (verifier.clone(), token.clone());
        tasks.spawn(async move { verifier.verify(&token).await.is_ok() });
    }
    while let Some(accepted) = tasks.join_next().await {
        assert!(accepted.unwrap());
    }
    assert_eq!(jwks.fetches(), 2, "one refresh for all callers");
}

#[tokio::test]
async fn kid_less_tokens_need_an_unambiguous_key_set() {
    let a = SigningKey::new("a");
    let single = jwks_server(&[&a]).await;
    let router = protected(&JwtVerifier::new(&settings(single.addr, 60_000)).unwrap());
    assert_eq!(call(&router, Some(&a.sign(&claims(), None))).await.0, 200);

    let b = SigningKey::new("b");
    let double = jwks_server(&[&a, &b]).await;
    let router = protected(&JwtVerifier::new(&settings(double.addr, 60_000)).unwrap());
    let (status, _, _) = call(&router, Some(&a.sign(&claims(), Some("a")))).await;
    assert_eq!(status, 200, "warm the cache");
    assert_eq!(call(&router, Some(&a.sign(&claims(), None))).await.0, 401);
}

#[tokio::test]
async fn expired_ambiguous_keys_are_refreshed_before_rejecting_a_kidless_token() {
    let a = SigningKey::new("a");
    let b = SigningKey::new("b");
    let jwks = jwks_server(&[&a, &b]).await;
    let verifier = short_lived(jwks.addr, 200, 0);
    let token = a.sign(&claims(), None);
    assert_eq!(
        status_of(&verifier, &a.sign(&claims(), Some("a"))).await,
        200
    );

    // The expired two-key set is ambiguous, but the issuer has since
    // removed one key, leaving a set that can verify tokens without `kid`.
    jwks.serve(&[&a]);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(status_of(&verifier, &token).await, 200);
    assert_eq!(jwks.fetches(), 2);
}

#[tokio::test]
async fn jwks_with_only_unusable_keys_returns_503() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[]).await;
    let mut unusable = key.jwk();
    unusable["use"] = json!("enc");
    *jwks.body.lock().unwrap() = json!({ "keys": [unusable] }).to_string();
    let router = protected(&JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap());

    let (status, body, _) = call(&router, Some(&key.sign(&claims(), Some("k1")))).await;
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("auth-unavailable"), "{body}");
}

#[tokio::test]
async fn jwks_outages_are_503_not_401() {
    let key = SigningKey::new("k1");
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let router = protected(&JwtVerifier::new(&settings(closed, 60_000)).unwrap());
    let (status, body, _) = call(&router, Some(&key.sign(&claims(), Some("k1")))).await;
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("auth-unavailable"));

    let big = jwks_server(&[&key]).await;
    *big.body.lock().unwrap() = format!("{{\"keys\":[],\"pad\":\"{}\"}}", "x".repeat(100_000));
    let router = protected(&JwtVerifier::new(&settings(big.addr, 60_000)).unwrap());
    assert_eq!(
        call(&router, Some(&key.sign(&claims(), Some("k1"))))
            .await
            .0,
        503,
        "oversized JWKS rejected"
    );
}

/// A verifier whose JWKS holds `key`'s JWK with `fields` merged in, and a
/// usable key under another kid. That key keeps the set from being empty,
/// so a rejected key yields 401 instead of the 503 of a set with no usable
/// key.
async fn with_decoy(key: &SigningKey, fields: &Value) -> Router {
    let jwks = jwks_server(&[]).await;
    jwks.serve_jwks(&[key.jwk_with(fields), SigningKey::new("decoy").jwk()]);
    protected(&JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap())
}

#[tokio::test]
async fn jwk_alg_use_and_key_ops_restrict_what_a_key_verifies() {
    let key = SigningKey::new("k1");
    let token = key.sign(&claims(), Some("k1"));
    let kidless = key.sign(&claims(), None);
    let accepted = [
        json!({ "use": null, "key_ops": ["verify"] }),
        json!({ "key_ops": ["verify"] }),
        json!({ "use": null, "alg": null }),
    ];
    for fields in &accepted {
        let (status, body, _) = call(&with_decoy(&key, fields).await, Some(&token)).await;
        assert_eq!(status, 200, "{fields}: {body}");
    }

    let rejected = [
        json!({ "alg": "ES384" }),
        json!({ "alg": "RS256" }),
        json!({ "alg": "HS256" }),
        json!({ "alg": "XS999" }),
        json!({ "use": null, "key_ops": ["encrypt"] }),
        json!({ "use": null, "key_ops": ["sign"] }),
        json!({ "use": null, "key_ops": [] }),
        json!({ "key_ops": ["encrypt"] }),
        json!({ "use": "enc" }),
    ];
    for fields in &rejected {
        let router = with_decoy(&key, fields).await;
        let (status, body, headers) = call(&router, Some(&token)).await;
        assert_eq!(status, 401, "{fields}: {body}");
        assert_eq!(headers["www-authenticate"], INVALID_TOKEN, "{fields}");
        // Without `kid`, the restricted key is no candidate either: only the
        // other key is, and it did not sign the token.
        let (status, body, _) = call(&router, Some(&kidless)).await;
        assert_eq!(status, 401, "{fields} without kid: {body}");
    }

    // A set whose only key may verify nothing has no usable key: 503.
    for fields in [
        json!({ "alg": "ES384" }),
        json!({ "use": null, "key_ops": ["encrypt"] }),
    ] {
        let jwks = jwks_server(&[]).await;
        jwks.serve_jwks(&[key.jwk_with(&fields)]);
        let router = protected(&JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap());
        let (status, body, _) = call(&router, Some(&token)).await;
        assert_eq!(status, 503, "{fields}: {body}");
    }
}

#[tokio::test]
async fn keys_sharing_a_kid_are_told_apart_by_algorithm() {
    let es256 = SigningKey::new("shared");
    let es384 = SigningKey::p384("shared");
    let verifier = |jwks: &Jwks| {
        let mut config = settings(jwks.addr, 60_000);
        config.algorithms = vec!["ES256".into(), "ES384".into()];
        JwtVerifier::new(&config).unwrap()
    };
    // In either order, each token verifies against the key bound to its
    // algorithm, not the first key with its kid.
    for order in [[&es384, &es256], [&es256, &es384]] {
        let jwks = jwks_server(&order).await;
        let router = protected(&verifier(&jwks));
        for key in [&es256, &es384] {
            for kid in [Some("shared"), None] {
                let (status, body, _) = call(&router, Some(&key.sign(&claims(), kid))).await;
                assert_eq!(status, 200, "{:?} with kid {kid:?}: {body}", key.alg);
            }
        }
        assert_eq!(jwks.fetches(), 1);
    }

    // Two keys under one kid that may both verify the token's algorithm are
    // ambiguous: neither is tried, not even the one that signed it.
    let twin = SigningKey::new("shared");
    let jwks = jwks_server(&[&twin, &es256]).await;
    let router = protected(&verifier(&jwks));
    let (status, body, _) = call(&router, Some(&es256.sign(&claims(), Some("shared")))).await;
    assert_eq!(status, 401, "{body}");
}

#[tokio::test]
async fn a_failed_refresh_reports_an_unknown_kid_as_unavailable() {
    let old = SigningKey::new("old");
    let rotated = SigningKey::new("new");
    let jwks = jwks_server(&[&old]).await;
    // No rate limit, so every unknown kid refreshes and nothing depends on
    // timing. The key set stays fresh for five minutes.
    let verifier = JwtVerifier::new(&settings(jwks.addr, 0)).unwrap();
    let known = || old.sign(&claims(), Some("old"));
    let unknown = || rotated.sign(&claims(), Some("new"));
    assert_eq!(status_of(&verifier, &known()).await, 200);

    // The JWKS breaks while the issuer starts signing with a rotated key.
    jwks.serve_body("upstream temporarily unavailable");
    let (status, body, _) = call(&protected(&verifier), Some(&unknown())).await;
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("auth-unavailable"), "{body}");
    assert_eq!(jwks.fetches(), 2, "the refresh was attempted");

    // A kid the cached set holds keeps verifying without a refresh.
    assert_eq!(status_of(&verifier, &known()).await, 200);
    assert_eq!(jwks.fetches(), 2);

    // The JWKS recovers without the kid: that answer is authoritative.
    jwks.serve(&[&old]);
    let (status, _, headers) = call(&protected(&verifier), Some(&unknown())).await;
    assert_eq!(status, 401);
    assert_eq!(headers["www-authenticate"], INVALID_TOKEN);
    assert_eq!(jwks.fetches(), 3);

    // Once the JWKS publishes the rotated key, it verifies.
    jwks.serve(&[&old, &rotated]);
    assert_eq!(status_of(&verifier, &unknown()).await, 200);
    assert_eq!(jwks.fetches(), 4);
}

#[tokio::test]
async fn a_jwks_with_no_usable_key_keeps_the_cached_keys_like_a_failed_refresh() {
    let old = SigningKey::new("old");
    let rotated = SigningKey::new("new");
    let mut unusable = rotated.jwk();
    unusable["use"] = json!("enc");
    let bodies = [
        json!({ "keys": [] }).to_string(),
        json!({ "keys": [unusable] }).to_string(),
    ];
    for body in bodies {
        let jwks = jwks_server(&[&old]).await;
        // No rate limit, so every unknown kid refreshes. The key set stays
        // fresh for five minutes.
        let verifier = JwtVerifier::new(&settings(jwks.addr, 0)).unwrap();
        let known = || old.sign(&claims(), Some("old"));
        let unknown = || rotated.sign(&claims(), Some("new"));
        assert_eq!(status_of(&verifier, &known()).await, 200, "{body}");

        // A 200 whose key set holds no usable key is an outage, not a
        // replacement key set.
        jwks.serve_body(&body);
        let (status, response, _) = call(&protected(&verifier), Some(&unknown())).await;
        assert_eq!(status, 503, "{body}: {response}");
        assert_eq!(jwks.fetches(), 2, "{body}: the refresh was attempted");

        // The cached keys survive it, exactly as they survive a 5xx.
        assert_eq!(status_of(&verifier, &known()).await, 200, "{body}");
        assert_eq!(jwks.fetches(), 2, "{body}: answered from the cache");
    }
}

#[tokio::test]
async fn a_rate_limited_retry_after_a_failed_refresh_stays_unavailable() {
    let old = SigningKey::new("old");
    let rotated = SigningKey::new("new");
    let jwks = jwks_server(&[&old]).await;
    let verifier = JwtVerifier::new(&settings(jwks.addr, 2_000)).unwrap();
    let unknown = || rotated.sign(&claims(), Some("new"));
    assert_eq!(
        status_of(&verifier, &old.sign(&claims(), Some("old"))).await,
        200
    );

    jwks.serve_body("upstream temporarily unavailable");
    tokio::time::sleep(Duration::from_millis(2_100)).await;
    assert_eq!(status_of(&verifier, &unknown()).await, 503);
    assert_eq!(jwks.fetches(), 2, "the refresh was attempted");
    // Within the interval, the failed refresh still decides: no fetch, and
    // still 503 rather than 401.
    assert_eq!(status_of(&verifier, &unknown()).await, 503);
    assert_eq!(jwks.fetches(), 2, "rate limited");
}

#[tokio::test]
async fn a_stale_set_with_a_failed_refresh_reports_an_unknown_kid_as_unavailable() {
    let old = SigningKey::new("old");
    let jwks = jwks_server(&[&old]).await;
    let verifier = short_lived(jwks.addr, 300, 60_000);
    assert_eq!(
        status_of(&verifier, &old.sign(&claims(), Some("old"))).await,
        200
    );

    // Stale, and the refresh an unknown kid waits for fails.
    *jwks.status.lock().unwrap() = StatusCode::INTERNAL_SERVER_ERROR;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let token = SigningKey::new("new").sign(&claims(), Some("new"));
    let (status, body, _) = call(&protected(&verifier), Some(&token)).await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(jwks.fetches(), 2);
    // The stale set still verifies the kid it holds.
    assert_eq!(
        status_of(&verifier, &old.sign(&claims(), Some("old"))).await,
        200
    );
}

#[tokio::test]
async fn an_ambiguous_match_is_401_even_while_refreshes_fail() {
    let es256 = SigningKey::new("shared");
    let twin = SigningKey::new("shared");
    let jwks = jwks_server(&[&twin, &es256]).await;
    let verifier = short_lived(jwks.addr, 300, 60_000);
    let token = es256.sign(&claims(), Some("shared"));
    assert_eq!(status_of(&verifier, &token).await, 401);

    // The stale set is ambiguous, so the request waits for the refresh,
    // which fails. Ambiguity is a key-set problem, not an outage.
    *jwks.status.lock().unwrap() = StatusCode::INTERNAL_SERVER_ERROR;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let (status, _, headers) = call(&protected(&verifier), Some(&token)).await;
    assert_eq!(status, 401);
    assert_eq!(headers["www-authenticate"], INVALID_TOKEN);
    assert_eq!(jwks.fetches(), 2, "the stale set was revalidated");
}

#[tokio::test]
async fn rsa_keys_are_bound_to_their_declared_scheme() {
    let jwks = jwks_server(&[]).await;
    let mut config = settings(jwks.addr, 0);
    config.algorithms = vec!["RS256".into(), "PS256".into()];
    // (declared `alg`, RS256 status, PS256 status). Without `alg`, an RSA
    // key verifies every allowlisted RSA scheme.
    for (declared, rs256, ps256) in [
        (Some("RS256"), 200, 401),
        (Some("PS256"), 401, 200),
        (None, 200, 200),
    ] {
        jwks.serve_jwks(&[rsa_jwk(Some("rsa"), declared)]);
        let verifier = JwtVerifier::new(&config).unwrap();
        for (alg, expected) in [(Algorithm::RS256, rs256), (Algorithm::PS256, ps256)] {
            let token = rsa_sign(alg, Some("rsa"));
            let (status, body, _) = call(&protected(&verifier), Some(&token)).await;
            assert_eq!(status, expected, "{declared:?} {alg:?}: {body}");
        }
    }
}

/// The public modulus of a static RSA-768 test key, base64url without
/// padding. Test material only; the key was generated for this test and
/// protects nothing.
const RSA_768_N: &str = "276VMJjb_P9TDGlgXevgSfSpWQKZx7W0bUmuXF3cKI8d93eJ_aaY-N7pDqtuPjcXwmARQEL72p3B7hf0cPjz39p4x5UZAI6vf4jX_N5Eo8tENogjtEfsA8OumXZIBNyL";

/// An RS256 token signed with the RSA-768 key (`kid` `small`), with the
/// claims the test verifier expects and `exp` in 2100.
const RSA_768_TOKEN: &str = "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6InNtYWxsIn0.eyJpc3MiOiJodHRwczovL2lzc3Vlci50ZXN0IiwiYXVkIjoib3JkZXJzLWFwaSIsInN1YiI6InVzZXItMSIsImV4cCI6NDEwMjQ0NDgwMH0.kU-2d-SIZHSLHg3BosGlv0H9aCWNm697hdl3TtAHdP9mVv4oAe7p7lCMGZBziAECGs_1cw9fj3rbTScxlV0b2LtoNtz2ZxEQ93Sy0jo52ld1Uy9ngOV6oJwZGDfvv-EV";

/// RSA keys below 1,024 bits are refused (jsonwebtoken 12's `rsa` 0.10
/// backend), even for a correctly signed token.
#[tokio::test]
async fn undersized_rsa_keys_are_refused() {
    let jwks = jwks_server(&[]).await;
    jwks.serve_jwks(&[json!({
        "kty": "RSA", "use": "sig", "alg": "RS256", "kid": "small", "n": RSA_768_N, "e": "AQAB",
    })]);
    let mut config = settings(jwks.addr, 0);
    config.algorithms = vec!["RS256".into()];
    let verifier = JwtVerifier::new(&config).unwrap();
    let (status, _, headers) = call(&protected(&verifier), Some(RSA_768_TOKEN)).await;
    assert_eq!(status, 401);
    assert_eq!(headers["www-authenticate"], INVALID_TOKEN);
}

#[tokio::test]
async fn kidless_tokens_are_matched_to_the_key_bound_to_their_algorithm() {
    let ec = SigningKey::new("ec");
    let ed = SigningKey::ed25519("ed");
    let jwks = jwks_server(&[]).await;
    jwks.serve_jwks(&[rsa_jwk(None, None), ec.jwk(), ed.jwk()]);
    let mut config = settings(jwks.addr, 60_000);
    config.algorithms = vec!["RS256".into(), "ES256".into(), "EdDSA".into()];
    let router = protected(&JwtVerifier::new(&config).unwrap());
    // One key per algorithm, so tokens without `kid` are unambiguous.
    let tokens = [
        ("RS256", rsa_sign(Algorithm::RS256, None)),
        ("ES256", ec.sign(&claims(), None)),
        ("EdDSA", ed.sign(&claims(), None)),
        ("EdDSA with kid", ed.sign(&claims(), Some("ed"))),
    ];
    for (name, token) in &tokens {
        let (status, body, _) = call(&router, Some(token.as_str())).await;
        assert_eq!(status, 200, "{name}: {body}");
    }
    assert_eq!(jwks.fetches(), 1);
}

#[tokio::test]
async fn oct_keys_are_ignored_beside_a_usable_key() {
    let key = SigningKey::new("shared");
    let jwks = jwks_server(&[]).await;
    let oct = json!({
        "kty": "oct", "use": "sig", "alg": "HS256", "kid": "shared", "k": "c2VjcmV0",
    });
    jwks.serve_jwks(&[oct, key.jwk()]);
    let router = protected(&JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap());
    for kid in [Some("shared"), None] {
        let (status, body, _) = call(&router, Some(&key.sign(&claims(), kid))).await;
        assert_eq!(status, 200, "kid {kid:?}: {body}");
    }
}

#[tokio::test]
async fn an_invalid_jwks_on_a_cold_cache_returns_503() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[]).await;
    jwks.serve_body("upstream temporarily unavailable");
    let verifier = JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap();
    let token = key.sign(&claims(), Some("k1"));
    for attempt in 0..2 {
        let (status, body, _) = call(&protected(&verifier), Some(&token)).await;
        assert_eq!(status, 503, "attempt {attempt}: {body}");
        assert!(body.contains("auth-unavailable"), "{body}");
    }
    assert_eq!(jwks.fetches(), 1, "rate limited");
}

#[tokio::test]
async fn the_authorizer_decides_after_authentication() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap();
    let router = Router::new()
        .route(
            "/me",
            get(|principal: Principal| async move { principal.subject.unwrap_or_default() }),
        )
        .route_layer(verifier.layer().with_authorizer(
            |principal: &Principal, _: &http::request::Parts| {
                if principal.has_scope("orders:write") {
                    Ok(())
                } else {
                    Err("orders:write scope required".to_owned())
                }
            },
        ));
    let (status, body, _) = call(&router, Some(&key.sign(&claims(), Some("k1")))).await;
    assert_eq!(status, 403);
    assert!(body.contains("orders:write scope required"));
    let mut write = claims();
    write["scope"] = json!("orders:read orders:write");
    assert_eq!(
        call(&router, Some(&key.sign(&write, Some("k1")))).await.0,
        200
    );
}

/// The policy sees every request, also those whose token was verified
/// before, and can change its mind.
#[tokio::test]
async fn the_authorizer_decides_on_every_request_with_one_token() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&remembering(jwks.addr, 60_000)).unwrap();
    let decisions = Arc::new(AtomicUsize::new(0));
    let decided = Arc::clone(&decisions);
    let router = Router::new()
        .route("/me", get(|| async { "served" }))
        .route_layer(verifier.layer().with_authorizer(
            move |_: &Principal, _: &http::request::Parts| {
                let even = decided.fetch_add(1, Ordering::SeqCst).is_multiple_of(2);
                even.then_some(()).ok_or_else(|| "not now".to_owned())
            },
        ));
    let token = key.sign(&claims(), Some("k1"));
    for expected in [200, 403, 200, 403] {
        assert_eq!(call(&router, Some(&token)).await.0, expected);
    }
    assert_eq!(decisions.load(Ordering::SeqCst), 4);
}

/// Every verification of a token, also when answered from memory, yields what
/// the first one did, whatever the algorithm and the shape of the claims.
#[tokio::test]
async fn a_repeated_token_yields_an_equal_principal() {
    let (ec, ed) = (SigningKey::new("ec"), SigningKey::ed25519("ed"));
    let jwks = jwks_server(&[]).await;
    jwks.serve_jwks(&[ec.jwk(), ed.jwk(), rsa_jwk(Some("rsa"), Some("RS256"))]);
    let mut config = remembering(jwks.addr, 60_000);
    config.algorithms = ["RS256", "ES256", "EdDSA"].map(str::to_owned).to_vec();
    let verifier = JwtVerifier::new(&config).unwrap();
    let mut detailed = claims();
    detailed["aud"] = json!(["orders-api", "billing-api"]);
    detailed["nbf"] = json!(now() as f64 - 10.5);
    detailed["scope"] = json!("orders:read  orders:write");
    detailed["realm_access"] = json!({ "roles": ["admin", null, 1.5] });
    let mut array_scopes = claims();
    let object = array_scopes.as_object_mut().unwrap();
    object.remove("scope");
    object.remove("sub");
    object.insert("scp".into(), json!(["orders:read", 7, "orders:write"]));
    for token in [
        ec.sign(&detailed, Some("ec")),
        ed.sign(&detailed, Some("ed")),
        ed.sign(&array_scopes, Some("ed")),
        rsa_sign(Algorithm::RS256, Some("rsa")),
    ] {
        let first = verifier.verify(&token).await.unwrap();
        assert!(first.has_scope("orders:read"));
        for _ in 0..3 {
            assert_eq!(verifier.verify(&token).await.unwrap(), first);
        }
    }
    assert_eq!(jwks.fetches(), 1);
}

/// A token's acceptance ends at its `exp`, also when it was verified before.
#[tokio::test]
async fn a_verified_token_is_refused_once_it_expires() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&remembering(jwks.addr, 60_000)).unwrap();
    let mut expiring = claims();
    expiring["exp"] = json!(now() + 3);
    let token = key.sign(&expiring, Some("k1"));
    for _ in 0..3 {
        assert_eq!(status_of(&verifier, &token).await, 200);
    }
    tokio::time::sleep(Duration::from_millis(4_500)).await;
    let (status, _, headers) = call(&protected(&verifier), Some(&token)).await;
    assert_eq!(status, 401);
    assert_eq!(headers["www-authenticate"], INVALID_TOKEN);
}

/// A refusal is not remembered: the token is accepted once its `nbf` passes.
#[tokio::test]
async fn a_token_refused_before_its_nbf_is_accepted_after_it() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&remembering(jwks.addr, 60_000)).unwrap();
    let mut early = claims();
    early["nbf"] = json!(now() + 3);
    let token = key.sign(&early, Some("k1"));
    assert_eq!(status_of(&verifier, &token).await, 401);
    tokio::time::sleep(Duration::from_millis(4_500)).await;
    assert_eq!(status_of(&verifier, &token).await, 200);
}

/// Callers verifying two tokens while the key behind their `kid` is replaced:
/// once a caller sees the new key accepted, it never sees the old one's token
/// accepted again, however often that token verified before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replaced_key_ends_acceptance_for_every_concurrent_caller() {
    let (old, new) = (SigningKey::new("k1"), SigningKey::new("k1"));
    let jwks = jwks_server(&[&old]).await;
    let verifier = aging(remembering(jwks.addr, 100), 100, 0);
    let old_token = old.sign(&claims(), Some("k1"));
    let new_token = new.sign(&claims(), Some("k1"));
    verifier.verify(&old_token).await.unwrap();
    // One permit from each caller that saw the old key accepted.
    let started = Arc::new(tokio::sync::Semaphore::new(0));
    let mut callers = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let (verifier, started) = (verifier.clone(), Arc::clone(&started));
        let (old_token, new_token) = (old_token.clone(), new_token.clone());
        callers.spawn(async move {
            let (mut before, mut after) = (0, 0);
            while after < 50 {
                if verifier.verify(&new_token).await.is_ok() {
                    after += 1;
                }
                if let Ok(principal) = verifier.verify(&old_token).await {
                    assert_eq!(after, 0, "the replaced key verified a token");
                    assert_eq!(principal.subject.as_deref(), Some("user-1"));
                    before += 1;
                    if before == 1 {
                        started.add_permits(1);
                    }
                }
                tokio::task::yield_now().await;
            }
        });
    }
    let limit = Duration::from_secs(60);
    let all_started = tokio::time::timeout(limit, started.acquire_many(8)).await;
    let _all_started = all_started.expect("every caller sees the old key").unwrap();
    jwks.serve(&[&new]);
    let finished = tokio::time::timeout(limit, callers.join_all()).await;
    finished.expect("every caller sees the new key");
}

/// Only plain JWTs verify: `crit` extensions this verifier does not
/// understand, JWE/compression markers, nested-JWT `cty`, and non-access
/// `typ` values are rejected even on an otherwise valid token, while the
/// access-token types keep working.
/// A `b64` header member other than `true` is refused: unencoded payloads
/// (RFC 7797) are not supported. `b64: true` changes nothing and verifies.
#[tokio::test]
async fn b64_header_members_other_than_true_are_rejected() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap();
    let router = protected(&verifier);
    for (value, expected) in [
        (json!(true), 200),
        (json!(false), 401),
        (json!("yes"), 401),
        (json!(1), 401),
        (Value::Null, 401),
    ] {
        let token = key.sign_with_header(&claims(), Some("k1"), |h| {
            h.extras.insert("b64", value.clone());
        });
        let (status, body, _) = call(&router, Some(&token)).await;
        assert_eq!(status, expected, "b64 {value}: {body}");
    }
}

#[tokio::test]
async fn non_plain_jwt_headers_are_rejected() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap();
    let router = protected(&verifier);
    let claims = claims();
    for (name, token) in [
        (
            "crit",
            key.sign_with_header(&claims, Some("k1"), |h| {
                h.crit = Some(vec!["exp".into()]);
            }),
        ),
        // `Enc`/`Zip` are not nameable outside `jsonwebtoken`; those two
        // headers are built by deserializing the whole header instead.
        (
            "enc",
            key.sign_with_header(&claims, Some("k1"), |h| {
                *h = serde_json::from_value(json!({
                    "alg": "ES256", "kid": "k1", "enc": "A256GCM",
                }))
                .unwrap();
            }),
        ),
        (
            "zip",
            key.sign_with_header(&claims, Some("k1"), |h| {
                *h = serde_json::from_value(json!({
                    "alg": "ES256", "kid": "k1", "zip": "DEF",
                }))
                .unwrap();
            }),
        ),
        (
            "cty",
            key.sign_with_header(&claims, Some("k1"), |h| {
                h.cty = Some("JWT".into());
            }),
        ),
        (
            "typ logout+jwt",
            key.sign_with_header(&claims, Some("k1"), |h| {
                h.typ = Some("logout+jwt".into());
            }),
        ),
        // Only the `application/` prefix may be present or omitted;
        // any other prefix is a different type.
        (
            "typ text/jwt",
            key.sign_with_header(&claims, Some("k1"), |h| {
                h.typ = Some("text/jwt".into());
            }),
        ),
        (
            "typ application/unrelated/jwt",
            key.sign_with_header(&claims, Some("k1"), |h| {
                h.typ = Some("application/unrelated/jwt".into());
            }),
        ),
    ] {
        let (status, _, _) = call(&router, Some(&token)).await;
        assert_eq!(status, 401, "{name} must be rejected");
    }
    for (name, token) in [
        (
            "typ at+jwt",
            key.sign_with_header(&claims, Some("k1"), |h| {
                h.typ = Some("at+jwt".into());
            }),
        ),
        (
            "typ application/AT+JWT",
            key.sign_with_header(&claims, Some("k1"), |h| {
                h.typ = Some("application/AT+JWT".into());
            }),
        ),
        (
            "typ application/jwt",
            key.sign_with_header(&claims, Some("k1"), |h| {
                h.typ = Some("application/jwt".into());
            }),
        ),
        (
            "no typ",
            key.sign_with_header(&claims, Some("k1"), |h| {
                h.typ = None;
            }),
        ),
    ] {
        let (status, _, _) = call(&router, Some(&token)).await;
        assert_eq!(status, 200, "{name} must verify");
    }
}

/// Header members present with a `null` value are still present: typed
/// deserialization maps them to `None`, so the verifier judges presence
/// on the raw header. These tokens are signed by hand (Ed25519, whose
/// signatures need no reformatting) because the typed signing helper
/// cannot emit a `null` member.
#[tokio::test]
async fn explicitly_null_header_members_are_rejected() {
    let key = SigningKey::ed25519("ed");
    let jwks = jwks_server(&[&key]).await;
    let mut config = settings(jwks.addr, 60_000);
    config.algorithms = vec!["EdDSA".into()];
    let verifier = JwtVerifier::new(&config).unwrap();
    let router = protected(&verifier);
    let sign_raw = |header: &Value| -> String {
        let input = format!(
            "{}.{}",
            b64url(header.to_string().as_bytes()),
            b64url(claims().to_string().as_bytes())
        );
        let signature = rcgen::SigningKey::sign(&key.pair, input.as_bytes()).unwrap();
        format!("{input}.{}", b64url(&signature))
    };
    // The control token verifies, so the signature itself is sound.
    let (status, _, _) = call(
        &router,
        Some(&sign_raw(
            &json!({"alg": "EdDSA", "kid": "ed", "typ": "JWT"}),
        )),
    )
    .await;
    assert_eq!(status, 200, "hand-signed control token must verify");
    for (name, header) in [
        (
            "crit null",
            json!({"alg": "EdDSA", "kid": "ed", "crit": null}),
        ),
        (
            "enc null",
            json!({"alg": "EdDSA", "kid": "ed", "enc": null}),
        ),
        (
            "typ null",
            json!({"alg": "EdDSA", "kid": "ed", "typ": null}),
        ),
    ] {
        let (status, _, _) = call(&router, Some(&sign_raw(&header))).await;
        assert_eq!(status, 401, "{name} must be rejected");
    }
}

/// `iss` is one string: an array that merely contains the configured
/// issuer does not verify, even though the validation library allows it.
#[tokio::test]
async fn an_issuer_array_is_rejected() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap();
    let router = protected(&verifier);
    let mut array_iss = claims();
    array_iss["iss"] = json!(["https://other.test", "https://issuer.test"]);
    let (status, _, _) = call(&router, Some(&key.sign(&array_iss, Some("k1")))).await;
    assert_eq!(status, 401);
}

/// The authorizer's denial detail is sanitized like other framework
/// problem details before it reaches the client.
#[tokio::test]
async fn authorizer_denial_detail_is_sanitized() {
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap();
    let router = Router::new()
        .route(
            "/me",
            get(|principal: Principal| async move { principal.subject.unwrap_or_default() }),
        )
        .route_layer(verifier.layer().with_authorizer(
            |_: &Principal, _: &http::request::Parts| {
                Err(format!("denied\u{1b}[31m {}", "x".repeat(1_000)))
            },
        ));
    let (status, body, _) = call(&router, Some(&key.sign(&claims(), Some("k1")))).await;
    assert_eq!(status, 403);
    assert!(!body.contains('\u{1b}'), "{body}");
    assert!(body.contains("denied [31m"), "{body}");
    assert!(body.contains('…'), "bounded with an ellipsis: {body}");
    assert!(body.len() < 600, "detail is bounded: {} bytes", body.len());
}

/// Configuration validation and verifier construction apply one policy to
/// the parsed URL that is fetched, so they agree on every JWKS URL (#166,
/// #178).
#[test]
fn jwks_url_check_and_verifier_agree() {
    let accepted = [
        "https://idp.example.com/jwks",
        "https://user@idp.example.com:8443/jwks",
        "http://127.0.0.1:8080/jwks",
        "http://user@127.0.0.1/jwks",
        "http://[::1]:8080/jwks",
        "https://localhost/jwks",
    ];
    let rejected = [
        "http://idp.example.com/jwks",
        // DNS names never qualify for plaintext, `localhost` included (#181).
        "http://localhost/jwks",
        "http://LOCALHOST/jwks",
        "http://user@localhost/jwks",
        "http://localhost.evil.example/jwks",
        "http://127.0.0.1.evil.example/jwks",
        "http://localhost@idp.example/jwks",
        // Parsed as host `idp.example` (the backslash ends the authority):
        // plaintext to a remote host must be refused by both paths.
        "http://idp.example\\@localhost/jwks",
        "https://idp.example:99999/jwks",
        "https://[not-ipv6]/jwks",
        "https://xn--/jwks",
        "https://",
        "ftp://localhost/jwks",
        "not a url",
    ];
    let check = |url: &str| {
        let mut jwt = settings("127.0.0.1:1".parse().unwrap(), 1_000);
        jwt.jwks_url = Some(url.into());
        let mut config = AlloyConfig::default();
        config.auth.jwt = Some(jwt.clone());
        // Only the URL decision is compared: an https verifier may still
        // fail later on a runner without a platform trust store.
        let verifier_accepts_url = match JwtVerifier::new(&jwt) {
            Ok(_) => true,
            Err(error) => !error.to_string().contains("jwks_url"),
        };
        (config.validate(&["jwt"]).is_ok(), verifier_accepts_url)
    };
    for url in accepted {
        assert_eq!(check(url), (true, true), "{url}");
    }
    for url in rejected {
        assert_eq!(check(url), (false, false), "{url}");
    }
}

/// An `http` JWKS (literal loopback only) is fetched directly, never through
/// an environment proxy that could serve its own keys (#181). Proxy variables
/// are process-wide, so the fetch runs in a child test process with them set
/// to a proxy that accepts connections but never answers.
#[test]
fn an_http_jwks_is_never_fetched_through_an_environment_proxy() {
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let proxy_url = format!("http://{}", proxy.local_addr().unwrap());
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "jwks_fetch_with_proxy_variables_child",
            "--include-ignored",
            "--test-threads=1",
        ])
        .env("ALLOY_JWKS_PROXY_TEST_CHILD", "1")
        .env("HTTP_PROXY", &proxy_url)
        .env("http_proxy", &proxy_url)
        .env("ALL_PROXY", &proxy_url)
        .env("all_proxy", &proxy_url)
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .env_remove("REQUEST_METHOD")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "child test failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        matches!(proxy.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "the JWKS fetch went through the proxy"
    );
}

/// Run only by [`an_http_jwks_is_never_fetched_through_an_environment_proxy`].
#[tokio::test]
#[ignore = "run in a child process by an_http_jwks_is_never_fetched_through_an_environment_proxy"]
async fn jwks_fetch_with_proxy_variables_child() {
    if std::env::var_os("ALLOY_JWKS_PROXY_TEST_CHILD").is_none() {
        return;
    }
    let key = SigningKey::new("k1");
    let jwks = jwks_server(&[&key]).await;
    let verifier = JwtVerifier::new(&settings(jwks.addr, 60_000)).unwrap();
    let router = protected(&verifier);
    let (status, body, _) = call(&router, Some(&key.sign(&claims(), Some("k1")))).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(jwks.fetches(), 1, "fetched from the JWKS server directly");
}

#[test]
fn unsafe_jwt_settings_are_rejected() {
    let base = settings("127.0.0.1:1".parse().unwrap(), 1_000);
    let mut http_remote = base.clone();
    http_remote.jwks_url = Some("http://idp.example.com/jwks".into());
    assert!(JwtVerifier::new(&http_remote).is_err());
    let mut hmac = base.clone();
    hmac.algorithms = vec!["HS256".into()];
    assert!(JwtVerifier::new(&hmac).is_err());
    let mut none = base.clone();
    none.algorithms = vec!["none".into()];
    assert!(JwtVerifier::new(&none).is_err());
    let mut no_max_age = base.clone();
    no_max_age.jwks_max_age_ms = 0;
    assert!(JwtVerifier::new(&no_max_age).is_err());
    let day_ms = 24 * 60 * 60 * 1000;
    let mut long_max_age = base.clone();
    long_max_age.jwks_max_age_ms = day_ms + 1;
    assert!(JwtVerifier::new(&long_max_age).is_err());
    let mut long_max_stale = base.clone();
    long_max_stale.jwks_max_stale_ms = day_ms + 1;
    assert!(JwtVerifier::new(&long_max_stale).is_err());
    let mut day = base.clone();
    day.jwks_max_age_ms = day_ms;
    day.jwks_max_stale_ms = day_ms;
    assert!(JwtVerifier::new(&day).is_ok(), "24 hours is allowed");
    let mut inverted = base.clone();
    inverted.jwks_max_age_ms = 500;
    assert!(
        JwtVerifier::new(&inverted).is_err(),
        "the max age cannot be shorter than the refresh interval"
    );
    // The fetch bounds and leeway cap are constructor guards too, not
    // only configuration validation, at and beyond their boundaries.
    let mut leeway = base.clone();
    leeway.leeway_seconds = 3_600;
    assert!(
        JwtVerifier::new(&leeway).is_ok(),
        "the leeway cap is allowed"
    );
    leeway.leeway_seconds = 3_601;
    assert!(JwtVerifier::new(&leeway).is_err());
    let mut remembered = base.clone();
    for (max_tokens, allowed) in [(0, true), (16_384, true), (16_385, false)] {
        remembered.max_remembered_tokens = max_tokens;
        let verifier = JwtVerifier::new(&remembered);
        assert_eq!(verifier.is_ok(), allowed, "{max_tokens}");
    }
    let mut fetch = base.clone();
    fetch.jwks_timeout_ms = 60_000;
    fetch.jwks_max_bytes = 16 * 1024 * 1024;
    assert!(
        JwtVerifier::new(&fetch).is_ok(),
        "the fetch caps are allowed"
    );
    fetch.jwks_timeout_ms = 60_001;
    assert!(JwtVerifier::new(&fetch).is_err());
    fetch.jwks_timeout_ms = 0;
    assert!(JwtVerifier::new(&fetch).is_err());
    let mut bytes = base;
    bytes.jwks_max_bytes = 0;
    assert!(JwtVerifier::new(&bytes).is_err());
    bytes.jwks_max_bytes = 16 * 1024 * 1024 + 1;
    assert!(JwtVerifier::new(&bytes).is_err());
}

/// A route that asks for a [`Principal`] but was left without the layer
/// refuses every request: a token nobody verified identifies nobody.
#[tokio::test]
async fn a_principal_without_the_layer_is_refused() {
    let key = SigningKey::new("k1");
    let router = Router::new().route(
        "/me",
        get(|principal: Principal| async move { principal.subject.unwrap_or_default() }),
    );
    for token in [None, Some(key.sign(&claims(), Some("k1")))] {
        let (status, body, headers) = call(&router, token.as_deref()).await;
        assert_eq!(status, 401, "{body}");
        assert_eq!(headers["www-authenticate"], "Bearer");
        assert!(!body.contains("user-1"), "{body}");
    }
}

/// `jwks_max_bytes` also bounds a JWKS sent without a `Content-Length`: it is
/// counted as it arrives.
#[tokio::test]
async fn an_oversized_jwks_of_undeclared_length_is_refused() {
    const CHUNK: usize = 1_024;
    const CHUNKS: usize = 16;
    let key = SigningKey::new("k1");
    // A valid key set, then whitespace, so only its size is wrong.
    let set = key_set(&[&key]);
    let app = Router::new().route(
        "/jwks",
        get(move || async move {
            let padding = std::iter::repeat_n(" ".repeat(CHUNK), CHUNKS);
            let chunks = std::iter::once(set).chain(padding).map(Ok::<_, Infallible>);
            Body::from_stream(futures_util::stream::iter(chunks))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });

    let token = key.sign(&claims(), Some("k1"));
    for (max_bytes, expected) in [
        (2 * CHUNK * CHUNKS, StatusCode::OK),
        (CHUNK * CHUNKS, StatusCode::SERVICE_UNAVAILABLE),
    ] {
        let mut settings = settings(addr, 60_000);
        settings.jwks_max_bytes = max_bytes;
        let router = protected(&JwtVerifier::new(&settings).unwrap());
        let (status, body, _) = call(&router, Some(&token)).await;
        assert_eq!(status, expected, "{max_bytes}: {body}");
    }
}

/// A refresh whose runtime shuts down before it finishes leaves no outcome.
/// The rate limit it started must not then refuse every token until it ends:
/// the next request fetches again.
#[test]
fn an_abandoned_refresh_does_not_hold_the_rate_limit() {
    let serving = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let key = SigningKey::new("k1");
    let jwks = serving.block_on(jwks_server(&[&key]));
    jwks.set_delay(Duration::from_secs(60));
    let mut settings = settings(jwks.addr, 300_000);
    settings.jwks_timeout_ms = 60_000;
    let verifier = JwtVerifier::new(&settings).unwrap();
    let token = key.sign(&claims(), Some("k1"));

    let abandoned = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    abandoned.block_on(async {
        tokio::select! {
            result = verifier.verify(&token) => panic!("answered: {result:?}"),
            () = jwks.wait_for_fetches(1) => {}
        }
    });
    drop(abandoned);

    jwks.set_delay(Duration::ZERO);
    let principal = serving.block_on(verifier.verify(&token)).unwrap();
    assert_eq!(principal.subject.as_deref(), Some("user-1"));
    assert_eq!(jwks.fetches(), 2);
}
