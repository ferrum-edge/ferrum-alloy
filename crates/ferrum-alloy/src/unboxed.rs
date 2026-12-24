//! Alloy's own middleware without a boxed future per layer.
//!
//! The public services in [`crate::limits`] and [`crate::normalize`] name a
//! `BoxFuture` as their future type, which is part of the public API. In the
//! composed application each of those boxes would be an allocation per
//! request, so `AlloyApp` applies the same layers through [`Unboxed`], whose
//! future is the layer's named one.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::Body;
use http::Request;
use tower_layer::Layer;
use tower_service::Service;

/// Runs `poll` on a place that owns a future, and replaces what is there with
/// `emptied()` if that panics. The panic boundary answers while the caller
/// still holds the place, so without this the future's guards, such as an
/// operation's recorder, would end after the request did. An `async` block
/// drops what it holds the same way.
pub(crate) fn empty_on_unwind<T, R>(
    place: Pin<&mut T>,
    emptied: fn() -> T,
    poll: impl FnOnce(Pin<&mut T>) -> R,
) -> R {
    struct Emptier<'a, T> {
        place: Pin<&'a mut T>,
        emptied: fn() -> T,
    }
    impl<T> Drop for Emptier<'_, T> {
        fn drop(&mut self) {
            self.place.set((self.emptied)());
        }
    }
    // Dropped only by an unwinding `poll`.
    let mut emptier = Emptier { place, emptied };
    let result = poll(emptier.place.as_mut());
    std::mem::forget(emptier);
    result
}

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

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use std::convert::Infallible;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;
    use std::time::Duration;

    use axum::response::Response;
    use tower::service_fn;

    use super::*;
    use crate::limits::HeadersDeadlineLayer;
    use crate::normalize::NormalizeLayer;

    /// The panic boundary answers while it still holds the future, so what the
    /// handler held must be gone by then.
    #[tokio::test]
    async fn a_panicking_handler_is_dropped_before_the_panic_leaves_the_layer() {
        fn held_after_a_panic<L>(layer: L) -> usize
        where
            L: Layer<BoxedHandler>,
            L::Service: CallUnboxed,
        {
            let guard = Arc::new(());
            let held = Arc::clone(&guard);
            let handler: BoxedHandler =
                tower::util::BoxService::new(service_fn(move |_| Panics(Arc::clone(&held))));
            let mut service = Unboxed(layer).layer(handler);
            let mut future = Box::pin(service.call(Request::new(Body::empty())));
            drop(service);
            let mut cx = Context::from_waker(std::task::Waker::noop());
            let polled = catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(&mut cx)));
            assert!(polled.is_err(), "the panic still reaches the boundary");
            Arc::strong_count(&guard) - 1
        }
        assert_eq!(held_after_a_panic(NormalizeLayer), 0);
        assert_eq!(
            held_after_a_panic(HeadersDeadlineLayer::new(Duration::ZERO)),
            0
        );
        assert_eq!(
            held_after_a_panic(HeadersDeadlineLayer::new(Duration::from_secs(60))),
            0
        );
    }

    type BoxedHandler = tower::util::BoxService<Request<Body>, Response, Infallible>;

    struct Panics(#[allow(dead_code)] Arc<()>);

    impl Future for Panics {
        type Output = Result<Response, Infallible>;

        fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
            panic!("handler panicked")
        }
    }
}
