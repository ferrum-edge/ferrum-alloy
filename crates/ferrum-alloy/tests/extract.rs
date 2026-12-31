//! Alloy's extractors: every rejection is a Problem Details response that
//! describes the client's own input, sanitized and bounded, and never the
//! server's wiring.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::Router;
use axum::body::Body;
use axum::routing::{get, post};
use ferrum_alloy::extract::{Path, Query, ValidJson, Validate, ValidationErrors};
use http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde::Deserialize;
use serde_json::Value;
use tower::ServiceExt;

#[derive(Deserialize)]
struct Page {
    limit: u32,
    #[serde(default)]
    sort: Sort,
}

/// An unknown variant is quoted in the rejection.
#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Sort {
    #[default]
    Ascending,
    Descending,
}

/// Fails validation with the errors it is asked for.
#[derive(Deserialize)]
struct Failing {
    errors: Vec<(String, String)>,
}

impl Validate for Failing {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = ValidationErrors::default();
        for (field, message) in &self.errors {
            errors.add(field, message);
        }
        errors.into_result()
    }
}

fn router() -> Router {
    Router::new()
        .route(
            "/orders/{id}",
            get(|Path(id): Path<u32>| async move { id.to_string() }),
        )
        // The handler asks for parameters its route does not capture.
        .route(
            "/miswired",
            get(|Path(id): Path<u32>| async move { id.to_string() }),
        )
        .route(
            "/miswired/{id}",
            get(|Path((a, b)): Path<(u32, u32)>| async move { format!("{a}{b}") }),
        )
        .route(
            "/search",
            get(|Query(page): Query<Page>| async move {
                let descending = matches!(page.sort, Sort::Descending);
                format!("{} {descending}", page.limit)
            }),
        )
        .route(
            "/validated",
            post(|ValidJson(value): ValidJson<Failing>| async move {
                format!("{} errors", value.errors.len())
            }),
        )
}

async fn send(request: Request<Body>) -> (StatusCode, String, String) {
    let response = router().oneshot(request).await.unwrap();
    let status = response.status();
    let content_type = response.headers().get("content-type");
    let content_type = content_type.map_or("", |value| value.to_str().unwrap());
    let content_type = content_type.to_owned();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body = String::from_utf8(body.to_vec()).unwrap();
    (status, content_type, body)
}

/// The problem in answer to `GET uri`, checked to be one of `kind`.
async fn problem(uri: &str, status: StatusCode, kind: &str) -> Value {
    let request = Request::get(uri).body(Body::empty()).unwrap();
    let (got, content_type, body) = send(request).await;
    assert_eq!(got, status, "{uri}: {body}");
    assert_eq!(content_type, "application/problem+json", "{uri}");
    let problem: Value = serde_json::from_str(&body).unwrap();
    let expected = format!("tag:ferrumedge.com,2026:alloy/problem/{kind}");
    assert_eq!(problem["type"], expected, "{uri}");
    assert_eq!(problem["status"], status.as_u16(), "{uri}");
    problem
}

async fn validate(errors: &[(String, String)]) -> (StatusCode, String) {
    let body = serde_json::json!({ "errors": errors }).to_string();
    let request = Request::post("/validated").header("content-type", "application/json");
    let (status, _, body) = send(request.body(Body::from(body)).unwrap()).await;
    (status, body)
}

/// Checks the text of a problem about an input of `input` bytes. A long input
/// is not repeated in full; the exact limit is not this test's subject.
fn assert_sanitized(text: &str, input: usize) {
    assert!(!text.contains(char::is_control), "{text:?}");
    if input >= 1_000 {
        assert!(text.ends_with('…'), "cut: {text}");
        assert!(text.len() < input / 2, "{} bytes", text.len());
    }
}

#[tokio::test]
async fn invalid_path_parameters_are_a_sanitized_400() {
    let ok = Request::get("/orders/7").body(Body::empty()).unwrap();
    assert_eq!(send(ok).await.2, "7");

    let long = format!("/orders/%1B%5B31m%0D%0A{}", "%C3%A9".repeat(600));
    for uri in ["/orders/seven", "/orders/-1", "/orders/%FF", long.as_str()] {
        let problem = problem(uri, StatusCode::BAD_REQUEST, "invalid-path-parameters").await;
        assert_sanitized(problem["detail"].as_str().unwrap(), uri.len());
    }
}

/// A handler whose parameters its route does not capture is a server bug: a
/// `500` that says nothing about the route or the handler's types.
#[tokio::test]
async fn a_miswired_path_extractor_is_a_500_without_details() {
    for uri in ["/miswired", "/miswired/7"] {
        let problem = problem(uri, StatusCode::INTERNAL_SERVER_ERROR, "internal").await;
        assert_eq!(problem.get("detail"), None, "{uri}: {problem}");
    }
}

#[tokio::test]
async fn invalid_queries_are_a_sanitized_400() {
    let ok = Request::get("/search?limit=5&sort=descending")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(ok).await.2, "5 true");

    let long = format!("/search?limit=5&sort=%1B%5B31m{}", "x".repeat(1_000));
    for uri in [
        "/search",
        "/search?limit=many",
        "/search?limit=1&limit=2",
        &long,
    ] {
        let problem = problem(uri, StatusCode::BAD_REQUEST, "invalid-query").await;
        assert_sanitized(problem["detail"].as_str().unwrap(), uri.len());
    }
}

/// Validation errors often quote the client's input, so each is sanitized
/// and their number is bounded. The cut never splits a character.
#[tokio::test]
async fn validation_errors_are_sanitized_and_bounded() {
    let (status, body) = validate(&[]).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "0 errors"));

    // One of the two has a character across any byte the cut can fall on.
    let long = ["é".repeat(600), format!("x{}", "é".repeat(600))];
    let mut errors = vec![
        ("/na\u{1b}me\r\n".to_owned(), long[0].clone()),
        ("/1".to_owned(), long[1].clone()),
    ];
    errors.extend((2..100).map(|i| (format!("/{i}"), "bad".to_owned())));
    let (status, body) = validate(&errors).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let problem: Value = serde_json::from_str(&body).unwrap();
    let kind = "tag:ferrumedge.com,2026:alloy/problem/validation-failed";
    assert_eq!(problem["type"], kind);
    let listed = problem["errors"].as_array().unwrap();
    assert_eq!(listed.len(), 64, "the first errors only");
    assert_eq!(listed[0]["field"], "/na me  ");
    for (error, long) in listed.iter().zip(&long) {
        let message = error["message"].as_str().unwrap();
        assert_sanitized(message, long.len());
        let kept = message.strip_suffix('…').unwrap();
        assert!(!kept.is_empty() && long.starts_with(kept), "{message}");
    }
    assert_eq!(listed[63]["field"], "/63");
}
