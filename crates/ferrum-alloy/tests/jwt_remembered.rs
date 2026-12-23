//! Which requests reach the signature check, counted in the JWT library's
//! crypto provider. A test binary of its own, because a process installs that
//! provider once.

#![cfg(feature = "jwt")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::routing::get;
use ferrum_alloy::config::JwtSettings;
use ferrum_alloy::jwt::Principal;
use http::Request;
use http_body_util::BodyExt;
use jsonwebtoken::crypto::rust_crypto::DEFAULT_PROVIDER;
use jsonwebtoken::crypto::{CryptoProvider, JwtVerifier};
use jsonwebtoken::jwk::Jwk;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, encode, get_current_timestamp};
use serde_json::json;
use tower::ServiceExt;

static CHECKED: AtomicUsize = AtomicUsize::new(0);

fn counted(
    algorithm: &Algorithm,
    key: &DecodingKey,
) -> jsonwebtoken::errors::Result<Box<dyn JwtVerifier>> {
    CHECKED.fetch_add(1, Ordering::SeqCst);
    (DEFAULT_PROVIDER.verifier_factory)(algorithm, key)
}

/// The signatures checked while five requests carry the same token.
async fn checked_in_five_requests(router: &Router, token: &str) -> usize {
    let before = CHECKED.load(Ordering::SeqCst);
    for _ in 0..5 {
        let request = Request::get("/me").header("authorization", format!("Bearer {token}"));
        let request = request.body(Body::empty()).unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], b"user-1 user@example.test");
    }
    CHECKED.load(Ordering::SeqCst) - before
}

/// A token in repeated use is checked twice for every key set, and on every
/// request when nothing may be remembered.
#[tokio::test]
async fn a_remembered_token_skips_the_signature_check() {
    let provider = CryptoProvider {
        verifier_factory: counted,
        ..DEFAULT_PROVIDER.clone()
    };
    let installed = Box::leak(Box::new(provider)).install_default();
    installed.expect("nothing used the library before");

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
    settings.jwks_min_refresh_interval_ms = 100;
    settings.jwks_max_age_ms = 3_000;
    settings.jwks_max_stale_ms = 0;
    let protected = |settings: &JwtSettings| {
        let me = |principal: Principal| async move {
            let email = principal.claims["email"].as_str().unwrap().to_owned();
            format!("{} {email}", principal.subject.unwrap())
        };
        let layer = settings.verifier().unwrap().layer();
        Router::new().route("/me", get(me)).route_layer(layer)
    };

    let router = protected(&settings);
    assert_eq!(checked_in_five_requests(&router, &token).await, 2);
    assert_eq!(checked_in_five_requests(&router, &token).await, 0);
    // The key set expires, and the same key is fetched again.
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    assert_eq!(checked_in_five_requests(&router, &token).await, 2);

    settings.max_remembered_tokens = 0;
    let router = protected(&settings);
    assert_eq!(checked_in_five_requests(&router, &token).await, 5);
}
