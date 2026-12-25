#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use tower::ServiceExt;

#[tokio::test]
async fn existing_router_state_and_middleware_keep_working() {
    let (service, metrics) = example_existing_axum::app().unwrap();
    let response = service
        .clone()
        .oneshot(
            Request::get("/hello/ada")
                .header("x-request-id", "abc")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()["x-powered-by"], "existing-app");
    assert_eq!(response.headers()["cache-control"], "private");
    // The caller is not a trusted peer, so its id is replaced by a generated
    // one, which the handler sees and the response echoes.
    let request_id = response.headers()["x-request-id"].to_str().unwrap();
    let request_id = request_id.to_owned();
    assert_ne!(request_id, "abc");
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let expected = format!("hello ada (visit 1, request {request_id})");
    assert_eq!(body, expected.as_bytes());
    assert_eq!(metrics.request_count("GET", "/hello/{name}", 200), 1);

    let response = service
        .oneshot(Request::get("/missing").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        404,
        "the application's own 404 is untouched"
    );
    drop(response);
    assert_eq!(metrics.request_count("GET", "__unmatched__", 404), 1);
}

/// The dependencies that getting started lists for an existing application
/// name every crate its code uses, `tower` included (#437).
#[test]
fn getting_started_lists_the_crates_its_code_uses() {
    let guide = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/getting-started.md");
    let guide = std::fs::read_to_string(guide).unwrap();
    let (_, section) = guide
        .split_once("\n## Path 2: an existing Axum application\n")
        .unwrap();
    let block = |language: &str| {
        let (_, rest) = section.split_once(&format!("```{language}\n")).unwrap();
        rest.split_once("```").unwrap().0
    };
    let listed: Vec<String> = block("toml")
        .lines()
        .filter_map(|line| line.split_once(" = "))
        .map(|(name, _)| name.replace('-', "_"))
        .collect();
    let used: Vec<&str> = block("rust")
        .lines()
        .filter_map(|line| line.strip_prefix("use ")?.split("::").next())
        .collect();
    assert!(used.contains(&"tower"), "{used:?}");
    for name in used {
        assert!(listed.iter().any(|l| l == name), "{name}: {listed:?}");
    }
}
