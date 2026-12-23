//! Alloy's own middleware without a boxed future per layer.
//!
//! The public services in [`crate::limits`] and [`crate::normalize`] name a
//! `BoxFuture` as their future type, which is part of the public API. In the
//! composed application each of those boxes would be an allocation per
//! request, so `AlloyApp` applies the same layers through [`Unboxed`], whose
//! future is the layer's named one.

use std::future::Future;
use std::task::{Context, Poll};

use axum::body::Body;
use http::Request;
use tower_layer::Layer;
use tower_service::Service;

/// A service that can also be called without boxing its future.
pub(crate) trait CallUnboxed: Service<Request<Body>> {
    /// The future the service's own `call` boxes.
    type Unboxed: Future<Output = Result<Self::Response, Self::Error>>;

    fn call_unboxed(&mut self, request: Request<Body>) -> Self::Unboxed;
}

/// Applies a layer, or calls the service it produced, without the box.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Unboxed<T>(pub(crate) T);

impl<L, S> Layer<S> for Unboxed<L>
where
    L: Layer<S>,
{
    type Service = Unboxed<L::Service>;

    fn layer(&self, inner: S) -> Self::Service {
        Unboxed(self.0.layer(inner))
    }
}

impl<S> Service<Request<Body>> for Unboxed<S>
where
    S: CallUnboxed,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Unboxed;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.0.poll_ready(cx)
    }

    fn call(&mut self, request: Request<Body>) -> Self::Future {
        self.0.call_unboxed(request)
    }
}
