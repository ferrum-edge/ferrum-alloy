//! JWT bearer verification with JWKS (feature `jwt`), using the maintained
//! `jsonwebtoken` crate.
//!
//! Policy is explicit and fails closed:
//!
//! * only the configured asymmetric algorithms (never `none` or HMAC);
//! * `iss`, `aud`, and `exp` are required; `nbf` is checked when present;
//! * keys come only from the configured JWKS URL — never from `jku`, `x5u`,
//!   or embedded `jwk` headers in the token;
//! * a JWK is used only to verify signatures: one whose `use` is not `sig`,
//!   or whose `key_ops` lack `verify`, is ignored;
//! * a JWK verifies only algorithms its key type and curve support and, when
//!   it declares `alg`, only that algorithm (RFC 8725, section 3.1);
//! * a token is verified against exactly one key: the one whose `kid` and
//!   algorithm match the token's. A token without `kid` is accepted only when
//!   exactly one key could verify it; several matching keys are ambiguous and
//!   the token is rejected;
//! * JWKS refreshes are single-flight, rate-limited (also for unknown
//!   `kid`s), time-bounded, size-bounded, and never follow redirects. Each
//!   runs in its own task, so a caller that stops waiting never cancels it;
//! * a fetched key set is trusted for a bounded lifetime
//!   (`jwks_max_age_ms`, shortened by the response's `Cache-Control:
//!   max-age`) and then revalidated even for known `kid`s, so a key removed
//!   from the JWKS stops verifying;
//! * an expired key set keeps verifying known `kid`s for at most
//!   `jwks_max_stale_ms` while it is revalidated in the background or while
//!   refreshes fail, then verification fails closed;
//! * a JWKS outage is `503 auth-unavailable`, not `401`, also when a failed
//!   refresh leaves a cached key set that holds no key for the token;
//! * every request verifies its token in full, unless
//!   `max_remembered_tokens` is set. An accepted token that is used again can
//!   then be remembered by its digest, so that further uses need no signature
//!   check. It is accepted again only under the same key set, while that may
//!   still be used, and after `exp` and `nbf` are checked again. Rejected
//!   tokens are never remembered;
//! * the token comes from the request's only `Authorization` header: several
//!   are refused (`401`, `error="invalid_request"`) without verifying any,
//!   and `Bearer` with an empty credential counts as no token.
//!
//! Authentication proves who the caller is; [`Authorize`] is where the
//! application decides what they may do. Forwarded identity headers never
//! bypass token verification.

use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::FromRequestParts;
use axum::response::{IntoResponse, Response};
use futures_util::future::BoxFuture;
use http::Request;
use http::header::{HeaderValue, WWW_AUTHENTICATE};
use http::request::Parts;
use jsonwebtoken::jwk::{
    AlgorithmParameters, EllipticCurve, Jwk, JwkSet, KeyAlgorithm, KeyOperations, PublicKeyUse,
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde_json::{Map, Value};
use tokio::sync::watch;
use tower_layer::Layer;
use tower_service::Service;

use crate::config::{
    JwtSettings, MAX_JWKS_LIFETIME_MS, MAX_JWKS_MAX_BYTES, MAX_JWKS_TIMEOUT_MS,
    MAX_JWT_LEEWAY_SECONDS, MAX_JWT_REMEMBERED_TOKENS,
};
use crate::error::AlloyError;
use crate::problem::{Problem, ProblemKind, sanitize_detail};
use crate::verified_tokens::{Clock, VerifiedTokens};
use ferrum_alloy_telemetry::cache::CacheControl;

/// A verified caller.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Principal {
    /// `sub`, when the token has one. A token whose `sub` is present but
    /// not a string is rejected.
    pub subject: Option<String>,
    /// `iss`.
    pub issuer: String,
    /// `aud` values.
    pub audiences: Vec<String>,
    /// Scopes from `scope` (a space-separated string) or, without it, `scp`
    /// (an array of strings). Any other shape yields no scopes (array
    /// members that are not strings are skipped), so scope checks fail
    /// closed; the raw claim stays in [`Principal::claims`].
    pub scopes: Vec<String>,
    /// All claims, as the token carries them. `exp`, `nbf`, `iss`, `aud`
    /// and `sub` are validated; every other claim (`iat`, `jti`, custom
    /// claims) is passed through uninterpreted.
    pub claims: Map<String, Value>,
}

impl Principal {
    /// A principal from issuer `issuer` with no subject, audiences, scopes,
    /// or claims. [`JwtLayer`] builds principals only from verified tokens;
    /// this constructor is for tests and for handlers driven outside it.
    /// Assign the other fields as needed.
    pub fn new(issuer: impl Into<String>) -> Self {
        Self {
            subject: None,
            issuer: issuer.into(),
            audiences: Vec::new(),
            scopes: Vec::new(),
            claims: Map::new(),
        }
    }

    /// Returns `true` when the token grants `scope`.
    pub fn has_scope(&self, scope: &str) -> bool {
        self.scopes.iter().any(|s| s == scope)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Principal {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Principal>()
            .cloned()
            .ok_or_else(|| unauthorized(None))
    }
}

/// Why a token was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AuthError {
    /// No bearer token.
    #[error("missing bearer token")]
    Missing,
    /// The token is malformed, expired, or fails a policy check.
    #[error("invalid token: {0}")]
    Invalid(&'static str),
    /// Keys could not be fetched.
    #[error("signing keys unavailable")]
    KeysUnavailable,
}

/// Application authorization policy, evaluated after authentication.
pub trait Authorize: Send + Sync + 'static {
    /// `Err(detail)` denies with `403`. The detail reaches the client
    /// sanitized like framework problem details (control characters
    /// blanked, length bounded); keep it free of secrets regardless.
    fn authorize(&self, principal: &Principal, request: &Parts) -> Result<(), String>;
}

impl<F> Authorize for F
where
    F: Fn(&Principal, &Parts) -> Result<(), String> + Send + Sync + 'static,
{
    fn authorize(&self, principal: &Principal, request: &Parts) -> Result<(), String> {
        self(principal, request)
    }
}

struct Key {
    kid: Option<String>,
    /// The algorithms this key may verify: those its key type supports,
    /// narrowed to its `alg` when the JWK declares one. Never empty.
    algorithms: Vec<Algorithm>,
    key: DecodingKey,
}

impl Key {
    /// The key a JWK contributes, or `None` when it may never verify a token
    /// signature: its `use` is not `sig`, its `key_ops` lack `verify`, its key
    /// type supports no accepted algorithm, or it declares an `alg` that its
    /// key type cannot use.
    fn from_jwk(jwk: &Jwk) -> Option<Self> {
        let common = &jwk.common;
        let signature_use = matches!(common.public_key_use, None | Some(PublicKeyUse::Signature));
        let verify_operation = match &common.key_operations {
            None => true,
            Some(operations) => operations.contains(&KeyOperations::Verify),
        };
        if !signature_use || !verify_operation {
            return None;
        }
        let algorithms: Vec<Algorithm> = key_type_algorithms(&jwk.algorithm)
            .iter()
            .copied()
            .filter(|&algorithm| declared_algorithm_permits(common.key_algorithm, algorithm))
            .collect();
        if algorithms.is_empty() {
            return None;
        }
        let key = DecodingKey::from_jwk(jwk).ok()?;
        Some(Self {
            kid: common.key_id.clone(),
            algorithms,
            key,
        })
    }

    /// Whether this key may verify a token with `kid` and `algorithm`. Any
    /// key's `kid` matches a token without one.
    fn matches(&self, kid: Option<&str>, algorithm: Algorithm) -> bool {
        let kid_matches = kid.is_none() || self.kid.as_deref() == kid;
        kid_matches && self.algorithms.contains(&algorithm)
    }
}

/// The accepted algorithms a JWK's key type and curve support.
fn key_type_algorithms(parameters: &AlgorithmParameters) -> &'static [Algorithm] {
    match parameters {
        AlgorithmParameters::RSA(_) => &[
            Algorithm::RS256,
            Algorithm::RS384,
            Algorithm::RS512,
            Algorithm::PS256,
            Algorithm::PS384,
            Algorithm::PS512,
        ],
        AlgorithmParameters::EllipticCurve(ec) => match ec.curve {
            EllipticCurve::P256 => &[Algorithm::ES256],
            EllipticCurve::P384 => &[Algorithm::ES384],
            _ => &[],
        },
        AlgorithmParameters::OctetKeyPair(okp) if okp.curve == EllipticCurve::Ed25519 => {
            &[Algorithm::EdDSA]
        }
        // Symmetric (`oct`) and unknown key types never verify.
        _ => &[],
    }
}

/// Whether a JWK's declared `alg`, if any, permits `algorithm`. An `alg`
/// this crate does not recognize permits nothing.
fn declared_algorithm_permits(declared: Option<KeyAlgorithm>, algorithm: Algorithm) -> bool {
    match declared {
        None => true,
        Some(declared) => declared == KeyAlgorithm::from(algorithm),
    }
}

/// The keys one refresh fetched and the tokens they verified. The two are
/// published and freed together, so what a late verification remembers never
/// reaches a newer key set.
#[derive(Default)]
struct KeySet {
    keys: Vec<Key>,
    verified: VerifiedTokens,
}

/// Keys to verify a token with.
struct Keys {
    keys: Arc<KeySet>,
    /// Whether the key source vouches for these keys now: they come from a
    /// successful refresh, from a fresh cache, or from a cache whose latest
    /// refresh succeeded within `jwks_min_refresh_interval_ms`. `false` for
    /// cached keys used because a refresh failed or could not run: a token
    /// they cannot verify may be signed by a key the JWKS now holds.
    current: bool,
}

impl Keys {
    /// Keys the key source vouches for now.
    fn current(keys: Arc<KeySet>) -> Self {
        Self {
            keys,
            current: true,
        }
    }
}

struct KeyState {
    keys: Arc<KeySet>,
    /// When the current keys were requested; `None` before the first
    /// successful fetch.
    fetched_at: Option<Instant>,
    /// How long the current keys are fresh.
    lifetime: Duration,
    /// When the last refresh started.
    last_attempt: Option<Instant>,
    /// Refreshes started so far.
    attempts: u64,
    /// The latest refresh: `None` in its channel while it runs, then its
    /// outcome.
    latest: Option<watch::Receiver<Outcome>>,
}

/// The outcome of one refresh, published to every caller waiting on it.
/// `None` until it completes.
type Outcome = Option<RefreshOutcome>;

/// How a finished refresh ended. Built only by [`KeyState::complete`].
#[derive(Clone)]
enum RefreshOutcome {
    /// The JWKS held usable keys; they replaced the cached set.
    Keys(UsableKeys),
    /// The JWKS parsed but held no usable key (none at all, or only keys
    /// this verifier cannot use). An outage, like `Failed`: the cached keys
    /// are kept.
    Unusable,
    /// The fetch failed. The cached keys are kept.
    Failed(AuthError),
}

impl RefreshOutcome {
    /// Whether the refresh left the cached keys in place because the key
    /// source could not supply usable ones.
    fn failed(&self) -> bool {
        match self {
            Self::Keys(_) => false,
            Self::Unusable | Self::Failed(_) => true,
        }
    }
}

/// A key set holding at least one usable key.
#[derive(Clone)]
struct UsableKeys(Arc<KeySet>);

impl UsableKeys {
    fn new(set: KeySet) -> Option<Self> {
        (!set.keys.is_empty()).then(|| Self(Arc::new(set)))
    }
}

impl KeyState {
    /// The one transition out of a refresh. Only usable keys replace the
    /// cached set and its fetch time; an unusable set or a failure keeps
    /// both, so the previous keys age out on schedule.
    fn complete(
        &mut self,
        started: Instant,
        fetched: Result<(KeySet, Duration), AuthError>,
    ) -> RefreshOutcome {
        match fetched.map(|(keys, lifetime)| (UsableKeys::new(keys), lifetime)) {
            Ok((Some(keys), lifetime)) => {
                self.keys = Arc::clone(&keys.0);
                self.fetched_at = Some(started);
                self.lifetime = lifetime;
                RefreshOutcome::Keys(keys)
            }
            Ok((None, _)) => RefreshOutcome::Unusable,
            Err(error) => RefreshOutcome::Failed(error),
        }
    }
}

/// What [`JwtVerifier::refresh`] did.
enum Refresh {
    /// Nothing: the latest refresh started within
    /// `jwks_min_refresh_interval_ms`. `failed` is whether it failed.
    RateLimited { failed: bool },
    /// Nothing: the state lock is poisoned, or there is no runtime to fetch
    /// on.
    Unavailable,
    /// A refresh is running or started after the caller's snapshot; its
    /// outcome arrives on the receiver.
    Started(watch::Receiver<Outcome>),
}

/// A snapshot of the cached key set.
struct Cached {
    keys: Arc<KeySet>,
    freshness: Freshness,
    /// [`KeyState::attempts`] when the snapshot was taken.
    attempts: u64,
}

/// How much the cached key set may be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Freshness {
    /// Within its lifetime.
    Fresh,
    /// Expired, but within `jwks_max_stale_ms`: usable only while a refresh
    /// is in flight, fails, or is rate limited.
    Stale,
    /// Never fetched, or past the stale bound: never used.
    Expired,
}

struct Inner {
    issuer: String,
    audiences: Vec<String>,
    algorithms: Vec<Algorithm>,
    leeway: u64,
    jwks_url: url::Url,
    client: reqwest::Client,
    max_bytes: usize,
    min_refresh: Duration,
    max_age: Duration,
    max_stale: Duration,
    max_remembered_tokens: usize,
    state: RwLock<KeyState>,
}

/// Verifies bearer tokens against a JWKS.
#[derive(Clone)]
pub struct JwtVerifier {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for JwtVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwtVerifier")
            .field("issuer", &self.inner.issuer)
            .field("audiences", &self.inner.audiences)
            .field("algorithms", &self.inner.algorithms)
            .finish_non_exhaustive()
    }
}

/// The JWKS client's policy for an unavailable platform trust store: an
/// `https` JWKS needs it, so construction fails at startup; a loopback
/// `http` JWKS uses the empty root store and never needs it.
fn jwks_tls(
    platform: crate::http_client::PlatformTls,
    jwks_url: &url::Url,
) -> Result<rustls::ClientConfig, AlloyError> {
    use crate::http_client::PlatformTls;
    match platform {
        PlatformTls::Verified(config) => Ok(config),
        PlatformTls::Unavailable { error, .. } if jwks_url.scheme() == "https" => {
            Err(AlloyError::Integration(format!(
                "JWKS TLS: platform trust store unavailable: {error}"
            )))
        }
        PlatformTls::Unavailable { empty_roots, .. } => Ok(empty_roots),
    }
}

fn parse_algorithm(name: &str) -> Result<Algorithm, AlloyError> {
    let algorithm = match name {
        "RS256" => Algorithm::RS256,
        "RS384" => Algorithm::RS384,
        "RS512" => Algorithm::RS512,
        "PS256" => Algorithm::PS256,
        "PS384" => Algorithm::PS384,
        "PS512" => Algorithm::PS512,
        "ES256" => Algorithm::ES256,
        "ES384" => Algorithm::ES384,
        "EdDSA" => Algorithm::EdDSA,
        other => {
            return Err(AlloyError::Integration(format!(
                "auth.jwt.algorithms: {other:?} is not an accepted asymmetric algorithm"
            )));
        }
    };
    Ok(algorithm)
}

impl JwtVerifier {
    /// Builds a verifier from `[auth.jwt]`. Keys are fetched on first use.
    pub fn new(settings: &JwtSettings) -> Result<Self, AlloyError> {
        let url_text = settings
            .jwks_url
            .as_deref()
            .ok_or_else(|| AlloyError::Integration("auth.jwt.jwks_url is required".into()))?;
        let jwks_url = url::Url::parse(url_text)
            .map_err(|e| AlloyError::Integration(format!("auth.jwt.jwks_url: {e}")))?;
        // The transport policy judges the parsed URL that is fetched below,
        // never the original text.
        if !crate::config::jwks_url_policy(&jwks_url) {
            return Err(AlloyError::Integration(
                "auth.jwt.jwks_url must use https (http is allowed only for the literal loopback addresses 127.0.0.1 and [::1], not localhost)".into(),
            ));
        }
        if settings.issuer.is_empty() || settings.audiences.is_empty() {
            return Err(AlloyError::Integration(
                "auth.jwt requires issuer and audiences".into(),
            ));
        }
        if settings.jwks_max_age_ms == 0 {
            return Err(AlloyError::Integration(
                "auth.jwt.jwks_max_age_ms must be greater than zero".into(),
            ));
        }
        if settings.jwks_max_age_ms > MAX_JWKS_LIFETIME_MS
            || settings.jwks_max_stale_ms > MAX_JWKS_LIFETIME_MS
        {
            return Err(AlloyError::Integration(
                "auth.jwt.jwks_max_age_ms and auth.jwt.jwks_max_stale_ms must not exceed 24 hours"
                    .into(),
            ));
        }
        if settings.jwks_min_refresh_interval_ms > settings.jwks_max_age_ms {
            return Err(AlloyError::Integration(
                "auth.jwt.jwks_min_refresh_interval_ms must not exceed auth.jwt.jwks_max_age_ms"
                    .into(),
            ));
        }
        if settings.jwks_timeout_ms == 0 || settings.jwks_timeout_ms > MAX_JWKS_TIMEOUT_MS {
            return Err(AlloyError::Integration(format!(
                "auth.jwt.jwks_timeout_ms must be within 1..={MAX_JWKS_TIMEOUT_MS}"
            )));
        }
        if settings.jwks_max_bytes == 0 || settings.jwks_max_bytes > MAX_JWKS_MAX_BYTES {
            return Err(AlloyError::Integration(format!(
                "auth.jwt.jwks_max_bytes must be within 1..={MAX_JWKS_MAX_BYTES}"
            )));
        }
        // The validation library adds and subtracts the leeway from the
        // current epoch time in `u64`; an unbounded leeway underflows it.
        if settings.leeway_seconds > MAX_JWT_LEEWAY_SECONDS {
            return Err(AlloyError::Integration(format!(
                "auth.jwt.leeway_seconds must not exceed {MAX_JWT_LEEWAY_SECONDS}"
            )));
        }
        if settings.max_remembered_tokens > MAX_JWT_REMEMBERED_TOKENS {
            return Err(AlloyError::Integration(format!(
                "auth.jwt.max_remembered_tokens must not exceed {MAX_JWT_REMEMBERED_TOKENS}"
            )));
        }
        let algorithms = settings
            .algorithms
            .iter()
            .map(|a| parse_algorithm(a))
            .collect::<Result<Vec<_>, _>>()?;
        if algorithms.is_empty() {
            return Err(AlloyError::Integration(
                "auth.jwt.algorithms must not be empty".into(),
            ));
        }
        let tls = jwks_tls(
            crate::http_client::platform_tls()
                .map_err(|e| AlloyError::Integration(format!("JWKS TLS: {e}")))?,
            &jwks_url,
        )?;
        let mut client = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .timeout(Duration::from_millis(settings.jwks_timeout_ms))
            .redirect(reqwest::redirect::Policy::none());
        // Plain `http` is allowed only to a literal loopback address, and only
        // because it never leaves this host: an environment proxy
        // (`HTTP_PROXY`) would carry the key set off-host in cleartext.
        if jwks_url.scheme() == "http" {
            client = client.no_proxy();
        }
        let client = client
            .build()
            .map_err(|e| AlloyError::Integration(format!("JWKS client: {e}")))?;
        Ok(Self {
            inner: Arc::new(Inner {
                issuer: settings.issuer.clone(),
                audiences: settings.audiences.clone(),
                algorithms,
                leeway: settings.leeway_seconds,
                jwks_url,
                client,
                max_bytes: settings.jwks_max_bytes,
                min_refresh: Duration::from_millis(settings.jwks_min_refresh_interval_ms),
                max_age: Duration::from_millis(settings.jwks_max_age_ms),
                max_stale: Duration::from_millis(settings.jwks_max_stale_ms),
                max_remembered_tokens: settings.max_remembered_tokens,
                state: RwLock::new(KeyState {
                    keys: Arc::default(),
                    fetched_at: None,
                    lifetime: Duration::ZERO,
                    last_attempt: None,
                    attempts: 0,
                    latest: None,
                }),
            }),
        })
    }

    /// The cached keys and how far they may be trusted. A poisoned lock
    /// yields no keys.
    fn cached(&self) -> Cached {
        let Ok(state) = self.inner.state.read() else {
            return Cached {
                keys: Arc::default(),
                freshness: Freshness::Expired,
                attempts: 0,
            };
        };
        let stale_until = state.lifetime.saturating_add(self.inner.max_stale);
        let freshness = match state.fetched_at.map(|at| at.elapsed()) {
            Some(age) if age < state.lifetime => Freshness::Fresh,
            Some(age) if age < stale_until => Freshness::Stale,
            _ => Freshness::Expired,
        };
        Cached {
            keys: Arc::clone(&state.keys),
            freshness,
            attempts: state.attempts,
        }
    }

    /// The freshness lifetime of a JWKS response; see [`jwks_lifetime`].
    fn lifetime(&self, headers: &http::HeaderMap) -> Duration {
        jwks_lifetime(headers, self.inner.min_refresh, self.inner.max_age)
    }

    async fn fetch(&self) -> Result<(KeySet, Duration), AuthError> {
        let mut response = self
            .inner
            .client
            .get(self.inner.jwks_url.clone())
            .send()
            .await
            .map_err(|_| AuthError::KeysUnavailable)?;
        if !response.status().is_success() {
            return Err(AuthError::KeysUnavailable);
        }
        let lifetime = self.lifetime(response.headers());
        if response
            .content_length()
            .is_some_and(|len| len > self.inner.max_bytes as u64)
        {
            return Err(AuthError::KeysUnavailable);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| AuthError::KeysUnavailable)?
        {
            if body.len() + chunk.len() > self.inner.max_bytes {
                return Err(AuthError::KeysUnavailable);
            }
            body.extend_from_slice(&chunk);
        }
        let set: JwkSet = serde_json::from_slice(&body).map_err(|_| AuthError::KeysUnavailable)?;
        let keys = set.keys.iter().filter_map(Key::from_jwk).collect();
        Ok((self.key_set(keys), lifetime))
    }

    /// `keys` with no tokens verified yet.
    fn key_set(&self, keys: Vec<Key>) -> KeySet {
        KeySet {
            keys,
            verified: VerifiedTokens::new(self.inner.max_remembered_tokens),
        }
    }

    /// Starts a refresh, or joins the one in flight. Refreshes are single
    /// flight and start at most once per `jwks_min_refresh_interval_ms`.
    /// `seen` is [`Cached::attempts`] from the caller's snapshot: a caller
    /// whose snapshot predates the latest refresh uses that refresh's
    /// outcome instead of fetching again.
    ///
    /// The fetch runs in its own task, so a caller that stops waiting (a
    /// disconnected client, a deadline) never cancels it. If the task ends
    /// without publishing an outcome, a later request clears its rate-limit
    /// timestamp and can start a replacement refresh.
    fn refresh(&self, seen: u64) -> Refresh {
        self.clear_abandoned();
        // Fast path under the read lock: join the latest refresh, or honour
        // the rate limit.
        match self.inner.state.read() {
            Ok(state) => {
                if let Some(pending) = self.pending(&state, seen) {
                    return pending;
                }
            }
            // A poisoned lock never refreshes; `cached` already fails closed.
            Err(_) => return Refresh::Unavailable,
        }
        let Ok(mut state) = self.inner.state.write() else {
            return Refresh::Unavailable;
        };
        if let Some(pending) = self.pending(&state, seen) {
            return pending;
        }
        // Outside a Tokio runtime there is nothing to run the fetch on.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return Refresh::Unavailable;
        };
        // Recorded before the fetch, so the rate limit counts from here. Age
        // is measured from here too, so fetch latency counts against the
        // lifetime.
        let started = Instant::now();
        let (sender, receiver) = watch::channel(None);
        state.last_attempt = Some(started);
        state.attempts = state.attempts.wrapping_add(1);
        state.latest = Some(receiver.clone());
        drop(state);
        let verifier = self.clone();
        runtime.spawn(async move {
            let fetched = verifier.fetch().await;
            verifier.record(started, fetched, &sender);
        });
        Refresh::Started(receiver)
    }

    /// The refresh a caller must use instead of starting one: the latest
    /// one while it runs or when it started after the caller's snapshot, or
    /// none while the rate limit holds.
    fn pending(&self, state: &KeyState, seen: u64) -> Option<Refresh> {
        if let Some(latest) = &state.latest {
            // A task that ended without an outcome (a panic, or a runtime
            // shutting down) closed its channel: it is not running.
            let running = latest.borrow().is_none() && latest.has_changed().is_ok();
            let completed_after_snapshot = latest.borrow().is_some() && state.attempts != seen;
            if running || completed_after_snapshot {
                return Some(Refresh::Started(latest.clone()));
            }
        }
        let recent = state.last_attempt.map(|at| at.elapsed());
        if recent.is_some_and(|age| age < self.inner.min_refresh) {
            let failed = state.latest.as_ref().is_some_and(refresh_failed);
            return Some(Refresh::RateLimited { failed });
        }
        None
    }

    /// Removes the rate limit left by a refresh task that ended without
    /// publishing an outcome. Normal completions keep their timestamp.
    fn clear_abandoned(&self) {
        let Ok(mut state) = self.inner.state.write() else {
            return;
        };
        let abandoned = state
            .latest
            .as_ref()
            .is_some_and(|latest| latest.borrow().is_none() && latest.has_changed().is_err());
        if abandoned {
            state.last_attempt = None;
            state.latest = None;
        }
    }

    /// Records a finished refresh (see [`KeyState::complete`]) and
    /// publishes its outcome to the callers waiting on it.
    fn record(
        &self,
        started: Instant,
        fetched: Result<(KeySet, Duration), AuthError>,
        sender: &watch::Sender<Outcome>,
    ) {
        // Holds a replaced set until the state lock is released: freeing its
        // tokens may start a thread, and a panic there would poison the lock.
        let _replaced = self.cached().keys;
        let outcome = match self.inner.state.write() {
            Ok(mut state) => state.complete(started, fetched),
            // A poisoned lock fails closed, as in `cached`.
            Err(_) => RefreshOutcome::Failed(AuthError::KeysUnavailable),
        };
        match &outcome {
            RefreshOutcome::Keys(_) => {}
            RefreshOutcome::Unusable => {
                tracing::warn!(target: "ferrum_alloy::jwt", "JWKS refresh returned no usable keys");
            }
            RefreshOutcome::Failed(_) => {
                tracing::warn!(target: "ferrum_alloy::jwt", "JWKS refresh failed");
            }
        }
        sender.send_replace(Some(outcome));
    }

    /// Waits for a refresh (single flight, rate limited) and returns the
    /// keys to verify with. A successful refresh's keys are used as fetched,
    /// even when the fetch took longer than their lifetime. Otherwise the
    /// cached keys are used while fresh or stale, and never once expired;
    /// they are current only when the rate limit holds against a refresh
    /// that succeeded.
    async fn refreshed(&self, seen: u64) -> Result<Keys, AuthError> {
        let (current, failure) = match self.refresh(seen) {
            Refresh::RateLimited { failed } => (!failed, AuthError::KeysUnavailable),
            Refresh::Unavailable => (false, AuthError::KeysUnavailable),
            Refresh::Started(mut receiver) => {
                let outcome = receiver
                    .wait_for(|outcome| outcome.is_some())
                    .await
                    .ok()
                    .and_then(|outcome| outcome.clone());
                if outcome.is_none() {
                    self.clear_abandoned();
                }
                match outcome {
                    Some(RefreshOutcome::Keys(keys)) => return Ok(Keys::current(keys.0)),
                    Some(RefreshOutcome::Unusable) | None => (false, AuthError::KeysUnavailable),
                    Some(RefreshOutcome::Failed(error)) => (false, error),
                }
            }
        };
        let cached = self.cached();
        if cached.freshness == Freshness::Expired || cached.keys.keys.is_empty() {
            return Err(failure);
        }
        Ok(Keys {
            keys: cached.keys,
            current,
        })
    }

    /// The one key that may verify a token with `kid` and `algorithm`, if
    /// any. Several such keys are ambiguous, and none of them is tried.
    fn select<'k>(
        set: &'k KeySet,
        kid: Option<&str>,
        algorithm: Algorithm,
    ) -> Result<Option<&'k DecodingKey>, AuthError> {
        let mut candidates = set.keys.iter().filter(|k| k.matches(kid, algorithm));
        match (candidates.next(), candidates.next()) {
            (None, _) => Ok(None),
            (Some(key), None) => Ok(Some(&key.key)),
            (Some(_), Some(_)) => Err(AuthError::Invalid("ambiguous signing key")),
        }
    }

    /// The time to check a remembered token's `exp` and `nbf` against;
    /// `None` when the system clock reads less than the leeway after 1970.
    fn clock(&self) -> Option<Clock> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        Clock::new(now.as_secs(), self.inner.leeway)
    }

    /// Verifies a compact JWS and returns the principal.
    ///
    /// Only plain JWTs are accepted: a header carrying `crit`, `enc`,
    /// `zip`, or `cty` (with any value, `null` included), or an explicit
    /// `typ` other than `JWT` or `at+jwt` in their bare or
    /// `application/`-prefixed spellings (case-insensitive), is rejected
    /// before any key is fetched.
    pub async fn verify(&self, token: &str) -> Result<Principal, AuthError> {
        if token.len() > 16 * 1024 {
            return Err(AuthError::Invalid("token too large"));
        }
        // Typed header fields are `Option`s, so an explicit
        // `"crit": null` deserializes exactly like an absent member;
        // presence of these members is judged on the raw header.
        if raw_header_carries_unsupported_member(token) {
            return Err(AuthError::Invalid("unsupported token header"));
        }
        let header = decode_header(token).map_err(|_| AuthError::Invalid("malformed token"))?;
        // This verifier understands no `crit` extension, and `enc`/`zip`/
        // `cty` mark encrypted, compressed, or nested tokens rather than
        // the plain JWTs accepted here (RFC 7515 §4.2, RFC 8725 §3.11).
        // `jku`/`x5u`/`jwk` stay ignored: keys come only from the JWKS.
        if header.crit.is_some()
            || header.enc.is_some()
            || header.zip.is_some()
            || header.cty.is_some()
        {
            return Err(AuthError::Invalid("unsupported token header"));
        }
        if let Some(typ) = &header.typ {
            // Only the `application/` prefix may be present or omitted
            // (RFC 7515 §4.1.9); other prefixes are different types.
            let accepted = ["jwt", "at+jwt", "application/jwt", "application/at+jwt"]
                .iter()
                .any(|accepted| typ.eq_ignore_ascii_case(accepted));
            if !accepted {
                return Err(AuthError::Invalid("unsupported token type"));
            }
        }
        if !self.inner.algorithms.contains(&header.alg) {
            return Err(AuthError::Invalid("algorithm not allowed"));
        }
        let kid = header.kid.as_deref();
        let alg = header.alg;
        let cached = self.cached();
        let keys = match cached.freshness {
            // Expiry takes precedence over selection errors: the refreshed
            // set may no longer be ambiguous or may contain usable keys.
            Freshness::Expired => self.refreshed(cached.attempts).await?,
            Freshness::Fresh => {
                if Self::select(&cached.keys, kid, alg)?.is_some() {
                    Keys::current(cached.keys)
                } else {
                    self.refreshed(cached.attempts).await?
                }
            }
            // Past its lifetime but within the stale bound: verify now and
            // revalidate in the background, so no request waits on the JWKS.
            // A stale set that cannot answer (no key, or several) waits for
            // the refresh instead.
            Freshness::Stale => {
                if matches!(Self::select(&cached.keys, kid, alg), Ok(Some(_))) {
                    self.refresh(cached.attempts);
                    Keys::current(cached.keys)
                } else {
                    self.refreshed(cached.attempts).await?
                }
            }
        };
        let key = match Self::select(&keys.keys, kid, alg) {
            Ok(Some(key)) => key,
            // Several matching keys are a problem with the key set, not with
            // its availability: `401` whether or not a refresh failed.
            Err(error) => return Err(error),
            Ok(None) if keys.current => return Err(AuthError::Invalid("unknown signing key")),
            // No cached key can verify the token, and the key source could
            // not say whether it holds one now: an outage, not a bad token.
            Ok(None) => return Err(AuthError::KeysUnavailable),
        };
        // Looked up only now, so that a remembered token takes every step
        // above, refreshes included, exactly like any other.
        let verified = &keys.keys.verified;
        let digest = verified.digest(token);
        if let Some(digest) = &digest
            && let Some(clock) = self.clock()
            && let Some(principal) = verified.get(digest, clock)
        {
            return Ok(Principal::clone(&principal));
        }
        let mut validation = Validation::new(header.alg);
        validation.algorithms = vec![header.alg];
        validation.set_issuer(&[self.inner.issuer.as_str()]);
        validation.set_audience(&self.inner.audiences);
        validation.set_required_spec_claims(&["exp", "iss", "aud"]);
        validation.validate_exp = true;
        validation.validate_nbf = true;
        validation.leeway = self.inner.leeway;
        let data = decode::<Map<String, Value>>(token, key, &validation)
            .map_err(|_| AuthError::Invalid("signature or claims rejected"))?;
        let claims = data.claims;
        // The validation library also accepts an `iss` array containing
        // the configured issuer; `iss` is a single StringOrURI (RFC 7519
        // §4.1.1), and `Principal.issuer` must be what the token carries.
        if claims.get("iss").and_then(Value::as_str) != Some(self.inner.issuer.as_str()) {
            return Err(AuthError::Invalid("signature or claims rejected"));
        }
        // `sub` is optional, but a present one must be a StringOrURI (RFC
        // 7519 §4.1.2). The validation library type-checks it only when a
        // subject is required, so a numeric or null `sub` is refused here
        // instead of becoming a principal without a subject.
        let subject = match claims.get("sub") {
            None => None,
            Some(Value::String(subject)) => Some(subject.clone()),
            Some(_) => return Err(AuthError::Invalid("signature or claims rejected")),
        };
        let audiences = match claims.get("aud") {
            Some(Value::String(aud)) => vec![aud.clone()],
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        let scopes = match (claims.get("scope"), claims.get("scp")) {
            (Some(Value::String(scope)), _) => {
                scope.split_whitespace().map(str::to_owned).collect()
            }
            (_, Some(Value::Array(items))) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        let principal = Principal {
            subject,
            issuer: self.inner.issuer.clone(),
            audiences,
            scopes,
            claims,
        };
        if let Some(digest) = digest
            && let Some(clock) = self.clock()
        {
            verified.insert(digest, &principal, clock);
        }
        Ok(principal)
    }

    /// A layer requiring a valid token on the wrapped routes.
    pub fn layer(&self) -> JwtLayer {
        JwtLayer {
            verifier: self.clone(),
            authorizer: None,
        }
    }
}

/// Whether the token's raw JOSE header carries a `crit`, `enc`, `zip`,
/// or `cty` member (any value, `null` included) or a non-string `typ`.
/// Typed deserialization cannot distinguish an explicit `null` from an
/// absent member, so presence is judged on the decoded header object.
/// Anything undecodable is left for `decode_header` to reject as
/// malformed.
fn raw_header_carries_unsupported_member(token: &str) -> bool {
    let Some(segment) = token.split('.').next() else {
        return false;
    };
    let Some(bytes) = decode_base64url(segment) else {
        return false;
    };
    let Ok(header) = serde_json::from_slice::<Map<String, Value>>(&bytes) else {
        return false;
    };
    ["crit", "enc", "zip", "cty"]
        .iter()
        .any(|member| header.contains_key(*member))
        || matches!(header.get("typ"), Some(value) if !value.is_string())
}

/// Decodes one base64url segment (unpadded, as JWS uses; trailing
/// padding is tolerated). Returns `None` on anything malformed.
fn decode_base64url(segment: &str) -> Option<Vec<u8>> {
    fn symbol(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some(u32::from(byte - b'A')),
            b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
            b'-' => Some(62),
            b'_' => Some(63),
            _ => None,
        }
    }
    let segment = segment.trim_end_matches('=');
    if segment.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(segment.len() * 3 / 4);
    let mut accumulator: u32 = 0;
    let mut held = 0u32;
    for byte in segment.bytes() {
        accumulator = (accumulator << 6) | symbol(byte)?;
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((accumulator >> held) as u8);
            // Keep only the not-yet-emitted bits, so the accumulator
            // never grows across the segment.
            accumulator &= (1 << held) - 1;
        }
    }
    Some(out)
}

/// The freshness lifetime of a JWKS response: `Cache-Control: max-age`
/// minus `Age` when present, else `max_age`, bounded below by `min_refresh`
/// and above by `max_age`. `no-cache` and `no-store` count as `max-age=0`,
/// and with several the most conservative wins.
///
/// Directives are split like every other `Cache-Control` reader in Alloy
/// ([`CacheControl`]): a comma inside a quoted string does not end a
/// directive, so `ext="a, max-age=1"` holds no `max-age`. An unterminated
/// quoted string could hide any directive, so it counts as `max-age=0`: the
/// keys are revalidated as soon as `min_refresh` allows, never kept longer
/// on a guess.
fn jwks_lifetime(headers: &http::HeaderMap, min_refresh: Duration, max_age: Duration) -> Duration {
    let directives = CacheControl::parse(headers);
    let mut fresh_for: Option<u64> = directives.is_malformed().then_some(0);
    for directive in directives.iter() {
        let seconds = if directive.eq_ignore_ascii_case("no-cache")
            || directive.eq_ignore_ascii_case("no-store")
        {
            Some(0)
        } else {
            match directive.split_once('=') {
                Some((name, seconds)) if name.trim().eq_ignore_ascii_case("max-age") => {
                    seconds.trim().trim_matches('"').parse::<u64>().ok()
                }
                _ => None,
            }
        };
        // Several directives: the most conservative wins.
        if let Some(seconds) = seconds {
            fresh_for = Some(fresh_for.map_or(seconds, |current| current.min(seconds)));
        }
    }
    let age = headers
        .get(http::header::AGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(Duration::ZERO, Duration::from_secs);
    fresh_for
        .map_or(max_age, Duration::from_secs)
        .saturating_sub(age)
        .min(max_age)
        .max(min_refresh)
}

/// Whether a refresh completed and failed.
fn refresh_failed(latest: &watch::Receiver<Outcome>) -> bool {
    latest.borrow().as_ref().is_some_and(RefreshOutcome::failed)
}

fn unauthorized(error: Option<&AuthError>) -> Problem {
    let challenge = match error {
        None | Some(AuthError::Missing) => HeaderValue::from_static("Bearer"),
        Some(_) => HeaderValue::from_static("Bearer error=\"invalid_token\""),
    };
    Problem::new(ProblemKind::Unauthorized)
        .with_detail("A valid bearer token is required.")
        .with_header(WWW_AUTHENTICATE, challenge)
}

/// Several `Authorization` headers: refused without verifying any of them,
/// with the RFC 6750 `invalid_request` challenge ("uses more than one method
/// for including an access token"). The status stays `401 unauthorized`, so
/// clients see one problem type for every authentication failure.
fn ambiguous() -> Problem {
    Problem::new(ProblemKind::Unauthorized)
        .with_detail("Send exactly one Authorization header.")
        .with_header(
            WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer error=\"invalid_request\""),
        )
}

fn rejection(error: &AuthError) -> Response {
    match error {
        AuthError::KeysUnavailable => Problem::new(ProblemKind::AuthUnavailable)
            .with_detail("Signing keys could not be retrieved; try again later.")
            .into_response(),
        other => unauthorized(Some(other)).into_response(),
    }
}

/// Layer produced by [`JwtVerifier::layer`].
#[derive(Clone)]
pub struct JwtLayer {
    verifier: JwtVerifier,
    authorizer: Option<Arc<dyn Authorize>>,
}

impl std::fmt::Debug for JwtLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwtLayer").finish_non_exhaustive()
    }
}

impl JwtLayer {
    /// Adds an authorization policy evaluated after authentication.
    #[must_use]
    pub fn with_authorizer(mut self, authorizer: impl Authorize) -> Self {
        self.authorizer = Some(Arc::new(authorizer));
        self
    }
}

impl<S> Layer<S> for JwtLayer {
    type Service = JwtService<S>;
    fn layer(&self, inner: S) -> Self::Service {
        JwtService {
            inner,
            verifier: self.verifier.clone(),
            authorizer: self.authorizer.clone(),
        }
    }
}

/// Service produced by [`JwtLayer`].
#[derive(Clone)]
pub struct JwtService<S> {
    inner: S,
    verifier: JwtVerifier,
    authorizer: Option<Arc<dyn Authorize>>,
}

impl<S> std::fmt::Debug for JwtService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwtService").finish_non_exhaustive()
    }
}

impl<S> Service<Request<Body>> for JwtService<S>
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
        let clone = self.inner.clone();
        let mut inner = std::mem::replace(&mut self.inner, clone);
        let verifier = self.verifier.clone();
        let authorizer = self.authorizer.clone();
        Box::pin(async move {
            let token = match crate::bearer::sole(request.headers()) {
                Ok(Some(token)) => token.to_owned(),
                Ok(None) => return Ok(rejection(&AuthError::Missing)),
                Err(crate::bearer::Ambiguous) => {
                    tracing::debug!(
                        target: "ferrum_alloy::jwt",
                        "several Authorization headers rejected"
                    );
                    return Ok(ambiguous().into_response());
                }
            };
            let principal = match verifier.verify(&token).await {
                Ok(principal) => principal,
                Err(error) => {
                    tracing::debug!(target: "ferrum_alloy::jwt", %error, "bearer token rejected");
                    return Ok(rejection(&error));
                }
            };
            let (mut parts, body) = request.into_parts();
            if let Some(authorizer) = &authorizer
                && let Err(detail) = authorizer.authorize(&principal, &parts)
            {
                return Ok(Problem::new(ProblemKind::Forbidden)
                    .with_detail(sanitize_detail(&detail))
                    .into_response());
            }
            parts.extensions.insert(principal);
            inner.call(Request::from_parts(parts, body)).await
        })
    }
}

/// Extension so callers can write `settings.verifier()`.
impl JwtSettings {
    /// Builds a [`JwtVerifier`].
    pub fn verifier(&self) -> Result<JwtVerifier, AlloyError> {
        JwtVerifier::new(self)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::{Arc, Weak};
    use std::time::{Duration, Instant};

    use http::header::{AGE, CACHE_CONTROL, HeaderMap, HeaderValue};
    use jsonwebtoken::{Algorithm, EncodingKey, Header, encode, jwk::Jwk};
    use serde_json::{Value, json};
    use tokio::sync::watch;

    use super::{
        AuthError, Clock, JwtSettings, JwtVerifier, Key, KeySet, Principal, jwks_lifetime, jwks_tls,
    };
    use crate::http_client::tests::{handshake, unavailable, verified_by_test_ca};
    use crate::verified_tokens::TokenDigest;

    fn signing_key() -> EncodingKey {
        let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        EncodingKey::from_ec_der(&pair.serialize_der())
    }

    fn claims() -> Value {
        let exp = jsonwebtoken::get_current_timestamp() + 7_200;
        json!({ "iss": "https://issuer.test", "aud": "orders-api", "sub": "user-1", "exp": exp })
    }

    fn sign_claims(key: &EncodingKey, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some("k1".into());
        encode(&header, claims, key).unwrap()
    }

    fn sign(key: &EncodingKey) -> String {
        sign_claims(key, &claims())
    }

    /// A verifier that no JWKS answers, so it holds only the keys given to
    /// [`publish`].
    fn sized_verifier(key: &EncodingKey, max_remembered_tokens: usize) -> JwtVerifier {
        let mut settings = JwtSettings::new("https://issuer.test", vec!["orders-api".into()]);
        settings.algorithms = vec!["ES256".into()];
        settings.jwks_url = Some("http://127.0.0.1:9/jwks".into());
        settings.max_remembered_tokens = max_remembered_tokens;
        let verifier = JwtVerifier::new(&settings).unwrap();
        publish(&verifier, key);
        verifier
    }

    fn verifier(key: &EncodingKey) -> JwtVerifier {
        sized_verifier(key, 1_024)
    }

    /// Completes a refresh whose JWKS holds `key` as `k1`.
    fn publish(verifier: &JwtVerifier, key: &EncodingKey) {
        let mut jwk = Jwk::from_encoding_key(key, Algorithm::ES256).unwrap();
        jwk.common.key_id = Some("k1".into());
        let keys = verifier.key_set(vec![Key::from_jwk(&jwk).unwrap()]);
        let fetched = Ok((keys, Duration::from_secs(300)));
        verifier.record(Instant::now(), fetched, &watch::Sender::new(None));
    }

    /// Stores `principal` for a token with `digest`, as two verifications do.
    fn store(keys: &KeySet, digest: TokenDigest, principal: &Principal, clock: Clock) {
        for _ in 0..2 {
            keys.verified.insert(digest, principal, clock);
        }
    }

    /// Verifies `token` until it is remembered, then renames the remembered
    /// subject, so that an answer shows whether it came from memory.
    async fn remember(verifier: &JwtVerifier, token: &str) {
        for _ in 0..2 {
            verifier.verify(token).await.unwrap();
        }
        let (keys, clock) = (verifier.cached().keys, verifier.clock().unwrap());
        let digest = keys.verified.digest(token).unwrap();
        let stored = keys.verified.get(&digest, clock);
        let mut principal = Principal::clone(&stored.expect("the token is remembered"));
        principal.subject = Some("remembered".into());
        store(&keys, digest, &principal, clock);
    }

    /// The remembered principal of `token`, which does not keep it.
    fn remembered(verifier: &JwtVerifier, token: &str) -> Weak<Principal> {
        let keys = verifier.cached().keys;
        let digest = keys.verified.digest(token).unwrap();
        let stored = keys.verified.get(&digest, verifier.clock().unwrap());
        Arc::downgrade(&stored.expect("the token is remembered"))
    }

    /// Waits for a principal that is freed in the background.
    async fn freed(principal: &Weak<Principal>) {
        for _ in 0..500 {
            if principal.upgrade().is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the principal is still in memory");
    }

    async fn subject(verifier: &JwtVerifier, token: &str) -> Result<String, AuthError> {
        let principal = verifier.verify(token).await?;
        Ok(principal.subject.unwrap())
    }

    const REJECTED: AuthError = AuthError::Invalid("signature or claims rejected");

    #[tokio::test]
    async fn a_repeated_token_is_answered_from_memory() {
        let key = signing_key();
        let (verifier, token) = (verifier(&key), sign(&key));
        let first = verifier.verify(&token).await.unwrap();
        for _ in 0..3 {
            assert_eq!(verifier.verify(&token).await.unwrap(), first);
        }
        remember(&verifier, &token).await;
        assert_eq!(subject(&verifier, &token).await.unwrap(), "remembered");
    }

    /// Every refresh ends what was remembered: a token is verified again
    /// even when the same key is published again, and refused when another
    /// key has taken its `kid`.
    #[tokio::test]
    async fn a_refreshed_key_set_verifies_a_remembered_token_again() {
        let key = signing_key();
        let (verifier, token) = (verifier(&key), sign(&key));
        remember(&verifier, &token).await;
        publish(&verifier, &key);
        assert_eq!(subject(&verifier, &token).await.unwrap(), "user-1");
        remember(&verifier, &token).await;
        publish(&verifier, &signing_key());
        assert_eq!(subject(&verifier, &token).await, Err(REJECTED));
    }

    /// A verification that outlives its key set reaches only that set's
    /// memory, which goes with the last request that uses it.
    #[tokio::test]
    async fn a_late_verification_leaves_the_new_key_set_alone() {
        let key = signing_key();
        let (verifier, token) = (sized_verifier(&key, 8), sign(&key));
        let late = verifier.verify(&token).await.unwrap();
        let retired = verifier.cached().keys;
        publish(&verifier, &key);
        remember(&verifier, &token).await;

        let clock = verifier.clock().unwrap();
        for index in 0..20 {
            let digest = retired.verified.digest(&format!("{index}")).unwrap();
            store(&retired, digest, &late, clock);
        }
        assert_eq!(retired.verified.stored(), Some(8));
        assert_eq!(subject(&verifier, &token).await.unwrap(), "remembered");

        assert_eq!(Arc::strong_count(&retired), 1, "freed with this request");
    }

    /// A refresh frees the claims of the tokens the replaced keys verified.
    #[tokio::test]
    async fn a_refresh_forgets_every_remembered_token() {
        let key = signing_key();
        let (verifier, token) = (verifier(&key), sign(&key));
        remember(&verifier, &token).await;
        let principal = remembered(&verifier, &token);
        assert!(principal.upgrade().is_some());
        publish(&verifier, &key);
        assert_eq!(verifier.cached().keys.verified.stored(), None);
        freed(&principal).await;
    }

    /// The request that uses a replaced key set last hands its tokens to the
    /// blocking pool, whose only thread is busy here, instead of freeing them
    /// itself. A failed refresh replaces nothing and leaves nothing to free.
    #[test]
    fn the_last_reader_of_a_replaced_key_set_does_not_free_its_tokens() {
        let mut runtime = tokio::runtime::Builder::new_current_thread();
        let runtime = runtime.enable_all().max_blocking_threads(1).build();
        runtime.unwrap().block_on(async {
            let key = signing_key();
            let (verifier, token) = (verifier(&key), sign(&key));
            remember(&verifier, &token).await;
            let principal = remembered(&verifier, &token);
            let (release, busy) = std::sync::mpsc::channel::<()>();
            tokio::task::spawn_blocking(move || busy.recv());

            let reader = verifier.cached().keys;
            let failed = Err(AuthError::KeysUnavailable);
            verifier.record(Instant::now(), failed, &watch::Sender::new(None));
            assert_eq!(Arc::strong_count(&reader), 2, "still the current set");
            publish(&verifier, &key);
            assert_eq!(Arc::strong_count(&reader), 1, "held by the reader only");
            drop(reader);
            assert!(principal.upgrade().is_some(), "left to the pool");
            drop(release);
            freed(&principal).await;
        });
    }

    /// The token was remembered while the clock read an hour later. Set back,
    /// the clock decides as it would for a new token.
    #[tokio::test]
    async fn a_remembered_token_is_refused_when_the_clock_steps_back_before_its_nbf() {
        let key = signing_key();
        let verifier = verifier(&key);
        let later = jsonwebtoken::get_current_timestamp() + 3_600;
        let mut claims = claims();
        claims["nbf"] = json!(later);
        let token = sign_claims(&key, &claims);
        let mut principal = Principal::new("https://issuer.test");
        principal.claims = serde_json::from_value(claims).unwrap();
        let keys = verifier.cached().keys;
        let digest = keys.verified.digest(&token).unwrap();
        let clock = Clock::new(later, 30).unwrap();
        store(&keys, digest, &principal, clock);
        assert!(keys.verified.get(&digest, clock).is_some());
        assert_eq!(subject(&verifier, &token).await, Err(REJECTED));
    }

    #[tokio::test]
    async fn a_poisoned_lock_verifies_in_full() {
        let key = signing_key();
        let (verifier, token) = (sized_verifier(&key, 8), sign(&key));
        remember(&verifier, &token).await;
        verifier.cached().keys.verified.poison();
        for _ in 0..3 {
            assert_eq!(subject(&verifier, &token).await.unwrap(), "user-1");
        }
    }

    #[tokio::test]
    async fn a_size_of_zero_remembers_nothing() {
        let key = signing_key();
        let (verifier, token) = (sized_verifier(&key, 0), sign(&key));
        for _ in 0..3 {
            assert_eq!(subject(&verifier, &token).await.unwrap(), "user-1");
        }
        assert_eq!(verifier.cached().keys.verified.stored(), None);
    }

    #[tokio::test]
    async fn a_changed_signature_is_never_answered_from_memory() {
        let key = signing_key();
        let (verifier, token) = (verifier(&key), sign(&key));
        remember(&verifier, &token).await;
        let signature = token.rfind('.').unwrap() + 1;
        for position in [signature, signature + 40, signature + 84] {
            let mut changed = token.clone().into_bytes();
            changed[position] = if changed[position] == b'A' {
                b'B'
            } else {
                b'A'
            };
            let changed = String::from_utf8(changed).unwrap();
            assert_eq!(subject(&verifier, &changed).await, Err(REJECTED));
        }
        assert_eq!(subject(&verifier, &token).await.unwrap(), "remembered");
    }

    /// A stale key set answers at once and is revalidated in the background,
    /// also when the answer comes from memory.
    #[tokio::test]
    async fn a_remembered_token_refreshes_a_stale_key_set() {
        let key = signing_key();
        let (verifier, token) = (verifier(&key), sign(&key));
        remember(&verifier, &token).await;
        verifier.inner.state.write().unwrap().lifetime = Duration::ZERO;
        assert_eq!(subject(&verifier, &token).await.unwrap(), "remembered");
        assert_eq!(verifier.inner.state.read().unwrap().attempts, 1);
    }

    #[tokio::test]
    async fn an_expired_key_set_never_answers_from_memory() {
        let key = signing_key();
        let (verifier, token) = (verifier(&key), sign(&key));
        remember(&verifier, &token).await;
        verifier.inner.state.write().unwrap().fetched_at = None;
        let refused = subject(&verifier, &token).await;
        assert_eq!(refused, Err(AuthError::KeysUnavailable));
    }

    /// Intentional difference from `AlloyClient`: an `https` JWKS needs the
    /// platform trust store, so its absence fails construction; a loopback
    /// `http` JWKS never needs it and gets the empty root store.
    #[test]
    fn only_an_https_jwks_requires_the_platform_trust_store() {
        let https = url::Url::parse("https://idp.example/jwks").unwrap();
        let error = jwks_tls(unavailable(), &https).unwrap_err().to_string();
        assert!(
            error.contains(
                "JWKS TLS: platform trust store unavailable: unexpected error: no platform roots"
            ),
            "{error}"
        );
        let http = url::Url::parse("http://127.0.0.1:8080/jwks").unwrap();
        assert!(jwks_tls(unavailable(), &http).is_ok());
    }

    /// A working platform verifier is used as is, for an `https` or a
    /// loopback `http` JWKS.
    #[test]
    fn a_working_platform_verifier_is_used_for_any_jwks() {
        for url in ["https://idp.example/jwks", "http://127.0.0.1:8080/jwks"] {
            let (platform, server) = verified_by_test_ca();
            let config = jwks_tls(platform, &url::Url::parse(url).unwrap()).unwrap();
            handshake(config, server).expect(url);
        }
    }

    fn lifetime_of(cache_control: &[&'static str], age: Option<&'static str>) -> Duration {
        let mut headers = HeaderMap::new();
        for value in cache_control {
            headers.append(CACHE_CONTROL, HeaderValue::from_static(value));
        }
        if let Some(age) = age {
            headers.insert(AGE, HeaderValue::from_static(age));
        }
        jwks_lifetime(&headers, Duration::from_secs(5), Duration::from_secs(3_600))
    }

    /// `max-age` shortens the configured maximum but never extends it, and
    /// never goes below the refresh interval; `no-cache`, `no-store`, and
    /// several directives take the most conservative reading.
    #[test]
    fn jwks_lifetime_is_bounded_by_the_settings() {
        let secs = Duration::from_secs;
        assert_eq!(lifetime_of(&[], None), secs(3_600), "no header");
        assert_eq!(lifetime_of(&["max-age=600"], None), secs(600));
        assert_eq!(lifetime_of(&["public, MAX-AGE=600"], None), secs(600));
        assert_eq!(lifetime_of(&["max-age=\"600\""], None), secs(600));
        assert_eq!(lifetime_of(&["max-age=600"], Some("100")), secs(500));
        assert_eq!(lifetime_of(&["max-age=86400"], None), secs(3_600));
        assert_eq!(lifetime_of(&["max-age=1"], None), secs(5));
        assert_eq!(lifetime_of(&["no-store"], None), secs(5));
        assert_eq!(lifetime_of(&["max-age=600, no-cache"], None), secs(5));
        assert_eq!(lifetime_of(&["max-age=600", "max-age=60"], None), secs(60));
        assert_eq!(lifetime_of(&["max-age=junk"], None), secs(3_600));
    }

    /// A comma inside a quoted string does not end a directive (#279, the
    /// split #236 gave the telemetry cache check): the quoted text is no
    /// `max-age`, and an unterminated quote revalidates early.
    #[test]
    fn jwks_lifetime_ignores_directives_inside_quoted_strings() {
        let secs = Duration::from_secs;
        assert_eq!(
            lifetime_of(&["ext=\"a, max-age=1\", max-age=600"], None),
            secs(600)
        );
        assert_eq!(lifetime_of(&["ext=\"a, no-store\""], None), secs(3_600));
        assert_eq!(
            lifetime_of(&["ext=\"a\\\", max-age=1\", max-age=600"], None),
            secs(600),
            "an escaped quote does not end the quoted string"
        );
        assert_eq!(
            lifetime_of(&["max-age=600, ext=\"a, max-age=900"], None),
            secs(5),
            "unterminated: the most conservative lifetime"
        );
        assert_eq!(
            lifetime_of(&["max-age=600", "ext=\"open"], None),
            secs(5),
            "a malformed value in any Cache-Control header"
        );
    }
}
