//! Client connection resets injected from a raw socket: mid-request-body and
//! mid-response-body, and HTTP/2 stream resets with `NO_ERROR`, which must not
//! pass for the end of a body. Each request must be finalized exactly once,
//! with the outcome Alloy can truthfully claim. The faults stay inside this
//! process.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::convert::Infallible;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, Request};
use axum::routing::{get, post};
use ferrum_alloy::AlloyApp;
use ferrum_alloy::extract::Json;
use ferrum_alloy::telemetry::metrics::{BODY_OUTCOMES, Metrics};
use http::StatusCode;
use http_body_util::BodyExt;
use http_body_util::channel::Channel;
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

/// A response body that never ends and never fails: one chunk now, then one
/// every 20 ms. Only a disconnect can finalize it.
fn endless() -> Body {
    let chunks = futures_util::stream::unfold(true, |first| async move {
        if !first {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Some((
            Ok::<_, std::io::Error>(Bytes::from_static(b"tick\n")),
            false,
        ))
    });
    Body::from_stream(chunks)
}

/// `/upload` reads the whole request body, reports whether that failed, and
/// then answers with an endless body.
fn router(read_failures: mpsc::UnboundedSender<bool>) -> Router {
    Router::new()
        .route("/stream", get(|| async { endless() }))
        .route(
            "/upload",
            post(move |body: Body| {
                let read_failures = read_failures.clone();
                async move {
                    let failed = axum::body::to_bytes(body, usize::MAX).await.is_err();
                    let _ = read_failures.send(failed);
                    endless()
                }
            }),
        )
}

async fn start(read_failures: mpsc::UnboundedSender<bool>) -> support::TestServer {
    let app = AlloyApp::new("reset-test").router(router(read_failures));
    support::start(app, support::config()).await
}

/// Aborts the connection with a TCP reset instead of an orderly close.
fn reset(stream: TcpStream) {
    stream.set_zero_linger().unwrap();
    drop(stream);
}

fn finalized(metrics: &Metrics) -> u64 {
    BODY_OUTCOMES
        .iter()
        .map(|label| metrics.body_outcomes.get(label))
        .sum()
}

async fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Waits for the request to be finalized, then checks that no second
/// finalization follows.
async fn assert_finalized_once(metrics: &Metrics) {
    let settled = || finalized(metrics) > 0 && metrics.in_flight() == 0;
    wait_until("finalization", settled).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(finalized(metrics), 1, "finalized exactly once");
    assert_eq!(metrics.in_flight(), 0);
}

#[tokio::test]
async fn a_reset_mid_response_body_is_cancelled_exactly_once() {
    let (read_failures, _unused) = mpsc::unbounded_channel();
    let server = start(read_failures).await;
    let metrics = server.lifecycle.metrics();

    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    stream
        .write_all(b"GET /stream HTTP/1.1\r\nhost: reset-test\r\n\r\n")
        .await
        .unwrap();
    // Read until the response head and the first body chunk have arrived.
    let mut received = Vec::new();
    let mut buffer = [0u8; 1024];
    while !received.windows(5).any(|window| window == b"tick\n") {
        let read = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buffer))
            .await
            .unwrap()
            .unwrap();
        assert!(read > 0, "the server closed the connection early");
        received.extend_from_slice(&buffer[..read]);
    }
    assert!(received.starts_with(b"HTTP/1.1 200"));
    assert_eq!(metrics.in_flight(), 1, "headers alone do not finalize");
    assert_eq!(finalized(&metrics), 0);

    reset(stream);
    assert_finalized_once(&metrics).await;
    assert_eq!(
        metrics.body_outcomes.get("cancelled"),
        1,
        "headers were produced, the body never ended"
    );
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_reset_mid_request_body_fails_the_read_and_finalizes_once() {
    let (read_failures, mut failures) = mpsc::unbounded_channel();
    let server = start(read_failures).await;
    let metrics = server.lifecycle.metrics();

    // Promise 64 KiB, send 1 KiB, and reset while the handler is reading.
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    stream
        .write_all(b"POST /upload HTTP/1.1\r\nhost: reset-test\r\ncontent-length: 65536\r\n\r\n")
        .await
        .unwrap();
    stream.write_all(&[b'x'; 1024]).await.unwrap();
    wait_until("the request to start", || metrics.in_flight() == 1).await;
    reset(stream);

    let failed = tokio::time::timeout(Duration::from_secs(5), failures.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(failed, "the handler saw the request body fail");
    assert_finalized_once(&metrics).await;
    // The handler answered after the read failed, so headers exist; the
    // endless body can only end by being dropped with the connection.
    assert_eq!(
        metrics.body_outcomes.get("cancelled"),
        1,
        "the response could not be delivered"
    );
    server.shutdown().await.unwrap();
}

const H2_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
const H2_DATA: u8 = 0x0;
const H2_HEADERS: u8 = 0x1;
const H2_RST_STREAM: u8 = 0x3;
const H2_SETTINGS: u8 = 0x4;
const H2_END_STREAM: u8 = 0x1;
const H2_END_HEADERS: u8 = 0x4;
/// The HTTP/2 `NO_ERROR` error code, as an RST_STREAM payload.
const H2_NO_ERROR: &[u8] = &[0; 4];

/// An HTTP/2 frame.
fn h2_frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).unwrap().to_be_bytes();
    let mut frame = length[1..].to_vec();
    frame.extend_from_slice(&[kind, flags]);
    frame.extend_from_slice(&stream.to_be_bytes());
    frame.extend_from_slice(payload);
    frame
}

/// The HEADERS frame of a JSON `POST /read` on stream 1 that leaves the
/// stream open: HPACK indexed `:method: POST` and `:scheme: http`, then
/// literals without indexing, so it needs no HPACK state.
fn h2_post_json(content_length: Option<usize>) -> Vec<u8> {
    let content_length = content_length.map(|length| length.to_string());
    let mut fields = vec![
        (b"\x04".as_slice(), "/read"),
        (b"\x01".as_slice(), "reset-test"),
        (b"\x0f\x10".as_slice(), "application/json"),
    ];
    if let Some(length) = &content_length {
        fields.push((b"\x0f\x0d".as_slice(), length.as_str()));
    }
    let mut block = vec![0x83, 0x86];
    for (name, value) in fields {
        block.extend_from_slice(name);
        block.push(u8::try_from(value.len()).unwrap());
        block.extend_from_slice(value.as_bytes());
    }
    h2_frame(H2_HEADERS, H2_END_HEADERS, 1, &block)
}

/// What the `/read` handler saw of its request body.
#[derive(Debug, PartialEq)]
enum Read {
    /// The handler took a DATA frame.
    Data,
    /// The JSON body, or the status it was refused with.
    Finished(Result<serde_json::Value, StatusCode>),
}

/// `/read` parses a JSON body and reports each DATA frame it takes and the
/// result.
fn json_router(reads: mpsc::UnboundedSender<Read>) -> Router {
    Router::new().route(
        "/read",
        post(move |request: Request| {
            let reads = reads.clone();
            async move {
                let taken = reads.clone();
                let request = request.map(|body| {
                    Body::new(body.map_frame(move |frame| {
                        if frame.is_data() {
                            let _ = taken.send(Read::Data);
                        }
                        frame
                    }))
                });
                let result = Json::<serde_json::Value>::from_request(request, &())
                    .await
                    .map(|Json(value)| value)
                    .map_err(|problem| problem.status_code());
                let status = result.as_ref().err().copied().unwrap_or(StatusCode::OK);
                let _ = reads.send(Read::Finished(result));
                (status, "answered")
            }
        }),
    )
}

async fn next_read(reads: &mut mpsc::UnboundedReceiver<Read>) -> Read {
    tokio::time::timeout(Duration::from_secs(5), reads.recv())
        .await
        .expect("the handler reads on")
        .expect("the handler is still there")
}

/// Sends the head and `first` as one DATA frame, waits until the handler has
/// taken it, and returns the connection.
async fn h2_send_first(
    server: &support::TestServer,
    reads: &mut mpsc::UnboundedReceiver<Read>,
    content_length: Option<usize>,
    first: &[u8],
) -> TcpStream {
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    let mut opening = H2_PREFACE.to_vec();
    opening.extend(h2_frame(H2_SETTINGS, 0, 0, &[]));
    opening.extend(h2_post_json(content_length));
    opening.extend(h2_frame(H2_DATA, 0, 1, first));
    stream.write_all(&opening).await.unwrap();
    assert_eq!(next_read(reads).await, Read::Data);
    stream
}

/// An HTTP/2 client that resets its request with `NO_ERROR` before the end of
/// the stream has not sent a complete body. What arrived is valid JSON on its
/// own, so only the failed read keeps it from being accepted.
#[tokio::test]
async fn a_no_error_reset_mid_request_body_fails_the_read() {
    let partial = br#"{"items":1}"#;
    for content_length in [None, Some(partial.len() + 10), Some(partial.len())] {
        let (sender, mut reads) = mpsc::unbounded_channel();
        let app = AlloyApp::new("reset-test").router(json_router(sender));
        let server = support::start(app, support::config()).await;
        let metrics = server.lifecycle.metrics();

        let mut stream = h2_send_first(&server, &mut reads, content_length, partial).await;
        stream
            .write_all(&h2_frame(H2_RST_STREAM, 0, 1, H2_NO_ERROR))
            .await
            .unwrap();

        // Refused as unreadable, not as too large.
        assert_eq!(
            next_read(&mut reads).await,
            Read::Finished(Err(StatusCode::BAD_REQUEST)),
            "content-length: {content_length:?}"
        );
        assert_finalized_once(&metrics).await;
        assert_eq!(
            metrics.body_outcomes.get("cancelled"),
            1,
            "the answer has no stream to go to"
        );
        drop(stream);
        server.shutdown().await.unwrap();
    }
}

/// The control: the same reset after the end of the stream leaves the body
/// complete.
#[tokio::test]
async fn a_no_error_reset_after_the_request_body_keeps_it_complete() {
    let (first, rest) = (br#"{"items":"#, b"12}");
    for content_length in [None, Some(first.len() + rest.len())] {
        let (sender, mut reads) = mpsc::unbounded_channel();
        let app = AlloyApp::new("reset-test").router(json_router(sender));
        let server = support::start(app, support::config()).await;

        let mut stream = h2_send_first(&server, &mut reads, content_length, first).await;
        let mut end = h2_frame(H2_DATA, H2_END_STREAM, 1, rest);
        end.extend(h2_frame(H2_RST_STREAM, 0, 1, H2_NO_ERROR));
        stream.write_all(&end).await.unwrap();

        assert_eq!(next_read(&mut reads).await, Read::Data);
        assert_eq!(
            next_read(&mut reads).await,
            Read::Finished(Ok(serde_json::json!({ "items": 12 }))),
            "content-length: {content_length:?}"
        );
        drop(stream);
        server.shutdown().await.unwrap();
    }
}

/// The response side of the control: a handler that answers without reading
/// the request body makes the server reset the stream with `NO_ERROR` after
/// the complete response (RFC 9113, section 8.1). The client still reads that
/// response as complete, also when the reset arrives first.
#[tokio::test]
async fn an_early_response_is_complete_after_its_no_error_reset() {
    let app = AlloyApp::new("reset-test")
        .router(Router::new().route("/early", post(|| async { "answered early" })));
    let server = support::start(app, support::config()).await;

    let tcp = TcpStream::connect(server.addr).await.unwrap();
    let (mut client, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(tcp))
            .await
            .unwrap();
    tokio::spawn(connection);
    let (mut upload, body) = Channel::<Bytes, Infallible>::new(1);
    let request = http::Request::post(server.url("/early"))
        .body(body)
        .unwrap();
    let response = tokio::time::timeout(Duration::from_secs(5), client.send_request(request))
        .await
        .expect("answered before the request body ends")
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // The upload is dropped once the client has processed the reset.
    let reset = async {
        while upload.send_data(Bytes::from_static(b"x")).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), reset)
        .await
        .expect("the server resets the rest of the request");
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body, "answered early");
    server.shutdown().await.unwrap();
}
