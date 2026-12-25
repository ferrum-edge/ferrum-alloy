//! The application builder.

use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::get;
use ferrum_alloy_telemetry::peer::SharedClassifier;
use ferrum_alloy_telemetry::{Metrics, RecordRouteLayer, TelemetryLayer, TrustedPeers};
#[cfg(feature = "tls")]
use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use tokio::net::TcpListener;
use tower::ServiceBuilder;
#[cfg(any(feature = "edge", feature = "compression"))]
use tower::util::MapResponseLayer;
use tower_http::catch_panic::CatchPanicLayer;

use crate::config::{AlloyConfig, ConfigError, ConfigIssue, EdgeMode, Overrides};
#[cfg(feature = "diagnostics")]
use crate::diagnostics::{EvidenceStore, Retrieval};
use crate::error::AlloyError;
use crate::health::{self, HealthCheck, Readiness};
use crate::lifecycle::{self, Lifecycle};
use crate::limits::{AdmissionLayer, BodyLimitLayer, HeadersDeadlineLayer};
use crate::management::{self, ManagementState};
use crate::normalize::{NormalizeLayer, panic_response};
#[cfg(feature = "openapi-ui")]
use crate::openapi_ui::DocsUi;
use crate::rate_limit::RateLimiter;
use crate::server::{self, ServeOptions, ServerStats};
use crate::unboxed::Unboxed;

/// Who owns the global tracing subscriber.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum TelemetryInit {
    /// Alloy installs a subscriber (logs, and OTLP export when configured)
    /// unless one is already installed. If the application already installed
    /// one and OTLP export is enabled but not bridged, startup fails instead
    /// of silently dropping traces.
    #[default]
    Auto,
    /// The application owns its subscriber. Alloy never touches global
    /// state; compose `ferrum_alloy::telemetry::otel::OtelPipeline::layer`
    /// yourself for export, and leave `otlp.enabled = false`. The whole
    /// configuration is still validated, as `ferrum-alloy check` validates
    /// it: a set `logging.filter` that `EnvFilter` cannot parse fails
    /// `prepare()` although Alloy installs no filter in this mode.
    ApplicationOwned,
}

/// Builds and runs an Alloy service around an ordinary axum `Router`.
///
/// ```no_run
/// use axum::{Router, routing::get};
/// use ferrum_alloy::AlloyApp;
///
/// # async fn doc() -> Result<(), Box<dyn std::error::Error>> {
/// let router = Router::new().route("/hello", get(|| async { "Hello from Ferrum Alloy" }));
/// AlloyApp::new("hello-api").router(router).run().await?;
/// # Ok(()) }
/// ```
#[must_use]
pub struct AlloyApp {
    name: String,
    router: Option<Router>,
    config_file: Option<PathBuf>,
    explicit_config: Option<AlloyConfig>,
    overrides: Overrides,
    checks: Vec<(String, Arc<dyn HealthCheck>)>,
    telemetry_init: TelemetryInit,
    classifier: Option<SharedClassifier>,
    shutdown_signal: Option<BoxFuture<'static, ()>>,
    openapi: Option<bytes::Bytes>,
    #[cfg(feature = "diagnostics")]
    diagnostics: Option<Arc<dyn crate::diagnostics::DiagnosticsAuthorizer>>,
    prepared: Option<Prepared>,
}

struct Prepared {
    config: AlloyConfig,
    warnings: Vec<ConfigIssue>,
    telemetry: TelemetryGuard,
    metrics: Arc<Metrics>,
}

impl std::fmt::Debug for AlloyApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlloyApp")
            .field("name", &self.name)
            .field("config_file", &self.config_file)
            .field("telemetry_init", &self.telemetry_init)
            .finish_non_exhaustive()
    }
}

impl AlloyApp {
    /// A new application named `name` (an explicit `service.name` override).
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        let mut overrides = Overrides::default();
        overrides.set(&["service", "name"], toml::Value::String(name.clone()));
        Self {
            name,
            router: None,
            config_file: None,
            explicit_config: None,
            overrides,
            checks: Vec::new(),
            telemetry_init: TelemetryInit::Auto,
            classifier: None,
            shutdown_signal: None,
            openapi: None,
            #[cfg(feature = "diagnostics")]
            diagnostics: None,
            prepared: None,
        }
    }

    /// The application router, with its state already supplied
    /// (`Router::with_state`). Its handlers, extractors, and layers are used
    /// as-is.
    ///
    /// Alloy's own paths on the application listener (the health endpoints,
    /// and with `openapi.public` the OpenAPI document and UI) take precedence
    /// over it, so startup fails with [`AlloyError::ShadowedRoute`] when one
    /// of its routes matches one of those paths, for any method. Finding out
    /// runs none of the router's handlers, layers, or fallbacks.
    pub fn router(mut self, router: Router) -> Self {
        self.router = Some(router);
        self
    }

    /// Reads configuration from this TOML file (it must exist). Without it,
    /// `FERRUM_ALLOY_CONFIG` may name a file; otherwise no file is read.
    pub fn config_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.config_file = Some(path.into());
        self
    }

    /// Uses this configuration as-is: no file or environment is read, and
    /// the overrides [`bind`](Self::bind),
    /// [`management_bind`](Self::management_bind), and
    /// [`version`](Self::version) do not apply, whether called before or
    /// after. Set those fields on `config` instead. Only a missing
    /// `service.name` is filled in, from [`new`](Self::new).
    pub fn config(mut self, config: AlloyConfig) -> Self {
        self.explicit_config = Some(config);
        self
    }

    /// Overrides `server.bind`. No effect with [`config`](Self::config).
    pub fn bind(mut self, addr: SocketAddr) -> Self {
        self.overrides
            .set(&["server", "bind"], toml::Value::String(addr.to_string()));
        self
    }

    /// Overrides `management.bind`. No effect with [`config`](Self::config).
    pub fn management_bind(mut self, addr: SocketAddr) -> Self {
        self.overrides.set(
            &["management", "bind"],
            toml::Value::String(addr.to_string()),
        );
        self
    }

    /// Overrides `service.version` (typically `env!("CARGO_PKG_VERSION")`).
    /// No effect with [`config`](Self::config).
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.overrides
            .set(&["service", "version"], toml::Value::String(version.into()));
        self
    }

    /// Registers a cached readiness check.
    pub fn readiness_check(mut self, name: impl Into<String>, check: impl HealthCheck) -> Self {
        self.checks.push((name.into(), Arc::new(check)));
        self
    }

    /// Chooses who owns the global subscriber.
    pub fn telemetry(mut self, init: TelemetryInit) -> Self {
        self.telemetry_init = init;
        self
    }

    /// Replaces the peer trust classifier built from `[trust]`. The
    /// classifier is invoked once per connection with the connection's
    /// `PeerInfo` only (see `TrustClassifier::classify`).
    pub fn trust_classifier(mut self, classifier: SharedClassifier) -> Self {
        self.classifier = Some(classifier);
        self
    }

    /// Replaces the OS shutdown signal (SIGTERM/SIGINT/Ctrl-C).
    pub fn shutdown_signal(mut self, signal: impl Future<Output = ()> + Send + 'static) -> Self {
        self.shutdown_signal = Some(Box::pin(signal));
        self
    }

    /// Registers the OpenAPI document served on the management listener.
    #[cfg(feature = "openapi")]
    pub fn openapi(mut self, document: &utoipa::openapi::OpenApi) -> Self {
        self.openapi = document.to_json().ok().map(bytes::Bytes::from);
        self
    }

    /// Enables authorized, tenant-scoped diagnostic retrieval (ADR 0008).
    ///
    /// Requests the application tags with a tenant
    /// ([`crate::diagnostics::TenantTag`]) are retained in memory within the
    /// `[diagnostics]` bounds, and `GET /diagnostics/v1/requests/{request_id}`
    /// on the management listener serves one tenant's evidence to callers
    /// that `authorizer` admits for that tenant. Startup fails when the
    /// management listener or its rate limit is disabled.
    #[cfg(feature = "diagnostics")]
    pub fn diagnostics_authorizer(
        mut self,
        authorizer: impl crate::diagnostics::DiagnosticsAuthorizer,
    ) -> Self {
        self.diagnostics = Some(Arc::new(authorizer));
        self
    }

    /// Loads and validates configuration and initializes telemetry. Call it
    /// before building resources that need configuration (database pools).
    /// Success is cached: later calls, and running the application, use the
    /// same configuration, and configuration set on the builder afterwards
    /// has no effect.
    pub fn prepare(&mut self) -> Result<&AlloyConfig, AlloyError> {
        if self.prepared.is_none() {
            // Clone, do not take: when validation or telemetry setup
            // fails, a retry must use the same explicit configuration
            // instead of silently loading a file or the environment.
            let (config, source_warnings) = match self.explicit_config.clone() {
                Some(mut config) => {
                    if config.service.name.is_none() {
                        config.service.name = Some(self.name.clone());
                    }
                    (config, Vec::new())
                }
                None => {
                    let (config, sources) =
                        AlloyConfig::load(self.config_file.as_deref(), &self.overrides)?;
                    (config, sources.warnings)
                }
            };
            let mut warnings = config.validate(crate::enabled_features())?;
            warnings.extend(source_warnings.into_iter().map(ConfigIssue::warning));
            let metrics = Arc::new(Metrics::default());
            let telemetry = TelemetryGuard::init(
                self.telemetry_init,
                &config,
                &self.name,
                Arc::clone(&metrics),
            )?;
            for warning in &warnings {
                tracing::warn!(target: "ferrum_alloy::config", "{}", warning.message);
            }
            self.prepared = Some(Prepared {
                config,
                warnings,
                telemetry,
                metrics,
            });
            // The prepared clone is authoritative now.
            self.explicit_config = None;
        }
        match &self.prepared {
            Some(prepared) => Ok(&prepared.config),
            None => Err(AlloyError::Internal(
                "configuration was not prepared".into(),
            )),
        }
    }

    /// Composes everything without serving: the escape hatch for serving the
    /// router yourself. Keep the returned parts alive: they own the telemetry
    /// pipeline and lifecycle.
    pub fn into_parts(mut self) -> Result<AlloyParts, AlloyError> {
        self.prepare()?;
        let Some(prepared) = self.prepared.take() else {
            return Err(AlloyError::Internal(
                "configuration was not prepared".into(),
            ));
        };
        let user_router = self.router.take().ok_or(AlloyError::MissingRouter)?;
        let config = prepared.config;
        let lifecycle = Lifecycle::new(Arc::clone(&prepared.metrics));
        let classifier: SharedClassifier = match self.classifier.take() {
            Some(classifier) => classifier,
            None => Arc::new(
                TrustedPeers::new(&config.trust)
                    .map_err(|e| AlloyError::Internal(e.to_string()))?,
            ),
        };
        let telemetry_layer = TelemetryLayer::new(config.telemetry.clone())
            .map_err(|e| AlloyError::Internal(e.to_string()))?
            .with_classifier(Arc::clone(&classifier))
            .with_metrics(Arc::clone(&prepared.metrics));
        #[cfg(feature = "diagnostics")]
        let evidence = match self.diagnostics.take() {
            Some(authorizer) => {
                crate::diagnostics::check_config(&config)?;
                let store = Arc::new(EvidenceStore::new(&config.diagnostics));
                Some((authorizer, store))
            }
            None => None,
        };
        #[cfg(feature = "diagnostics")]
        let telemetry_layer = match &evidence {
            Some((_, store)) => telemetry_layer.with_evidence_sink(store.clone()),
            None => telemetry_layer,
        };
        let readiness = Arc::new(Readiness::new(
            std::mem::take(&mut self.checks),
            Duration::from_millis(config.health.cache_ttl_ms),
            Duration::from_millis(config.health.check_timeout_ms),
        ));

        // The documentation UI goes wherever the document is served.
        #[cfg(feature = "openapi-ui")]
        let openapi_ui = {
            let openapi = &config.openapi;
            let served = openapi.ui && openapi.serve && self.openapi.is_some();
            served.then(|| DocsUi::new(&openapi.ui_path, &openapi.path))
        };
        let public_document = self
            .openapi
            .as_ref()
            .filter(|_| config.openapi.public && config.openapi.serve);

        // Alloy's paths on the application listener, with the setting that
        // places each there. They take precedence over the application's
        // router, so none may match one of its routes.
        let mut served: Vec<(&'static str, String)> = Vec::new();
        if config.health.app_endpoints {
            let health = &config.health;
            served.push(("health.liveness_path", health.liveness_path.clone()));
            served.push(("health.readiness_path", health.readiness_path.clone()));
        }
        if public_document.is_some() {
            served.push(("openapi.path", config.openapi.path.clone()));
            #[cfg(feature = "openapi-ui")]
            if let Some(ui) = &openapi_ui {
                served.extend(ui.paths().map(|path| ("openapi.ui_path", path)));
            }
        }
        // Checked before any route is added: axum panics on a path served
        // twice, and the builder must return an error instead.
        let mut duplicates = duplicate_paths("application", &served);
        if config.management.enabled {
            let mut paths: Vec<(&'static str, String)> = management::FIXED_PATHS
                .into_iter()
                .map(|path| ("a built-in management route", path.to_owned()))
                .collect();
            if self.openapi.is_some() && config.openapi.serve {
                paths.push(("openapi.path", config.openapi.path.clone()));
            }
            #[cfg(feature = "openapi-ui")]
            if let Some(ui) = &openapi_ui {
                paths.extend(ui.paths().map(|path| ("openapi.ui_path", path)));
            }
            #[cfg(feature = "diagnostics")]
            if evidence.is_some() {
                let route = crate::diagnostics::ROUTE.to_owned();
                paths.push(("diagnostic retrieval", route));
            }
            duplicates.extend(duplicate_paths("management", &paths));
        }
        if !duplicates.is_empty() {
            return Err(ConfigError::Invalid(duplicates).into());
        }

        let mut app = Router::new();
        // Liveness is routed apart from everything else, so that it takes no
        // admission permit (see below).
        let mut liveness: Option<Router> = None;
        // Paths that skip `gateway_required`. The health paths qualify only
        // here, where Alloy's status-only handlers own them for every method;
        // otherwise a request to them would reach the application's router.
        #[cfg(feature = "edge")]
        let mut exempt_paths: Vec<String> = Vec::new();
        if config.health.app_endpoints {
            let health = &config.health;
            #[cfg(feature = "edge")]
            exempt_paths.extend([health.liveness_path.clone(), health.readiness_path.clone()]);
            let live = get(|| async { health::liveness() });
            liveness = Some(Router::new().route(&health.liveness_path, live));
            let (r, l) = (Arc::clone(&readiness), lifecycle.clone());
            app = app.route(
                &health.readiness_path,
                get(move || {
                    let (r, l) = (Arc::clone(&r), l.clone());
                    async move { health::readiness(&r, &l).await }
                }),
            );
        }
        if let Some(document) = public_document {
            let document = document.clone();
            app = app.route(
                &config.openapi.path,
                get(move || {
                    let document = document.clone();
                    async move { management::openapi_response(Some(document)) }
                }),
            );
            #[cfg(feature = "openapi-ui")]
            if let Some(ui) = &openapi_ui {
                app = app.merge(ui.routes::<()>());
            }
        }
        crate::shadow::check(&user_router, &served)?;
        let limit = config.server.request_body_limit_bytes;
        let timeout = Duration::from_millis(config.server.request_timeout_ms);
        let deadline = Unboxed(HeadersDeadlineLayer::new(timeout));
        #[cfg(feature = "edge")]
        let edge_layer = {
            let mut policy_config = ferrum_alloy_edge::EdgePolicyConfig::default();
            policy_config.mode = match config.edge.mode {
                EdgeMode::Standalone => ferrum_alloy_edge::DeploymentMode::Standalone,
                EdgeMode::GatewayPreferred => ferrum_alloy_edge::DeploymentMode::GatewayPreferred,
                EdgeMode::GatewayRequired => ferrum_alloy_edge::DeploymentMode::GatewayRequired,
            };
            policy_config.accept_consumer_identity = config.edge.accept_consumer_identity;
            policy_config
                .trusted_proxies
                .clone_from(&config.edge.trusted_proxies);
            let policy = ferrum_alloy_edge::EdgePolicy::new(policy_config, Arc::clone(&classifier))
                .with_exempt_paths(exempt_paths);
            ferrum_alloy_edge::EdgeLayer::new(policy)
        };
        #[cfg(not(feature = "edge"))]
        let _ = EdgeMode::Standalone;
        // Every route gets the same middleware, outermost first: telemetry,
        // the Edge policy, CORS, compression, the panic boundary, the body
        // limits, then (except for liveness, below) admission, the headers
        // deadline, and normalization. Each `Router::layer` call boxes every
        // route again, and a boxed route is cloned, recursively, on every
        // call, so the layers are composed into one stack and applied with a
        // single call per router instead of one call per layer.
        let outer = ServiceBuilder::new().layer(telemetry_layer);
        #[cfg(feature = "edge")]
        let outer = outer.layer(edge_layer);
        #[cfg(feature = "cors")]
        let outer = outer.option_layer(
            config
                .cors
                .enabled
                .then(|| crate::http_layers::cors(&config.cors))
                .transpose()?,
        );
        #[cfg(feature = "compression")]
        let outer = outer.option_layer(config.compression.enabled.then(|| {
            (
                MapResponseLayer::new(into_axum_response),
                crate::http_layers::compression(&config.compression),
            )
        }));
        // The Edge policy and the compression switch need axum's body type
        // below them; without either, the panic boundary's own boxed body
        // goes straight to telemetry and is not boxed a second time.
        #[cfg(any(feature = "edge", feature = "compression"))]
        let outer = outer.layer(MapResponseLayer::new(into_axum_response));
        let outer = outer
            .layer(CatchPanicLayer::custom(panic_response))
            .layer(Unboxed(BodyLimitLayer::new(limit)))
            .layer(DefaultBodyLimit::max(
                usize::try_from(limit).unwrap_or(usize::MAX),
            ));
        let mut app = app
            .method_not_allowed_fallback(crate::normalize::method_not_allowed_fallback)
            .fallback_service(user_router.layer(RecordRouteLayer))
            .layer(
                outer
                    .clone()
                    .layer(Unboxed(AdmissionLayer::new(
                        config.server.max_in_flight_requests,
                        Duration::from_millis(config.server.admission_wait_timeout_ms),
                    )))
                    .layer(deadline)
                    .layer(Unboxed(NormalizeLayer)),
            );
        // The admission limit bounds the handlers doing work. Liveness does
        // none, and a full budget means the process is busy, not that it
        // needs a restart, so the liveness probe bypasses the limit. It gets
        // every other layer. Readiness stays behind the limit.
        if let Some(liveness) = liveness {
            app = app.merge(
                liveness
                    .method_not_allowed_fallback(crate::normalize::method_not_allowed_fallback)
                    .layer(outer.layer(deadline).layer(Unboxed(NormalizeLayer))),
            );
        }

        let app_stats = Arc::new(ServerStats::default());
        let management_stats = Arc::new(ServerStats::default());
        let management_token = config.management.token.is_some();
        #[cfg(feature = "diagnostics")]
        let diagnostics_retrieval = evidence.is_some();
        let service_name = config
            .service
            .name
            .clone()
            .unwrap_or_else(|| self.name.clone());
        let management_router = config.management.enabled.then(|| {
            let rate_limit = &config.management.rate_limit;
            let rate_limiter = rate_limit
                .enabled
                .then(|| Arc::new(RateLimiter::new(rate_limit)));
            management::router(
                ManagementState {
                    readiness: Arc::clone(&readiness),
                    lifecycle: lifecycle.clone(),
                    token: config.management.token.clone(),
                    service: service_name.clone(),
                    version: config.service.version.clone(),
                    app_stats: Arc::clone(&app_stats),
                    management_stats: Arc::clone(&management_stats),
                    openapi: self.openapi.clone().filter(|_| config.openapi.serve),
                    #[cfg(feature = "openapi-ui")]
                    openapi_ui,
                    rate_limiter,
                    #[cfg(feature = "diagnostics")]
                    diagnostics: evidence.map(|(authorizer, store)| Retrieval {
                        authorizer,
                        store,
                        service: service_name.clone(),
                    }),
                },
                &config.openapi.path,
            )
        });

        #[allow(unused_mut)]
        let mut warnings = prepared.warnings;
        // A private key others could replace is warned about from the file
        // the load actually read.
        #[cfg(feature = "tls")]
        let mut key_warning = |name: &str, warning: Option<String>| {
            if let Some(warning) = warning {
                let message = format!("{name}.key_path: {warning}");
                tracing::warn!(target: "ferrum_alloy::config", "{message}");
                warnings.push(ConfigIssue::warning(message));
            }
        };
        #[cfg(feature = "tls")]
        let tls = match config.server.tls.as_ref() {
            Some(settings) => {
                let (server, warning) = crate::tls::load_reporting_key(settings)
                    .map_err(|e| AlloyError::Tls(e.to_string()))?;
                key_warning("server.tls", warning);
                Some(server)
            }
            None => None,
        };
        #[cfg(feature = "tls")]
        let management_tls = match config
            .management
            .tls
            .as_ref()
            .filter(|_| config.management.enabled)
        {
            Some(settings) => {
                let (server, warning) = crate::tls::load_reporting_key(settings)
                    .map_err(|e| AlloyError::Tls(format!("management.tls: {e}")))?;
                key_warning("management.tls", warning);
                Some(server)
            }
            None => None,
        };

        Ok(AlloyParts {
            router: app,
            management_router,
            lifecycle,
            config,
            warnings,
            telemetry: prepared.telemetry,
            service_name,
            shutdown_signal: self.shutdown_signal.take(),
            app_stats,
            management_stats,
            classifier,
            management_token,
            #[cfg(feature = "diagnostics")]
            diagnostics_retrieval,
            #[cfg(feature = "tls")]
            tls,
            #[cfg(feature = "tls")]
            management_tls,
        })
    }

    /// Binds, serves, and shuts down gracefully on SIGTERM/SIGINT.
    pub async fn run(self) -> Result<(), AlloyError> {
        self.into_parts()?.serve().await
    }
}

/// Boxes a response body into axum's [`Body`](axum::body::Body): the Edge
/// policy writes its rejections in that type, and the compression switch
/// needs one body type whether or not compression is enabled.
#[cfg(any(feature = "edge", feature = "compression"))]
fn into_axum_response<B>(response: http::Response<B>) -> axum::response::Response
where
    B: http_body::Body<Data = bytes::Bytes> + Send + 'static,
    B::Error: Into<axum::BoxError>,
{
    response.map(axum::body::Body::new)
}

/// Describes each of Alloy's own paths on one listener that an earlier one
/// already takes, with the settings that place them there. axum refuses a
/// path routed twice by panicking, so these are found before any route is
/// added.
fn duplicate_paths(listener: &str, served: &[(&'static str, String)]) -> Vec<String> {
    let mut errors = Vec::new();
    for (index, (setting, path)) in served.iter().enumerate() {
        let mut earlier = served.iter().take(index);
        if let Some((other, _)) = earlier.find(|(_, seen)| seen == path) {
            errors.push(format!(
                "{setting} {path} is also served by {other} on the {listener} listener; give each a path of its own"
            ));
        }
    }
    errors
}

/// Everything [`AlloyApp`] composed. Serve [`AlloyParts::router`] yourself,
/// or call [`AlloyParts::serve`].
#[must_use = "dropping the parts shuts down telemetry export"]
pub struct AlloyParts {
    /// The composed application router: health endpoints, Alloy middleware,
    /// and your routes. Serve it with a listener that inserts
    /// `ferrum_alloy::telemetry::PeerInfo` (or axum `ConnectInfo`) so peer
    /// trust can be evaluated.
    pub router: Router,
    /// The management router, when enabled. [`AlloyParts::serve`] and
    /// [`AlloyParts::serve_on`] apply the policy of
    /// [`AlloyParts::check_management_listener`] to the listener they serve,
    /// except that they serve diagnostic retrieval off loopback over the
    /// management TLS loaded from `management.tls`. Without a
    /// management token only minimal probes and separately authorized
    /// diagnostics are accessible. When you serve it yourself, call
    /// [`AlloyParts::check_management_listener`] on your
    /// listener first and do not serve it if that fails; nothing else checks
    /// where it is served. Serve it with a listener that
    /// inserts `ferrum_alloy::telemetry::PeerInfo` (or axum `ConnectInfo`):
    /// its rate limits key clients by that transport address, and requests
    /// without either all share one budget. Behind a proxy or sidecar, every
    /// client is the proxy's address; Istio connects from 127.0.0.6. Add that
    /// address to `management.rate_limit.exempt_networks` only if bypassing
    /// the limits for all proxied clients is intended.
    pub management_router: Option<Router>,
    /// Shutdown coordination.
    pub lifecycle: Lifecycle,
    /// The validated configuration.
    pub config: AlloyConfig,
    /// Non-fatal configuration warnings.
    pub warnings: Vec<ConfigIssue>,
    /// Owns the telemetry pipeline. Call [`TelemetryGuard::shutdown`] at exit.
    pub telemetry: TelemetryGuard,
    service_name: String,
    shutdown_signal: Option<BoxFuture<'static, ()>>,
    app_stats: Arc<ServerStats>,
    /// Connection counters of the management listener, rendered on
    /// `/metrics` next to the application listener's.
    management_stats: Arc<ServerStats>,
    /// The classifier the telemetry layer uses, kept so Alloy's server
    /// can classify each connection once instead of per request.
    classifier: SharedClassifier,
    /// Whether the management router was built with a token.
    management_token: bool,
    /// Whether the management router serves diagnostic retrieval.
    #[cfg(feature = "diagnostics")]
    diagnostics_retrieval: bool,
    #[cfg(feature = "tls")]
    tls: Option<crate::tls::TlsServer>,
    /// TLS of the management listener (`management.tls`).
    #[cfg(feature = "tls")]
    management_tls: Option<crate::tls::TlsServer>,
}

impl std::fmt::Debug for AlloyParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlloyParts")
            .field("service", &self.service_name)
            .field("management", &self.management_router.is_some())
            .finish_non_exhaustive()
    }
}

impl AlloyParts {
    /// Connection counters of the application listener, as rendered on the
    /// management `/metrics` endpoint. They stay readable after serving
    /// returns.
    pub fn app_stats(&self) -> Arc<ServerStats> {
        Arc::clone(&self.app_stats)
    }

    /// Checks that [`AlloyParts::management_router`] may be served on
    /// `listener`, a plain TCP listener you serve yourself, by the address it
    /// is actually bound to: any loopback address is accepted, and another
    /// address only with a management token. With diagnostic retrieval
    /// installed (feature `diagnostics`), another address is refused even
    /// with `management.tls`: Alloy applies that TLS only on the listeners it
    /// serves itself, so serve retrieval off loopback with
    /// [`AlloyParts::serve`] or [`AlloyParts::serve_on`]. An address that
    /// cannot be read is refused.
    ///
    /// Call it before serving the management router on your own listener.
    /// [`AlloyParts::serve_on`] applies the same policy, counting
    /// `management.tls` only when its certificate was loaded when the parts
    /// were composed.
    ///
    /// # Errors
    ///
    /// [`AlloyError::Config`] when the policy refuses the address, and
    /// [`AlloyError::Serve`] when the address cannot be read.
    pub fn check_management_listener(&self, listener: &TcpListener) -> Result<(), AlloyError> {
        self.check_served_listener(listener, false)
    }

    /// Whether Alloy's own management listener serves TLS: the certificate
    /// loaded when the parts were composed, not the (public, mutable)
    /// settings. Reloads replace the material, never the TLS itself.
    fn management_tls_loaded(&self) -> bool {
        #[cfg(feature = "tls")]
        {
            self.management_tls.is_some()
        }
        #[cfg(not(feature = "tls"))]
        {
            false
        }
    }

    /// The listener policy, with `tls` saying whether the listener will be
    /// served over TLS.
    fn check_served_listener(&self, listener: &TcpListener, tls: bool) -> Result<(), AlloyError> {
        let addr = listener.local_addr().map_err(AlloyError::Serve)?;
        let mut errors = Vec::new();
        if let Err(message) = management::check_listener(addr, self.management_token) {
            errors.push(message);
        }
        #[cfg(feature = "diagnostics")]
        if self.diagnostics_retrieval
            && let Err(mut message) =
                crate::diagnostics::check_listener(addr, tls, self.management_token)
        {
            if !tls && self.config.management.tls.is_some() {
                message.push_str(
                    "; management.tls applies only to a listener Alloy serves itself (AlloyParts::serve or serve_on), with the certificate loaded when the parts were composed",
                );
            }
            errors.push(message);
        }
        if errors.is_empty() {
            // Any off-loopback listener served without Alloy's own TLS speaks
            // plain TCP unless the application wraps it in TLS itself.
            if !tls && !addr.ip().is_loopback() {
                if self.config.management.tls.is_some() {
                    tracing::warn!(
                        target: "ferrum_alloy::config",
                        bind = %addr,
                        "the management listener on {addr} is served as plain TCP: management.tls applies only to a listener Alloy serves itself (AlloyParts::serve or serve_on), so supply TLS on your custom listener or the management token crosses the network in cleartext on every request"
                    );
                } else {
                    tracing::warn!(
                        target: "ferrum_alloy::config",
                        bind = %addr,
                        "the management listener on {addr} is off loopback and served as plain TCP without Alloy TLS; supply TLS on your listener or terminate TLS on the same host, or the management token crosses the network in cleartext on every request"
                    );
                }
            }
            Ok(())
        } else {
            Err(ConfigError::Invalid(errors).into())
        }
    }

    /// Binds the configured addresses and serves until shutdown.
    pub async fn serve(self) -> Result<(), AlloyError> {
        let app = TcpListener::bind(self.config.server.bind)
            .await
            .map_err(|source| AlloyError::Bind {
                listener: "application",
                addr: self.config.server.bind,
                source,
            })?;
        let management = match &self.management_router {
            Some(_) => Some(
                TcpListener::bind(self.config.management.bind)
                    .await
                    .map_err(|source| AlloyError::Bind {
                        listener: "management",
                        addr: self.config.management.bind,
                        source,
                    })?,
            ),
            None => None,
        };
        self.serve_on(app, management).await
    }

    /// Serves on already-bound listeners (useful for tests and socket
    /// activation).
    ///
    /// The management listener may be bound to another address than
    /// `management.bind`, but it gets the same access policy, checked against
    /// the address it is actually bound to before either listener serves:
    /// off loopback, a management token is required, and diagnostic
    /// retrieval (feature `diagnostics`) also needs management TLS, as
    /// loaded from `management.tls` when the parts were composed (editing
    /// [`AlloyParts::config`] afterwards changes neither). It fails with
    /// [`AlloyError::Config`] otherwise.
    ///
    /// After shutdown it returns only once no HTTP/2 stream handler is still
    /// running and every TCP connection on both listeners is shut down:
    /// connections still open when `shutdown.drain_timeout_ms` runs out are
    /// force-closed and stream tasks still running are cancelled, and it
    /// also waits for those tasks to finish unwinding. Upgraded (WebSocket)
    /// connections count against `server.max_connections` and are drained
    /// too: still open at the budget, their reads and writes fail and up to
    /// 16 tasks waiting on them are woken, and their TCP connections are shut
    /// down even if the application never polls them, including over TLS.
    /// It waits up to one more second for the application to drop them. An
    /// application-held upgrade may retain its descriptors, connection permit,
    /// and active connection count after this returns, until it is dropped.
    /// Close them gracefully by watching
    /// [`Lifecycle::shutdown_token`].
    pub async fn serve_on(
        mut self,
        app_listener: TcpListener,
        management_listener: Option<TcpListener>,
    ) -> Result<(), AlloyError> {
        // Validation checked `management.bind`, but a listener passed here
        // can be bound anywhere, so the policy is applied again to the
        // address that is actually served, before anything is.
        // TLS counts only as the acceptor actually handed to the server.
        let management_tls = self.management_tls_loaded();
        if self.management_router.is_some()
            && let Some(listener) = &management_listener
        {
            self.check_served_listener(listener, management_tls)?;
        }
        let config = &self.config;
        let options = ServeOptions {
            name: "application",
            classifier: Some(Arc::clone(&self.classifier)),
            max_connections: config.server.max_connections,
            max_header_count: config.server.max_header_count,
            max_header_bytes: config.server.max_header_bytes,
            http2_max_concurrent_streams: config.server.http2_max_concurrent_streams,
            header_read_timeout: Duration::from_millis(config.server.header_read_timeout_ms),
            idle_timeout: Duration::from_millis(config.server.idle_timeout_ms),
            write_stall_timeout: Duration::from_millis(config.server.write_stall_timeout_ms),
            body_read_stall_timeout: Duration::from_millis(
                config.server.body_read_stall_timeout_ms,
            ),
            drain_timeout: Duration::from_millis(config.shutdown.drain_timeout_ms),
            #[cfg(feature = "tls")]
            tls: self.tls.clone(),
        };
        let app_addr = app_listener.local_addr().ok();
        let management_addr = management_listener
            .as_ref()
            .and_then(|l| l.local_addr().ok());
        tracing::info!(
            target: "ferrum_alloy::lifecycle",
            service = %self.service_name,
            listen = ?app_addr,
            management = ?management_addr,
            tls = config.server.tls.is_some(),
            management_tls,
            features = ?crate::enabled_features(),
            "serving"
        );
        let mut app_task = tokio::spawn(server::serve(
            app_listener,
            self.router.clone(),
            options.clone(),
            self.lifecycle.clone(),
            Arc::clone(&self.app_stats),
        ));
        // New handshakes keep getting reloaded material until accepting
        // stops. A panicked reload task must not stop reloads silently:
        // log it (never the panic payload) and keep serving the previous
        // material.
        #[cfg(feature = "tls")]
        if let Some(tls) = self.tls.clone() {
            let stats = Arc::clone(&self.app_stats);
            let stop_accepting = self.lifecycle.stop_accepting().clone();
            tokio::spawn(async move {
                let reload = std::panic::AssertUnwindSafe(crate::tls::reload_until(
                    tls,
                    stats,
                    stop_accepting,
                ));
                if reload.catch_unwind().await.is_err() {
                    tracing::error!(
                        target: "ferrum_alloy::tls",
                        "TLS reload task panicked; certificate reloads have stopped"
                    );
                }
            });
        }
        #[cfg(feature = "tls")]
        if management_listener.is_some()
            && let Some(tls) = self.management_tls.clone()
        {
            let stats = Arc::clone(&self.management_stats);
            let stop_accepting = self.lifecycle.stop_accepting().clone();
            tokio::spawn(async move {
                let reload = std::panic::AssertUnwindSafe(crate::tls::reload_until(
                    tls,
                    stats,
                    stop_accepting,
                ));
                if reload.catch_unwind().await.is_err() {
                    tracing::error!(
                        target: "ferrum_alloy::tls",
                        "management TLS reload task panicked; certificate reloads have stopped"
                    );
                }
            });
        }
        let mut management_task = match (management_listener, self.management_router.clone()) {
            (Some(listener), Some(router)) => Some(tokio::spawn(server::serve(
                listener,
                router,
                ServeOptions {
                    name: "management",
                    max_connections: 64,
                    // The management router has no telemetry layer to
                    // consume a classification; never invoke the
                    // application classifier for its connections.
                    classifier: None,
                    #[cfg(feature = "tls")]
                    tls: self.management_tls.clone(),
                    ..options
                },
                self.lifecycle.clone(),
                Arc::clone(&self.management_stats),
            ))),
            _ => None,
        };

        let signal = self.shutdown_signal.take();
        let token = self.lifecycle.shutdown_token();
        // A listener task that ends on its own (an accept failure, a
        // panic) begins shutdown too: the process must not stay up
        // reporting ready with a dead listener.
        let mut app_result = None;
        let mut management_result = None;
        tokio::select! {
            () = async {
                match signal {
                    Some(signal) => signal.await,
                    None => lifecycle::shutdown_signal().await,
                }
            } => {}
            () = token.cancelled() => {}
            result = &mut app_task => {
                tracing::error!(target: "ferrum_alloy::lifecycle", "application listener ended; shutting down");
                app_result = Some(result);
            }
            result = async {
                match &mut management_task {
                    Some(task) => task.await,
                    None => std::future::pending().await,
                }
            } => {
                tracing::error!(target: "ferrum_alloy::lifecycle", "management listener ended; shutting down");
                management_result = Some(result);
            }
        }
        self.lifecycle.trigger_shutdown();
        let grace = Duration::from_millis(self.config.shutdown.readiness_grace_ms);
        tracing::info!(target: "ferrum_alloy::lifecycle", grace_ms = grace.as_millis() as u64, "shutdown started; readiness reports draining");
        if !grace.is_zero() {
            tokio::select! {
                () = tokio::time::sleep(grace) => {}
                () = lifecycle::shutdown_signal() => {
                    tracing::warn!(target: "ferrum_alloy::lifecycle", "second shutdown signal; skipping readiness grace");
                }
            }
        }
        self.lifecycle.stop_accepting().cancel();
        let mut result = Ok(());
        let outcomes = vec![
            match app_result {
                Some(outcome) => Some(outcome),
                None => Some(app_task.await),
            },
            match (management_result, management_task) {
                (Some(outcome), _) => Some(outcome),
                (None, Some(task)) => Some(task.await),
                (None, None) => None,
            },
        ];
        for outcome in outcomes.into_iter().flatten() {
            match outcome {
                Ok(Ok(())) => {}
                Ok(Err(error)) => result = Err(AlloyError::Serve(error)),
                Err(error) => {
                    result = Err(AlloyError::Internal(format!(
                        "listener task failed: {error}"
                    )))
                }
            }
        }
        // One budget for both: span export first, then the final
        // lifecycle events are logged, then the log queue drains last so
        // those events are written too.
        let flush = Duration::from_millis(self.config.shutdown.telemetry_flush_timeout_ms);
        let flush_started = std::time::Instant::now();
        if let Err(error) = self.telemetry.shutdown_export(flush) {
            tracing::warn!(target: "ferrum_alloy::lifecycle", %error, "telemetry flush incomplete");
        }
        tracing::info!(target: "ferrum_alloy::lifecycle", "shutdown complete");
        // Nothing is left to log a failure to: lines the queue could not
        // write in time are counted by
        // `ferrum_alloy_telemetry::json::dropped_log_lines`.
        let _ = self
            .telemetry
            .shutdown_logging(flush.saturating_sub(flush_started.elapsed()));
        result
    }
}

/// Owns telemetry resources created by Alloy.
pub struct TelemetryGuard {
    #[cfg(feature = "otel")]
    pipeline: Option<ferrum_alloy_telemetry::otel::OtelPipeline>,
    /// How telemetry was set up (`alloy`, `application`, `existing`).
    pub mode: &'static str,
    /// Whether log shutdown was already attempted explicitly. Dropping the
    /// guard then does not start another wait: a stalled log sink would
    /// otherwise hold the process past the shutdown budget it was given.
    logging_stopped: bool,
}

impl std::fmt::Debug for TelemetryGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TelemetryGuard")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

impl TelemetryGuard {
    fn init(
        mode: TelemetryInit,
        config: &AlloyConfig,
        name: &str,
        metrics: Arc<Metrics>,
    ) -> Result<Self, AlloyError> {
        use ferrum_alloy_telemetry::init;
        let _ = (name, &metrics);
        if mode == TelemetryInit::ApplicationOwned {
            if config.otlp.enabled {
                return Err(AlloyError::Telemetry(
                    "otlp.enabled requires Alloy-managed telemetry; with TelemetryInit::ApplicationOwned compose OtelPipeline::layer into your own subscriber and set otlp.enabled = false".into(),
                ));
            }
            return Ok(Self::external("application"));
        }
        if init::global_subscriber_installed() {
            #[cfg(feature = "otel")]
            let bridged = ferrum_alloy_telemetry::otel::layer_active();
            #[cfg(not(feature = "otel"))]
            let bridged = false;
            if config.otlp.enabled && !bridged {
                return Err(AlloyError::Telemetry(
                    "a global tracing subscriber is already installed without an OpenTelemetry layer, so OTLP export would silently lose traces; use TelemetryInit::ApplicationOwned and compose OtelPipeline::layer, or let Alloy install the subscriber".into(),
                ));
            }
            return Ok(Self::external("existing"));
        }
        #[cfg(feature = "otel")]
        if config.otlp.enabled {
            let mut resource = ferrum_alloy_telemetry::otel::ServiceResource::new(
                config
                    .service
                    .name
                    .clone()
                    .unwrap_or_else(|| name.to_owned()),
            );
            resource.version = config.service.version.clone();
            resource.environment = Some(config.service.environment.clone());
            let mut otlp = ferrum_alloy_telemetry::otel::OtlpConfig::default();
            otlp.enabled = true;
            otlp.endpoint = config.otlp.endpoint.clone();
            otlp.timeout_ms = config.otlp.timeout_ms;
            otlp.max_export_retries = config.otlp.max_export_retries;
            otlp.sampling_ratio = config.otlp.sampling_ratio;
            otlp.max_queue_spans = config.otlp.max_queue_spans;
            otlp.max_queue_bytes = config.otlp.max_queue_bytes;
            otlp.max_export_batch = config.otlp.max_export_batch;
            otlp.max_request_bytes = config.otlp.max_request_bytes;
            otlp.scheduled_delay_ms = config.otlp.scheduled_delay_ms;
            let pipeline = init::init_logging_and_otel(&config.logging, &resource, &otlp, metrics)
                .map_err(|e| AlloyError::Telemetry(e.to_string()))?;
            return Ok(Self {
                pipeline: Some(pipeline),
                mode: "alloy",
                logging_stopped: false,
            });
        }
        init::init_logging(&config.logging).map_err(|e| AlloyError::Telemetry(e.to_string()))?;
        Ok(Self::external("alloy"))
    }

    fn external(mode: &'static str) -> Self {
        Self {
            #[cfg(feature = "otel")]
            pipeline: None,
            mode,
            logging_stopped: false,
        }
    }

    /// Flushes and stops span export, then drains the non-blocking log
    /// queue, waiting at most `timeout` in total. Returns an error when
    /// either did not finish in time.
    pub fn shutdown(&mut self, timeout: Duration) -> Result<(), String> {
        let started = std::time::Instant::now();
        let export = self.shutdown_export(timeout);
        let logging = self.shutdown_logging(timeout.saturating_sub(started.elapsed()));
        match (export, logging) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
            (Err(export), Err(logging)) => Err(format!("{export}; {logging}")),
        }
    }

    /// Flushes and stops span export only, waiting at most `timeout`.
    /// Logging keeps working, so the caller can still log the outcome
    /// before [`TelemetryGuard::shutdown_logging`].
    pub fn shutdown_export(&mut self, timeout: Duration) -> Result<(), String> {
        #[cfg(feature = "otel")]
        if let Some(pipeline) = self.pipeline.take() {
            return pipeline.shutdown(timeout).map_err(|e| e.to_string());
        }
        let _ = timeout;
        Ok(())
    }

    /// Drains and stops Alloy's non-blocking log writer
    /// (`logging.non_blocking_queue_lines`), waiting at most `timeout`.
    /// Call it last: lines logged afterwards are dropped and counted. Only
    /// Alloy-installed logging is owned here; an application's own
    /// subscriber keeps its own lifecycle.
    pub fn shutdown_logging(&mut self, timeout: Duration) -> Result<(), String> {
        self.logging_stopped = true;
        if self.mode == "alloy"
            && !ferrum_alloy_telemetry::json::shutdown_nonblocking_stdout(timeout)
        {
            return Err(format!(
                "the log queue did not drain within {} ms; unwritten lines are counted as dropped",
                timeout.as_millis()
            ));
        }
        Ok(())
    }
}

impl Drop for TelemetryGuard {
    fn drop(&mut self) {
        let _ = self.shutdown_export(Duration::from_secs(1));
        // After an explicit log shutdown (finished or timed out), dropping
        // does not wait again; explicit calls can still retry.
        if !self.logging_stopped {
            let _ = self.shutdown_logging(Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod telemetry_guard_tests {
    use super::*;

    /// Once log shutdown was attempted explicitly, dropping the guard
    /// does not start another wait.
    #[test]
    fn drop_does_not_wait_for_logging_again_after_an_explicit_attempt() {
        let mut guard = TelemetryGuard::external("existing");
        assert!(!guard.logging_stopped);
        assert!(guard.shutdown_logging(Duration::ZERO).is_ok());
        assert!(guard.logging_stopped, "the attempt is recorded");
        // Explicit retries remain possible.
        assert!(guard.shutdown_logging(Duration::ZERO).is_ok());
        assert!(guard.logging_stopped);
    }
}
