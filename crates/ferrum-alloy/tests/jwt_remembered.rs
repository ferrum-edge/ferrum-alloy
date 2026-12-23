//! Which requests reach the signature check, counted in the JWT library's
//! crypto provider. A test binary of its own, because a process installs that
//! provider once.

#![cfg(feature = "jwt")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::sync::Once;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::routing::get;
use ferrum_alloy::config::JwtSettings;
use ferrum_alloy::jwt::Principal;
use http::{Request, StatusCode};
use http_body_util::BodyExt;
use jsonwebtoken::crypto::rust_crypto::DEFAULT_PROVIDER;
use jsonwebtoken::crypto::{CryptoProvider, JwtVerifier};
use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::jwk::Jwk;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, encode, get_current_timestamp};
use serde_json::json;
use tower::ServiceExt;

// Per thread, so per test: each test verifies on its own thread.
thread_local! {
    static CHECKED: Cell<usize> = const { Cell::new(0) };
    static REFUSING: Cell<bool> = const { Cell::new(false) };
}

fn counted(
    algorithm: &Algorithm,
    key: &DecodingKey,
) -> jsonwebtoken::errors::Result<Box<dyn JwtVerifier>> {
    CHECKED.set(CHECKED.get() + 1);
    if REFUSING.get() {
        return Err(ErrorKind::InvalidSignature.into());
    }
    (DEFAULT_PROVIDER.verifier_factory)(algorithm, key)
}

async fn answer(router: &Router, token: &str) -> (StatusCode, Bytes) {
    let request = Request::get("/me").header("authorization", format!("Bearer {token}"));
    let request = request.body(Body::empty()).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, body)
}

/// The signatures checked while five requests carry the same token.
async fn checked_in_five_requests(router: &Router, token: &str) -> usize {
    let before = CHECKED.get();
    for _ in 0..5 {
        let (status, body) = answer(router, token).await;
        assert_eq!(status, 200);
        assert_eq!(&body[..], b"user-1 user@example.test");
    }
    CHECKED.get() - before
}

/// Default settings for an issuer that serves one key, and a token it signed.
/// Installs the counting provider first.
async fn issuer() -> (JwtSettings, String) {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let provider = CryptoProvider {
            verifier_factory: counted,
            ..DEFAULT_PROVIDER.clone()
        };
        let installed = Box::leak(Box::new(provider)).install_default();
        installed.expect("nothing used the library before");
    });

    let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let key = EncodingKey::from_ec_der(&pair.serialize_der());
    let mut jwk = Jwk::from_encoding_key(&key, Algorithm::ES256).unwrap();
    jwk.common.key_id = Some("k1".into());
    let jwks = json!({ "keys": [jwk] }).to_string();
    let jwks = Router::new().route("/jwks", get(move || async move { jwks }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, jwks).await });

    let mut header = Header::new(Algorithm::ES256);
    header.kid = Some("k1".into());
    let claims = json!({
        "iss": "https://issuer.test",
        "aud": "orders-api",
        "sub": "user-1",
        "email": "user@example.test",
        "exp": get_current_timestamp() + 300,
    });
    let token = encode(&header, &claims, &key).unwrap();

    let mut settings = JwtSettings::new("https://issuer.test", vec!["orders-api".into()]);
    settings.algorithms = vec!["ES256".into()];
    settings.jwks_url = Some(format!("http://{addr}/jwks"));
    (settings, token)
}

fn protected(settings: &JwtSettings) -> Router {
    let me = |principal: Principal| async move {
        let email = principal.claims["email"].as_str().unwrap().to_owned();
        format!("{} {email}", principal.subject.unwrap())
    };
    let layer = settings.verifier().unwrap().layer();
    Router::new().route("/me", get(me)).route_layer(layer)
}

/// Nothing is remembered unless the settings say so: the provider is asked on
/// every request, and obeyed at once when its answer changes.
#[tokio::test]
async fn by_default_every_request_checks_the_signature() {
    let (settings, token) = issuer().await;
    let router = protected(&settings);
    assert_eq!(checked_in_five_requests(&router, &token).await, 5);
    REFUSING.set(true);
    assert_eq!(answer(&router, &token).await.0, 401);
    REFUSING.set(false);
    assert_eq!(checked_in_five_requests(&router, &token).await, 5);
}

/// A token in repeated use is checked twice for every key set.
#[tokio::test]
async fn a_remembered_token_skips_the_signature_check() {
    let (mut settings, token) = issuer().await;
    settings.max_remembered_tokens = 1_024;
    settings.jwks_min_refresh_interval_ms = 100;
    settings.jwks_max_age_ms = 3_000;
    settings.jwks_max_stale_ms = 0;
    let router = protected(&settings);
    assert_eq!(checked_in_five_requests(&router, &token).await, 2);
    assert_eq!(checked_in_five_requests(&router, &token).await, 0);
    // The key set expires, and the same key is fetched again.
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    assert_eq!(checked_in_five_requests(&router, &token).await, 2);
}
