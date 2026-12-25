//! Route template capture after routing.
//!
//! The telemetry layer runs before routing so that early rejections are
//! measured, which means the route template is not yet known when a request
//! enters it. [`RecordRouteLayer`], applied with `Router::layer`, runs after
//! route matching (including for the fallback) and writes the matched template
//! into a per-request slot the telemetry layer reads when headers are produced.

#[cfg(feature = "axum")]
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};
#[cfg(feature = "axum")]
use std::sync::{LazyLock, RwLock};
use std::task::{Context, Poll};

use http::Request;
use tower_layer::Layer;
use tower_service::Service;

/// Label for requests the router did not match (its fallback ran).
pub const UNMATCHED_ROUTE: &str = "__unmatched__";
/// Label for responses produced before routing (early rejection), or when no
/// route recorder is installed.
pub const NOT_ROUTED: &str = "__not_routed__";

/// A route label.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RouteLabel {
    /// A matched route template, e.g. `/orders/{id}`.
    Template(Arc<str>),
    /// The router fallback handled the request.
    Unmatched,
}

impl RouteLabel {
    /// The label text.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Template(template) => template,
            Self::Unmatched => UNMATCHED_ROUTE,
        }
    }
}

/// Per-request slot written once after routing.
#[derive(Debug, Clone, Default)]
pub struct RouteSlot(Arc<OnceLock<RouteLabel>>);

impl RouteSlot {
    /// Records the label. Later writes are ignored (nested routers record the
    /// outermost match first, which already contains the full template).
    pub fn set(&self, label: RouteLabel) {
        let _ = self.0.set(label);
    }

    /// The recorded label, if routing happened.
    pub fn get(&self) -> Option<&RouteLabel> {
        self.0.get()
    }
}

/// Reads the route template from request extensions, if the router has
/// already matched (i.e. the caller runs after routing).
pub fn matched_route<B>(request: &Request<B>) -> Option<RouteLabel> {
    #[cfg(feature = "axum")]
    if let Some(path) = request.extensions().get::<axum::extract::MatchedPath>() {
        return Some(RouteLabel::Template(intern_template(path.as_str())));
    }
    request
        .extensions()
        .get::<ExplicitRoute>()
        .map(|r| RouteLabel::Template(Arc::clone(&r.0)))
}

/// Route templates are drawn from the application's route table, a small
/// closed set, so each distinct template is allocated once and shared.
/// axum's `MatchedPath` does not expose its inner `Arc<str>`, hence this
/// cache. The cap only guards against a caller stuffing unbounded values
/// where templates belong; past it, templates are allocated per request
/// as before.
#[cfg(feature = "axum")]
const MAX_INTERNED_TEMPLATES: usize = 4_096;

#[cfg(feature = "axum")]
fn intern_template(template: &str) -> Arc<str> {
    static INTERNED: LazyLock<RwLock<HashSet<Arc<str>>>> =
        LazyLock::new(|| RwLock::new(HashSet::new()));
    intern_in(&INTERNED, MAX_INTERNED_TEMPLATES, template)
}

/// Shares `template` through `interned`, which never holds more than `cap`.
/// Entries are never removed, so once the set is full an unseen template can
/// never enter it and does not need the write lock.
#[cfg(feature = "axum")]
fn intern_in(interned: &RwLock<HashSet<Arc<str>>>, cap: usize, template: &str) -> Arc<str> {
    let full = match interned.read() {
        Ok(set) => {
            if let Some(hit) = set.get(template) {
                return Arc::clone(hit);
            }
            set.len() >= cap
        }
        Err(_) => false,
    };
    let owned: Arc<str> = Arc::from(template);
    if full {
        return owned;
    }
    if let Ok(mut set) = interned.write() {
        if let Some(hit) = set.get(template) {
            return Arc::clone(hit);
        }
        if set.len() < cap {
            set.insert(Arc::clone(&owned));
        }
    }
    owned
}

/// A route template set by non-axum routers or by Alloy's own built-in
/// endpoints (for example health checks).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ExplicitRoute(pub Arc<str>);

impl ExplicitRoute {
    /// The route template `template`, e.g. `/orders/{id}`.
    pub fn new(template: impl Into<Arc<str>>) -> Self {
        Self(template.into())
    }

    /// The route template.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Layer that records the matched route into the request's [`RouteSlot`].
#[derive(Debug, Clone, Copy, Default)]
pub struct RecordRouteLayer;

impl<S> Layer<S> for RecordRouteLayer {
    type Service = RecordRoute<S>;

    fn layer(&self, inner: S) -> Self::Service {
        RecordRoute { inner }
    }
}

/// Service produced by [`RecordRouteLayer`].
#[derive(Debug, Clone)]
pub struct RecordRoute<S> {
    inner: S,
}

impl<S, B> Service<Request<B>> for RecordRoute<S>
where
    S: Service<Request<B>>,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<B>) -> Self::Future {
        if let Some(slot) = request.extensions().get::<RouteSlot>() {
            slot.set(matched_route(&request).unwrap_or(RouteLabel::Unmatched));
        }
        self.inner.call(request)
    }
}

#[cfg(all(test, feature = "axum"))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn templates_are_interned_to_one_allocation() {
        let first = intern_template("/orders/{id}/items");
        let second = intern_template("/orders/{id}/items");
        assert_eq!(&*first, "/orders/{id}/items");
        assert!(Arc::ptr_eq(&first, &second));
        let other = intern_template("/orders/{id}");
        assert!(!Arc::ptr_eq(&first, &other));
    }

    /// At capacity an unseen template is answered while another thread holds
    /// the read lock, so it cannot be waiting for the write lock.
    #[test]
    fn a_full_interner_answers_unseen_templates_without_the_write_lock() {
        for cap in [0usize, 1, 3] {
            let interned = RwLock::new(HashSet::new());
            let known: Vec<_> = (0..cap)
                .map(|n| intern_in(&interned, cap, &format!("/known/{n}")))
                .collect();
            let held = interned.read().unwrap();
            std::thread::scope(|scope| {
                let (send, answered) = std::sync::mpsc::channel();
                let interned = &interned;
                scope.spawn(move || send.send(intern_in(interned, cap, "/unseen")));
                let unseen = answered.recv_timeout(std::time::Duration::from_secs(10));
                drop(held);
                assert_eq!(&*unseen.unwrap(), "/unseen", "cap {cap}");
            });
            assert_eq!(interned.read().unwrap().len(), cap);
            for (n, first) in known.iter().enumerate() {
                let again = intern_in(&interned, cap, &format!("/known/{n}"));
                assert!(Arc::ptr_eq(first, &again));
            }
        }
    }

    #[test]
    fn concurrent_interning_never_exceeds_the_cap() {
        const CAP: usize = 8;
        let interned = RwLock::new(HashSet::new());
        std::thread::scope(|scope| {
            for thread in 0..4 {
                let interned = &interned;
                scope.spawn(move || {
                    for n in 0..200 {
                        let template = format!("/{}/{n}", thread % 2);
                        assert_eq!(&*intern_in(interned, CAP, &template), template);
                    }
                });
            }
        });
        assert_eq!(interned.read().unwrap().len(), CAP);
    }
}
