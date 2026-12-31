//! The public limit services on their own, and the request body limit against
//! peers that misstate a body's length.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use bytes::Bytes;
use ferrum_alloy::AlloyApp;
use ferrum_alloy::limits::{
    Admission, AdmissionLayer, BodyLimit, BodyLimitLayer, HeadersDeadline, HeadersDeadlineLayer,
};
use ferrum_alloy::normalize::{Normalize, NormalizeLayer};
use futures_util::future::BoxFuture;
use http::{HeaderMap, HeaderValue, Request, StatusCode};
use http_body::{Frame, SizeHint};
use http_body_util::BodyExt;
use hyper_util::rt::{TokioExecutor, TokioIo};
use support::{config, raw, start};
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tower::{Layer, Service, ServiceExt, service_fn};

const LIMIT: u64 = 32;

/// A body that yields `data` once, whatever it reports about itself.
struct Misreported {
    data: Option<Bytes>,
    hint: SizeHint,
    ended: bool,
}

impl http_body::Body for Misreported {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.data.take().map(|data| Ok(Frame::data(data))))
    }

    fn is_end_stream(&self) -> bool {
        self.ended
    }

    fn size_hint(&self) -> SizeHint {
        self.hint
    }
}

/// The number of body bytes that reach a service behind [`BodyLimitLayer`],
/// or `None` if reading the body fails.
async fn delivered(hint: SizeHint, ended: bool) -> Option<usize> {
    let body = Body::new(Misreported {
        data: Some(Bytes::from(vec![b'x'; 4 * LIMIT as usize])),
        hint,
        ended,
    });
    let count = Arc::new(AtomicUsize::new(usize::MAX));
    let seen = Arc::clone(&count);
    let service = BodyLimitLayer::new(LIMIT).layer(service_fn(move |request: Request<Body>| {
        let seen = Arc::clone(&seen);
        async move {
            if let Ok(body) = request.into_body().collect().await {
                seen.store(body.to_bytes().len(), Ordering::Relaxed);
            }
            Ok::<_, Infallible>(Response::new(Body::empty()))
        }
    }));
    let response = service.oneshot(Request::new(body)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    Some(count.load(Ordering::Relaxed)).filter(|&count| count != usize::MAX)
}

/// The limit counts what a body yields. A size hint within the limit, or an
/// end that was reported too early, must not switch the counting off: a
/// middleware in front of this layer can replace the body and get either
/// wrong.
#[tokio::test]
async fn a_body_that_misreports_its_length_does_not_pass_the_limit() {
    assert_eq!(delivered(SizeHint::default(), false).await, None);
    assert_eq!(delivered(SizeHint::with_exact(4), false).await, None);
    assert_eq!(delivered(SizeHint::with_exact(0), false).await, None);
    assert_eq!(delivered(SizeHint::with_exact(0), true).await, Some(0));
}

/// Answers with the number of body bytes the handler read, also added to
/// `read`.
fn counting_router(read: &Arc<AtomicUsize>) -> Router {
    let read = Arc::clone(read);
    Router::new().route(
        "/count",
        post(move |body: Body| async move {
            let mut body = body;
            let mut total = 0;
            while let Some(frame) = body.frame().await {
                let Ok(frame) = frame else {
                    return StatusCode::PAYLOAD_TOO_LARGE.into_response();
                };
                let len = frame.data_ref().map_or(0, Bytes::len);
                read.fetch_add(len, Ordering::Relaxed);
                total += len;
            }
            total.to_string().into_response()
        }),
    )
}

/// On HTTP/1.1 the declared length frames the body, so a handler never sees
/// more of it: the rest is read as another request, and refused as one.
#[tokio::test]
async fn an_understated_http1_length_delivers_no_more_than_it_declares() {
    let read = Arc::new(AtomicUsize::new(0));
    let mut cfg = config();
    cfg.server.request_body_limit_bytes = LIMIT;
    let server = start(AlloyApp::new("limits").router(counting_router(&read)), cfg).await;
    // The space makes what follows the declared four bytes an invalid head.
    let request = format!(
        "POST /count HTTP/1.1\r\nhost: t\r\ncontent-length: 4\r\n\r\nxxxx {}\r\n\r\n",
        "x".repeat(100)
    );
    let response = raw(server.addr, request.as_bytes(), Duration::from_secs(5)).await;
    let text = String::from_utf8_lossy(&response);
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert!(text.contains("\r\n\r\n4HTTP/1.1 400"), "{text}");
    assert_eq!(read.load(Ordering::Relaxed), 4);
    server.shutdown().await.unwrap();
}

/// Posts `len` bytes over HTTP/2 as a body of unknown length, with the given
/// `content-length` header if any. `None` if the server reset the stream.
async fn post_http2(
    addr: std::net::SocketAddr,
    len: usize,
    declared: Option<u64>,
) -> Option<StatusCode> {
    let stream = TcpStream::connect(addr).await.unwrap();
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .unwrap();
    let connection = tokio::spawn(connection);
    let body = Misreported {
        data: Some(Bytes::from(vec![b'x'; len])),
        hint: SizeHint::default(),
        ended: false,
    };
    let mut request = Request::post(format!("http://{addr}/count"));
    if let Some(declared) = declared {
        request = request.header("content-length", declared);
    }
    let response = sender.send_request(request.body(body).unwrap()).await;
    connection.abort();
    response.ok().map(|response| response.status())
}

/// On HTTP/2 the stream frames the body and a `content-length` only describes
/// it. A stream that sends more is malformed and reset, before its excess
/// data reaches the handler; without a length, the body is counted.
#[tokio::test]
async fn an_understated_or_absent_http2_length_does_not_pass_the_limit() {
    let read = Arc::new(AtomicUsize::new(0));
    let mut cfg = config();
    cfg.server.request_body_limit_bytes = LIMIT;
    let server = start(AlloyApp::new("limits").router(counting_router(&read)), cfg).await;

    let understated = post_http2(server.addr, 100, Some(4)).await;
    assert_ne!(understated, Some(StatusCode::OK));
    assert!(read.load(Ordering::Relaxed) <= 4);

    read.store(0, Ordering::Relaxed);
    let absent = post_http2(server.addr, 100, None).await;
    assert_eq!(absent, Some(StatusCode::PAYLOAD_TOO_LARGE));
    assert_eq!(read.load(Ordering::Relaxed), 0);

    let within = post_http2(server.addr, 20, None).await;
    assert_eq!(within, Some(StatusCode::OK));
    assert_eq!(read.load(Ordering::Relaxed), 20);
    server.shutdown().await.unwrap();
}

/// A body of optional data followed by a trailer, with no length reported.
struct WithTrailer {
    data: Option<Bytes>,
    trailers: Option<HeaderMap>,
}

impl http_body::Body for WithTrailer {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let data = self.data.take().map(Frame::data);
        let frame = data.or_else(|| self.trailers.take().map(Frame::trailers));
        Poll::Ready(frame.map(Ok))
    }
}

/// A request that carries trailers has not ended at its headers, also when it
/// has no data, so its body must not be taken for an empty one.
#[tokio::test]
async fn http2_request_trailers_reach_the_handler() {
    let router = Router::new().route(
        "/trailers",
        post(|body: Body| async move {
            let body = body.collect().await.unwrap();
            let trailer = body
                .trailers()
                .and_then(|trailers| trailers.get("x-check"))
                .and_then(|value| value.to_str().ok())
                .unwrap_or("none")
                .to_owned();
            format!("{} {trailer}", body.to_bytes().len())
        }),
    );
    let server = start(AlloyApp::new("limits").router(router), config()).await;
    let stream = TcpStream::connect(server.addr).await.unwrap();
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .unwrap();
    let connection = tokio::spawn(connection);
    for (data, expected) in [(None, "0 sent"), (Some(Bytes::from("abcd")), "4 sent")] {
        let mut trailers = HeaderMap::new();
        trailers.insert("x-check", HeaderValue::from_static("sent"));
        let body = WithTrailer {
            data,
            trailers: Some(trailers),
        };
        let request = Request::post(format!("http://{}/trailers", server.addr))
            .body(body)
            .unwrap();
        let response = sender.send_request(request).await.unwrap();
        let text = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(text, expected);
    }
    connection.abort();
    server.shutdown().await.unwrap();
}

/// `AlloyApp` uses unboxed futures internally; the public services keep the
/// future type they were released with.
#[test]
fn the_public_services_keep_their_boxed_future_type() {
    type Inner = Router;
    type Boxed = BoxFuture<'static, Result<Response, Infallible>>;
    fn assert_boxed<S: Service<Request<Body>, Future = Boxed>>() {}
    assert_boxed::<BodyLimit<Inner>>();
    assert_boxed::<Admission<Inner>>();
    assert_boxed::<HeadersDeadline<Inner>>();
    assert_boxed::<Normalize<Inner>>();
}

/// The deadline runs from the first poll of the response future, not from the
/// call that made it.
#[tokio::test(start_paused = true)]
async fn the_headers_deadline_runs_from_the_first_poll() {
    let mut service = HeadersDeadlineLayer::new(Duration::from_secs(1)).layer(service_fn(
        |request: Request<Body>| async move {
            let wait = if request.uri().path() == "/slow" {
                2_000
            } else {
                500
            };
            tokio::time::sleep(Duration::from_millis(wait)).await;
            Ok::<_, Infallible>(Response::new(Body::empty()))
        },
    ));
    let request = |path: &str| Request::get(path).body(Body::empty()).unwrap();
    let in_time = service.call(request("/fast"));
    let late = service.call(request("/slow"));
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(in_time.await.unwrap().status(), StatusCode::OK);
    let late = late.await.unwrap();
    assert_eq!(late.status(), StatusCode::SERVICE_UNAVAILABLE);
}

/// A handler that misses the deadline is dropped by the poll that reports it,
/// not when the caller drops the response future: until then it would keep
/// what it holds, such as a pooled connection.
#[tokio::test(start_paused = true)]
async fn a_timed_out_handler_is_dropped_with_the_timeout() {
    struct SetOnDrop(Arc<AtomicBool>);
    impl Drop for SetOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    let dropped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&dropped);
    let mut service = HeadersDeadlineLayer::new(Duration::from_secs(1)).layer(service_fn(
        move |_: Request<Body>| {
            let held = SetOnDrop(Arc::clone(&flag));
            async move {
                let _held = held;
                std::future::pending::<Result<Response, Infallible>>().await
            }
        },
    ));
    let mut response = service.call(Request::new(Body::empty()));
    let status = (&mut response).await.unwrap().status();
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(dropped.load(Ordering::Relaxed));
    drop(response);
}

/// The handler's future may own a permit, as the one of tower's
/// `ConcurrencyLimit` does. A caller that keeps the completed outer future must
/// still be able to send the next request.
#[tokio::test]
async fn normalize_drops_the_handler_future_when_it_completes() {
    struct Held {
        result: Option<Result<Response, &'static str>>,
        _permit: Arc<()>,
    }
    impl Future for Held {
        type Output = Result<Response, &'static str>;

        fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
            Poll::Ready(self.result.take().unwrap())
        }
    }

    for result in [Ok("ok".into_response()), Err("failed")] {
        let succeeds = result.is_ok();
        let permit = Arc::new(());
        let mut held = Some(Held {
            result: Some(result),
            _permit: permit.clone(),
        });
        let mut service =
            NormalizeLayer.layer(service_fn(move |_: Request<Body>| held.take().unwrap()));

        let mut future = service.ready().await.unwrap().call(Request::default());
        let result = (&mut future).await;
        assert_eq!(result.is_ok(), succeeds);
        assert_eq!(
            Arc::strong_count(&permit),
            1,
            "the handler's future is gone"
        );
        drop(future);
    }
}

/// A refused request never runs its handler, so it must not allocate room for
/// the handler's future either.
#[tokio::test]
async fn a_refused_body_does_not_box_the_handler_future() {
    let mut service = BodyLimitLayer::new(LIMIT).layer(service_fn(|_: Request<Body>| async {
        let buffer = [0_u8; 8192];
        tokio::task::yield_now().await;
        Ok::<_, Infallible>(
            std::hint::black_box(&buffer)
                .len()
                .to_string()
                .into_response(),
        )
    }));
    let request = |declared: u64| {
        Request::builder()
            .header(http::header::CONTENT_LENGTH, declared)
            .body(Body::empty())
            .unwrap()
    };
    let accepted = service.ready().await.unwrap().call(request(LIMIT));
    let refused = service.ready().await.unwrap().call(request(LIMIT + 1));
    assert!(std::mem::size_of_val(&*accepted) >= 8192);
    assert!(std::mem::size_of_val(&*refused) < 256);
    assert_eq!(
        refused.await.unwrap().status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(accepted.await.unwrap().status(), StatusCode::OK);
}

/// Disabled limits still run the service.
#[tokio::test]
async fn disabled_limits_pass_requests_through() {
    let inner =
        || service_fn(|_: Request<Body>| async { Ok::<_, Infallible>("ok".into_response()) });
    let request = || Request::new(Body::empty());
    let admission = AdmissionLayer::new(0, Duration::ZERO).layer(inner());
    assert_eq!(
        admission.oneshot(request()).await.unwrap().status(),
        StatusCode::OK
    );
    let deadline = HeadersDeadlineLayer::new(Duration::ZERO).layer(inner());
    assert_eq!(
        deadline.oneshot(request()).await.unwrap().status(),
        StatusCode::OK
    );
}

/// An [`AdmissionLayer`] with one permit around a handler that counts its
/// calls. `/held` then waits for `release`; `/panic` panics.
fn admitted(wait: Duration, release: &Arc<Notify>) -> (Admission<Handler>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let (release, counted) = (Arc::clone(release), Arc::clone(&calls));
    let handler: Handler =
        tower::util::BoxCloneService::new(service_fn(move |request: Request<Body>| {
            let (release, counted) = (Arc::clone(&release), Arc::clone(&counted));
            async move {
                counted.fetch_add(1, Ordering::Relaxed);
                match request.uri().path() {
                    "/held" => release.notified().await,
                    "/panic" => panic!("handler bug"),
                    _ => {}
                }
                Ok::<_, Infallible>(Response::new(Body::empty()))
            }
        }));
    (AdmissionLayer::new(1, wait).layer(handler), calls)
}

type Handler = tower::util::BoxCloneService<Request<Body>, Response, Infallible>;

/// A request that finds no permit waits for one up to the wait timeout, and
/// is refused only then, without its handler running.
#[tokio::test(start_paused = true)]
async fn a_waiting_request_is_admitted_when_a_permit_frees_and_refused_when_none_does() {
    let wait = Duration::from_secs(10);
    let release = Arc::new(Notify::new());
    let (mut service, calls) = admitted(wait, &release);
    let get = |path: &str| Request::get(path).body(Body::empty()).unwrap();

    let mut held = service.call(get("/held"));
    assert!(futures_util::poll!(&mut held).is_pending());
    let started = tokio::time::Instant::now();
    let refused = tokio::time::timeout(2 * wait, service.call(get("/")))
        .await
        .expect("a request does not wait for a permit without end")
        .unwrap();
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = refused.into_body().collect().await.unwrap().to_bytes();
    let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        problem["type"],
        "tag:ferrumedge.com,2026:alloy/problem/overloaded"
    );
    assert_eq!(started.elapsed().as_secs(), wait.as_secs());
    assert_eq!(calls.load(Ordering::Relaxed), 1, "only the held request");

    let started = tokio::time::Instant::now();
    let waiting = tokio::spawn(service.call(get("/")));
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!waiting.is_finished(), "no permit yet");
    release.notify_one();
    assert_eq!(held.await.unwrap().status(), StatusCode::OK);
    assert_eq!(waiting.await.unwrap().unwrap().status(), StatusCode::OK);
    assert_eq!(started.elapsed().as_secs(), 3, "admitted when released");
}

/// Permits leaked by handlers that panic or whose caller goes away would add
/// up until every request is refused.
#[tokio::test]
async fn a_permit_is_released_by_a_panic_and_by_a_cancelled_request() {
    let release = Arc::new(Notify::new());
    let (mut service, calls) = admitted(Duration::ZERO, &release);
    let get = |path: &str| Request::get(path).body(Body::empty()).unwrap();

    let panicked = tokio::spawn(service.call(get("/panic"))).await;
    assert!(panicked.unwrap_err().is_panic());
    let next = service.call(get("/")).await.unwrap();
    assert_eq!(next.status(), StatusCode::OK, "after a panic");

    let mut held = service.call(get("/held"));
    assert!(futures_util::poll!(&mut held).is_pending());
    assert_eq!(calls.load(Ordering::Relaxed), 3, "the handler is running");
    let refused = service.call(get("/")).await.unwrap();
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    drop(held);
    let next = service.call(get("/")).await.unwrap();
    assert_eq!(next.status(), StatusCode::OK, "after a cancelled request");
}
