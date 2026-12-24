//! Request limits with explicit, separate boundaries.
//!
//! * [`BodyLimitLayer`]: rejects a declared `Content-Length` above the limit
//!   before the handler runs, and caps streamed bodies without one.
//! * [`AdmissionLayer`]: bounds concurrently executing handlers. Waiting for
//!   a permit is measured on the request span (`alloy.admission.wait_ms`).
//!   The permit is released when response headers are produced; streaming
//!   bodies do not hold it.
//! * [`HeadersDeadlineLayer`]: bounds the time to produce response headers.
//!   It never applies to response body streaming (SSE) or upgraded sessions.
//!   In the composed application it sits inside admission control, so its
//!   clock starts once a request is admitted: time waiting for an admission
//!   permit is not counted (measured `time_to_headers` includes that wait).
//!
//! Request-head read time is bounded separately by the server
//! (`server.header_read_timeout_ms`), idle connections by
//! `server.idle_timeout_ms`, responses the peer does not take by
//! `server.write_stall_timeout_ms`, request bodies the peer does not send
//! by `server.body_read_stall_timeout_ms`, open connections, upgraded ones
//! included, by `server.max_connections`, and shutdown drain by
//! `shutdown.drain_timeout_ms`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::response::{IntoResponse, Response};
use futures_util::future::BoxFuture;
use http::Request;
use http::header::CONTENT_LENGTH;
use http_body::Body as _;
use pin_project_lite::pin_project;
use tokio::sync::Semaphore;
use tokio::time::Timeout;
use tower_layer::Layer;
use tower_service::Service;

use crate::problem::{Problem, ProblemKind};
use crate::unboxed::{CallUnboxed, empty_on_unwind};

/// Enforces the request body limit.
#[derive(Debug, Clone, Copy)]
pub struct BodyLimitLayer {
    limit: u64,
}

impl BodyLimitLayer {
    /// A limit in bytes.
    pub fn new(limit: u64) -> Self {
        Self { limit }
    }
}

impl<S> Layer<S> for BodyLimitLayer {
    type Service = BodyLimit<S>;
    fn layer(&self, inner: S) -> Self::Service {
        BodyLimit {
            inner,
            limit: self.limit,
        }
    }
}

/// Service produced by [`BodyLimitLayer`].
#[derive(Debug, Clone)]
pub struct BodyLimit<S> {
    inner: S,
    limit: u64,
}

impl<S> Service<Request<Body>> for BodyLimit<S>
where
    S: Service<Request<Body>, Response = Response> + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = BoxFuture<'static, Result<Response, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<Body>) -> Self::Future {
        match self.call_unboxed(request) {
            BodyLimitFuture::Inner { future } => Box::pin(future),
            // Not the enum, which is as large as the handler's future.
            BodyLimitFuture::Refused { limit } => Box::pin(async move { Ok(too_large(limit)) }),
        }
    }
}

impl<S> CallUnboxed for BodyLimit<S>
where
    S: Service<Request<Body>, Response = Response> + Send + 'static,
    S::Future: Send + 'static,
{
    type Unboxed = BodyLimitFuture<S::Future>;

    fn call_unboxed(&mut self, request: Request<Body>) -> Self::Unboxed {
        let declared = request
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        if declared.is_some_and(|len| len > self.limit) {
            return BodyLimitFuture::Refused { limit: self.limit };
        }
        let limit = usize::try_from(self.limit).unwrap_or(usize::MAX);
        let request = request.map(|body| limit_body(body, limit));
        BodyLimitFuture::Inner {
            future: self.inner.call(request),
        }
    }
}

/// The response to a request that declares more than `limit` bytes.
fn too_large(limit: u64) -> Response {
    Problem::new(ProblemKind::PayloadTooLarge)
        .with_detail("The request body exceeds the configured limit.")
        .with_extension("limit_bytes", limit)
        .into_response()
}

/// `body`, capped at `limit` bytes.
///
/// A body that reports its end is replaced with an empty one, which allocates
/// nothing and, unlike passing `body` through, holds even if the report is
/// wrong. Any other body is counted, also when its size hint is within the
/// limit: hyper enforces the hints of its own bodies, but this layer accepts
/// every `Body`, and one with a wrong hint must not pass the limit.
fn limit_body(body: Body, limit: usize) -> Body {
    if body.is_end_stream() {
        Body::empty()
    } else {
        Body::new(http_body_util::Limited::new(body, limit))
    }
}

pin_project! {
    /// Response future of [`BodyLimit`].
    #[project = BodyLimitProjection]
    pub(crate) enum BodyLimitFuture<F> {
        Refused { limit: u64 },
        Inner { #[pin] future: F },
    }
}

impl<F, E> Future for BodyLimitFuture<F>
where
    F: Future<Output = Result<Response, E>>,
{
    type Output = Result<Response, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match self.project() {
            BodyLimitProjection::Refused { limit } => Poll::Ready(Ok(too_large(*limit))),
            BodyLimitProjection::Inner { future } => future.poll(cx),
        }
    }
}

/// Bounds concurrently executing handlers.
#[derive(Debug, Clone)]
pub struct AdmissionLayer {
    permits: Option<Arc<Semaphore>>,
    wait: Duration,
}

impl AdmissionLayer {
    /// `max_in_flight = 0` disables admission control.
    pub fn new(max_in_flight: usize, wait: Duration) -> Self {
        Self {
            permits: (max_in_flight > 0).then(|| Arc::new(Semaphore::new(max_in_flight))),
            wait,
        }
    }
}

impl<S> Layer<S> for AdmissionLayer {
    type Service = Admission<S>;
    fn layer(&self, inner: S) -> Self::Service {
        Admission {
            inner,
            permits: self.permits.clone(),
            wait: self.wait,
        }
    }
}

/// Service produced by [`AdmissionLayer`].
#[derive(Debug, Clone)]
pub struct Admission<S> {
    inner: S,
    permits: Option<Arc<Semaphore>>,
    wait: Duration,
}

impl<S> Service<Request<Body>> for Admission<S>
where
    S: Service<Request<Body>, Response = Response> + Clone + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = BoxFuture<'static, Result<Response, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<Body>) -> Self::Future {
        match self.call_unboxed(request) {
            AdmissionFuture::Limited { future } => future,
            AdmissionFuture::Unlimited { future } => Box::pin(future),
        }
    }
}

impl<S> CallUnboxed for Admission<S>
where
    S: Service<Request<Body>, Response = Response> + Clone + Send + 'static,
    S::Future: Send + 'static,
{
    type Unboxed = AdmissionFuture<S::Future, S::Error>;

    fn call_unboxed(&mut self, request: Request<Body>) -> Self::Unboxed {
        let Some(permits) = self.permits.clone() else {
            return AdmissionFuture::Unlimited {
                future: self.inner.call(request),
            };
        };
        // The inner service was driven to readiness by `poll_ready`; take
        // that instance and leave a fresh clone behind (tower's contract).
        let clone = self.inner.clone();
        let mut inner = std::mem::replace(&mut self.inner, clone);
        let wait = self.wait;
        let future = Box::pin(async move {
            let started = Instant::now();
            let permit = match permits.clone().try_acquire_owned() {
                Ok(permit) => Some(permit),
                Err(_) if wait.is_zero() => None,
                Err(_) => tokio::time::timeout(wait, permits.acquire_owned())
                    .await
                    .ok()
                    .and_then(Result::ok),
            };
            let waited = started.elapsed();
            tracing::Span::current()
                .record("alloy.admission.wait_ms", waited.as_secs_f64() * 1_000.0);
            ferrum_alloy_telemetry::evidence::record_admission_wait(waited);
            let Some(permit) = permit else {
                return Ok(Problem::new(ProblemKind::Overloaded)
                    .with_detail("The service is at its concurrent request limit.")
                    .into_response());
            };
            let response = inner.call(request).await;
            drop(permit);
            response
        });
        AdmissionFuture::Limited { future }
    }
}

pin_project! {
    /// Response future of [`Admission`]: boxed only under a limit, where it
    /// also waits for a permit.
    #[project = AdmissionProjection]
    pub(crate) enum AdmissionFuture<F, E> {
        Unlimited { #[pin] future: F },
        Limited { future: BoxFuture<'static, Result<Response, E>> },
    }
}

impl<F, E> Future for AdmissionFuture<F, E>
where
    F: Future<Output = Result<Response, E>>,
{
    type Output = Result<Response, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match self.project() {
            AdmissionProjection::Unlimited { future } => future.poll(cx),
            AdmissionProjection::Limited { future } => future.as_mut().poll(cx),
        }
    }
}

/// Deadline for producing response headers.
#[derive(Debug, Clone, Copy)]
pub struct HeadersDeadlineLayer {
    timeout: Option<Duration>,
}

impl HeadersDeadlineLayer {
    /// `Duration::ZERO` disables the deadline.
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout: (!timeout.is_zero()).then_some(timeout),
        }
    }
}

impl<S> Layer<S> for HeadersDeadlineLayer {
    type Service = HeadersDeadline<S>;
    fn layer(&self, inner: S) -> Self::Service {
        HeadersDeadline {
            inner,
            timeout: self.timeout,
        }
    }
}

/// Service produced by [`HeadersDeadlineLayer`].
#[derive(Debug, Clone)]
pub struct HeadersDeadline<S> {
    inner: S,
    timeout: Option<Duration>,
}

impl<S> Service<Request<Body>> for HeadersDeadline<S>
where
    S: Service<Request<Body>, Response = Response> + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = BoxFuture<'static, Result<Response, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<Body>) -> Self::Future {
        match self.call_unboxed(request) {
            HeadersDeadlineFuture::Unbounded { future } => Box::pin(future),
            bounded => Box::pin(bounded),
        }
    }
}

impl<S> CallUnboxed for HeadersDeadline<S>
where
    S: Service<Request<Body>, Response = Response> + Send + 'static,
    S::Future: Send + 'static,
{
    type Unboxed = HeadersDeadlineFuture<S::Future>;

    fn call_unboxed(&mut self, request: Request<Body>) -> Self::Unboxed {
        let future = self.inner.call(request);
        match self.timeout {
            Some(timeout) => HeadersDeadlineFuture::Unstarted {
                future: Some(future),
                timeout,
            },
            None => HeadersDeadlineFuture::Unbounded { future },
        }
    }
}

pin_project! {
    /// Response future of [`HeadersDeadline`]. The deadline runs from the
    /// first poll, and only that needs a Tokio timer, not the service call.
    #[project = HeadersDeadlineProjection]
    pub(crate) enum HeadersDeadlineFuture<F> {
        Unbounded { #[pin] future: F },
        // `None` only while the first poll moves the future out.
        Unstarted { future: Option<F>, timeout: Duration },
        Bounded { #[pin] future: Timeout<F> },
        Done,
    }
}

impl<F, E> Future for HeadersDeadlineFuture<F>
where
    F: Future<Output = Result<Response, E>>,
{
    type Output = Result<Response, E>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if let HeadersDeadlineProjection::Unstarted { future, timeout } = self.as_mut().project()
            && let Some(future) = future.take()
        {
            let future = tokio::time::timeout(*timeout, future);
            self.set(Self::Bounded { future });
        }
        let polled = empty_on_unwind(
            self.as_mut(),
            || Self::Done,
            |this| match this.project() {
                HeadersDeadlineProjection::Unbounded { future } => future.poll(cx).map(Ok),
                HeadersDeadlineProjection::Bounded { future } => future.poll(cx),
                // Polled again after it completed. `Unstarted` is unreachable:
                // the first poll left it above.
                HeadersDeadlineProjection::Unstarted { .. } | HeadersDeadlineProjection::Done => {
                    Poll::Ready(Ok(Ok(Problem::new(ProblemKind::Internal).into_response())))
                }
            },
        );
        let outcome = ready!(polled);
        // Drops the handler future now, not when the caller drops this one: it
        // may hold a pooled connection or a permit. That cancels cooperative
        // work; it cannot guarantee that a remote side effect was undone.
        self.set(Self::Done);
        Poll::Ready(outcome.unwrap_or_else(|_| {
            Ok(Problem::new(ProblemKind::RequestTimeout)
                .with_detail("The service did not produce a response in time.")
                .into_response())
        }))
    }
}
