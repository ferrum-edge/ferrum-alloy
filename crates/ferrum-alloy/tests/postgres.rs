//! PostgreSQL integration. Tests marked `#[ignore]` need a real database at
//! `FERRUM_ALLOY_TEST_DATABASE_URL`; CI provides one in a service container.
//!
//! The fault-injection tests hold pooled connections, sleep inside the
//! database, and terminate backends. Every fault stays inside this test
//! process or the database it is given. Span fields are captured with a
//! test-local subscriber and, where a diagnosis is asserted, converted to
//! OTLP/JSON and fed through the public offline importer.

#![cfg(feature = "postgres")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use ferrum_alloy::config::{DatabaseSettings, Secret};
use ferrum_alloy::health::HealthCheck;
use ferrum_alloy::{AlloyApp, postgres};
use ferrum_alloy_diagnostics::model::{
    Confidence, DiagnosticReport, Producer, ProducerKind, Severity,
};
use ferrum_alloy_diagnostics::otlp::{ImportLimits, import};
use ferrum_alloy_diagnostics::rules::{Thresholds, analyze};
use serde_json::{Value, json};
use sqlx::{Connection, PgPool};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;

fn settings(url: &str) -> DatabaseSettings {
    let mut settings = DatabaseSettings::default();
    settings.url = Some(Secret::new(url));
    settings.acquire_timeout_ms = 500;
    settings
}

fn database_url() -> String {
    std::env::var("FERRUM_ALLOY_TEST_DATABASE_URL")
        .expect("set FERRUM_ALLOY_TEST_DATABASE_URL to run database tests")
}

#[tokio::test]
async fn invalid_urls_fail_without_revealing_the_secret() {
    let error = postgres::connect(&settings("mysql://user:hunter2@db/x"), "test").unwrap_err();
    let text = error.to_string();
    assert!(text.contains("not a valid PostgreSQL URL"), "{text}");
    assert!(!text.contains("hunter2"));
    assert!(
        postgres::connect(&DatabaseSettings::default(), "test").is_err(),
        "missing url"
    );
    assert!(postgres::connect(&settings("postgres://u:hunter2@[::1:bad/x"), "test").is_err());
}

/// SQLx logs unrecognized URL parameters with their values and then
/// ignores them, so `connect` rejects them first — naming the parameter,
/// never its value.
#[tokio::test]
async fn unrecognized_url_parameters_are_rejected_without_their_values() {
    for (url, parameter) in [
        (
            "postgres://u:p@127.0.0.1/db?sslpassword=hunter2secret",
            "sslpassword",
        ),
        ("postgres://u:p@127.0.0.1/db?sslmod=verify-full", "sslmod"),
        (
            "postgres://u:p@127.0.0.1/db?%73slpassword=hunter2secret",
            "sslpassword",
        ),
        (
            "postgres://u:p@127.0.0.1/db?connect_timeout=5",
            "connect_timeout",
        ),
        (
            "postgres://u:p@127.0.0.1/db?options[statement_timeout=5",
            "options[statement_timeout",
        ),
        ("postgres://u:p@127.0.0.1/db?options[]=5", "options[]"),
    ] {
        let error = postgres::connect(&settings(url), "test").unwrap_err();
        let text = error.to_string();
        assert!(text.contains("unrecognized connection parameter"), "{text}");
        assert!(text.contains(parameter), "{text}");
        assert!(!text.contains("hunter2secret"), "{text}");
        assert!(!text.contains("verify-full"), "{text}");
    }
    // A `?` inside unencoded userinfo makes the rest of the credential
    // look like a query key to a naive scanner; it must never be echoed.
    let error = postgres::connect(
        &settings("postgres://user:prefix?hunter2secret@127.0.0.1/db"),
        "test",
    )
    .unwrap_err();
    assert!(
        !error.to_string().contains("hunter2secret"),
        "malformed userinfo must not leak: {error}"
    );
    // Everything SQLx recognizes keeps working, `options[...]` included.
    // The parser SQLx uses strips tabs and newlines from the URL, so a
    // name split by one is the recognized name, not an unknown one.
    for url in [
        "postgres://u:p@127.0.0.1/db?sslmode=require&sslrootcert=/tmp/ca.pem",
        "postgres://u:p@127.0.0.1/db?statement-cache-capacity=10&options[statement_timeout]=5",
        "postgres://u:p@127.0.0.1/db?sslmode=require#fragment",
        "postgres://u:p@127.0.0.1/db?sslmo\nde=require",
        "postgres://u:p@127.0.0.1/db?sslmode=require&\t",
        "postgres://u:p@127.0.0.1/db",
    ] {
        assert!(
            postgres::connect(&settings(url), "test").is_ok(),
            "{url} must still connect"
        );
    }
}

/// Runs one test of this binary again with another environment, because changing
/// the environment of a threaded process is unsound. Returns `false` in that
/// second run.
fn rerun_with(test: &str, environment: &[(&str, Option<&str>)]) -> bool {
    const RERUN: &str = "ALLOY_TEST_POSTGRES_RERUN";
    if std::env::var_os(RERUN).is_some() {
        return false;
    }
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", test]).env(RERUN, "1");
    for (name, value) in environment {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("1 passed"), "{stdout}");
    true
}

#[tokio::test]
async fn a_remote_host_never_falls_back_to_plaintext_by_default() {
    use sqlx::postgres::PgSslMode;
    // An inherited address would count for every URL without one.
    if std::env::var_os("PGHOSTADDR").is_some()
        && rerun_with(
            "a_remote_host_never_falls_back_to_plaintext_by_default",
            &[("PGHOSTADDR", None)],
        )
    {
        return;
    }
    // `PgSslMode` has no `PartialEq`; compare its `Debug` names.
    let mode = |url: &str| {
        let mode = postgres::connect(&settings(url), "test")
            .unwrap()
            .connect_options()
            .get_ssl_mode();
        format!("{mode:?}")
    };
    let name = |mode: PgSslMode| format!("{mode:?}");
    // `prefer` would fall back to plaintext: raised to `require` (#182).
    for remote in [
        "postgres://u:p@db.example/x?sslmode=prefer",
        "postgres://u:p@10.0.0.5:5432/x?sslmode=prefer",
        "postgres://u:p@127.0.0.1.example/x?sslmode=prefer",
        // A DNS name is not a destination check, `localhost` included.
        "postgres://u:p@localhost/x?sslmode=prefer",
        "postgres://u:p@LOCALHOST/x?sslmode=prefer",
        // SQLx dials `hostaddr`, not the host; the last one wins.
        "postgres://u:p@127.0.0.1/x?sslmode=prefer&hostaddr=203.0.113.9",
        "postgres://u:p@[::1]/x?hostaddr=2001:db8::9&sslmode=prefer",
        "postgres://u:p@127.0.0.1/x?sslmode=prefer&hostaddr=127.0.0.1&hostaddr=203.0.113.9",
        // A tunnel on this host may lead to another one.
        "postgres://u:p@db.example/x?sslmode=prefer&hostaddr=127.0.0.1",
    ] {
        assert_eq!(mode(remote), name(PgSslMode::Require), "{remote}");
    }
    // Without `sslmode` in the URL, SQLx takes `PGSSLMODE`, which is kept as
    // set; only its absence (`prefer`) is raised.
    if std::env::var_os("PGSSLMODE").is_none() {
        for remote in ["postgres://u:p@db.example/x", "postgres://u:p@localhost/x"] {
            assert_eq!(mode(remote), name(PgSslMode::Require), "{remote}");
        }
    }
    // Stronger and explicit plaintext modes are kept as written.
    for (url, expected) in [
        (
            "postgres://u:p@db.example/x?sslmode=verify-full",
            PgSslMode::VerifyFull,
        ),
        (
            "postgres://u:p@db.example/x?sslmode=verify-ca",
            PgSslMode::VerifyCa,
        ),
        (
            "postgres://u:p@db.example/x?sslmode=require",
            PgSslMode::Require,
        ),
        (
            "postgres://u:p@db.example/x?sslmode=disable",
            PgSslMode::Disable,
        ),
        (
            "postgres://u:p@db.example/x?sslmode=allow",
            PgSslMode::Allow,
        ),
    ] {
        assert_eq!(mode(url), name(expected), "{url}");
    }
    // Local development is unaffected.
    for local in [
        "postgres://u:p@127.0.0.1:5432/x?sslmode=prefer",
        "postgres://u:p@127.0.0.2/x?sslmode=prefer",
        "postgres://u:p@[::1]:5432/x?sslmode=prefer",
        "postgres:///x?host=/var/run/postgresql&sslmode=prefer",
        "postgres://u:p@127.0.0.1/x?sslmode=prefer&hostaddr=::1",
        // A socket ignores `hostaddr`.
        "postgres:///x?host=/var/run/postgresql&hostaddr=203.0.113.9&sslmode=prefer",
    ] {
        assert_eq!(mode(local), name(PgSslMode::Prefer), "{local}");
    }
}

/// `PGHOSTADDR` counts like `hostaddr` in the URL, which overrides it.
#[tokio::test]
async fn pghostaddr_decides_whether_the_server_is_local() {
    if rerun_with(
        "pghostaddr_decides_whether_the_server_is_local",
        &[("PGHOSTADDR", Some("203.0.113.9"))],
    ) {
        return;
    }
    for (url, expected) in [
        ("postgres://u:p@127.0.0.1/x?sslmode=prefer", "Require"),
        (
            "postgres://u:p@127.0.0.1/x?sslmode=prefer&hostaddr=127.0.0.1",
            "Prefer",
        ),
    ] {
        let pool = postgres::connect(&settings(url), "test").unwrap();
        let mode = pool.connect_options().get_ssl_mode();
        assert_eq!(format!("{mode:?}"), expected, "{url}");
    }
}

/// Without a host, SQLx takes the directory of a socket it finds and then
/// ignores the address. The address names the database; the socket only happens
/// to be there.
#[cfg(unix)]
#[tokio::test]
async fn an_address_without_a_host_is_not_replaced_by_a_socket_sqlx_finds() {
    // No server uses this port while the listener holds it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let socket = format!("/tmp/.s.PGSQL.{port}");
    if std::env::var_os("PGPORT").is_none() || std::env::var_os("PGHOST").is_some() {
        std::fs::write(&socket, "").unwrap();
        let _removed = RemoveFile(socket);
        assert!(rerun_with(
            "an_address_without_a_host_is_not_replaced_by_a_socket_sqlx_finds",
            &[
                ("PGPORT", Some(&port)),
                ("PGHOST", None),
                ("PGHOSTADDR", None)
            ],
        ));
        return;
    }
    let host_and_mode = |url: &str| {
        let pool = postgres::connect(&settings(url), "test").unwrap();
        let options = pool.connect_options();
        (
            options.get_host().to_owned(),
            format!("{:?}", options.get_ssl_mode()),
        )
    };
    let (host, mode) = host_and_mode("postgres:///x?sslmode=prefer");
    assert!(host.starts_with('/'), "SQLx found no socket: {host}");
    assert_eq!(mode, "Prefer");
    for (address, mode) in [
        ("192.0.2.10", "Require"),
        ("2001:db8::9", "Require"),
        ("127.0.0.1", "Prefer"),
    ] {
        let url = format!("postgres:///x?sslmode=prefer&hostaddr={address}");
        assert_eq!(host_and_mode(&url), (address.to_owned(), mode.to_owned()));
    }
    // A socket the URL names still wins.
    let (_, mode) = host_and_mode("postgres:///x?host=/tmp&hostaddr=192.0.2.10&sslmode=prefer");
    assert_eq!(mode, "Prefer");
}

#[cfg(unix)]
struct RemoveFile(String);

#[cfg(unix)]
impl Drop for RemoveFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn connect_outside_a_runtime_is_an_error_not_a_panic() {
    let error = postgres::connect(
        &settings("postgres://alloy:alloy@127.0.0.1:1/alloy"),
        "test",
    )
    .unwrap_err();
    assert!(error.to_string().contains("Tokio runtime"));
}

#[tokio::test]
async fn an_unreachable_database_is_not_ready_within_the_acquire_timeout() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let pool = postgres::connect(
        &settings(&format!(
            "postgres://alloy:alloy@127.0.0.1:{}/alloy",
            closed.port()
        )),
        "test",
    )
    .unwrap();
    let started = Instant::now();
    let result = postgres::readiness(pool).check().await;
    assert!(result.is_err());
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "bounded by acquire_timeout_ms"
    );
}

#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL"]
async fn migrations_transactions_and_timeouts_behave() {
    let mut cfg = settings(&database_url());
    cfg.statement_timeout_ms = Some(200);
    let pool = postgres::connect(&cfg, "ferrum-alloy-test").unwrap();
    postgres::readiness(pool.clone()).check().await.unwrap();

    sqlx::query("DROP TABLE IF EXISTS alloy_test_items")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DROP TABLE IF EXISTS _sqlx_migrations")
        .execute(&pool)
        .await
        .unwrap();
    let migrator = sqlx::migrate::Migrator::new(std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/migrations"
    )))
    .await
    .unwrap();
    postgres::migrate(&pool, &migrator).await.unwrap();
    postgres::migrate(&pool, &migrator).await.unwrap(); // idempotent

    // Rolled-back transactions leave no rows.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO alloy_test_items (name) VALUES ($1)")
        .bind("rolled back")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM alloy_test_items")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);

    // Committed work through an instrumented, measured acquire.
    let mut connection = postgres::acquire(&pool).await.unwrap();
    let inserted: i64 = postgres::query("items.insert", "INSERT", "INSERT alloy_test_items")
        .run_result(
            sqlx::query_scalar("INSERT INTO alloy_test_items (name) VALUES ($1) RETURNING id")
                .bind("kept")
                .fetch_one(&mut *connection),
        )
        .await
        .unwrap();
    assert!(inserted > 0);

    // statement_timeout is enforced server-side.
    let slow = sqlx::query("SELECT pg_sleep(1)").execute(&pool).await;
    let message = slow.unwrap_err().to_string();
    assert!(message.contains("statement timeout"), "{message}");
}

/// Trace id stamped on every exported span (one request per capture).
const TRACE_ID: &str = "5f0e1d2c3b4a59687766554433221100";

/// A span as a test-local subscriber saw it.
#[derive(Debug, Clone)]
struct CapturedSpan {
    name: &'static str,
    parent: Option<usize>,
    fields: BTreeMap<&'static str, Value>,
    start: SystemTime,
    end: Option<SystemTime>,
}

impl CapturedSpan {
    fn str(&self, key: &str) -> Option<&str> {
        self.fields.get(key).and_then(Value::as_str)
    }

    fn f64(&self, key: &str) -> f64 {
        self.fields
            .get(key)
            .and_then(Value::as_f64)
            .unwrap_or_else(|| panic!("{key} not recorded on {self:?}"))
    }
}

#[derive(Default)]
struct CaptureState {
    spans: Vec<CapturedSpan>,
    // Tracing reuses ids after close, so live ids map to capture indices.
    open: HashMap<u64, usize>,
}

/// Records span fields and wall-clock start and end times. Installed with
/// `set_default` on a current-thread runtime, so it sees only this test.
#[derive(Clone, Default)]
struct Capture(Arc<Mutex<CaptureState>>);

struct Fields<'a>(&'a mut BTreeMap<&'static str, Value>);

impl Visit for Fields<'_> {
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name(), json!(value));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name(), json!(value));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name(), json!(value));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name(), json!(value));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name(), Value::from(value));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0
            .insert(field.name(), Value::from(format!("{value:?}")));
    }
}

impl<S> tracing_subscriber::Layer<S> for Capture
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let parent = ctx
            .span(id)
            .and_then(|span| span.parent())
            .map(|parent| parent.id().into_u64());
        let mut fields = BTreeMap::new();
        attrs.record(&mut Fields(&mut fields));
        let mut state = self.0.lock().unwrap();
        let parent = parent.and_then(|parent| state.open.get(&parent).copied());
        state.spans.push(CapturedSpan {
            name: attrs.metadata().name(),
            parent,
            fields,
            start: SystemTime::now(),
            end: None,
        });
        let index = state.spans.len() - 1;
        state.open.insert(id.into_u64(), index);
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, _ctx: Context<'_, S>) {
        let mut state = self.0.lock().unwrap();
        let Some(index) = state.open.get(&id.into_u64()).copied() else {
            return;
        };
        values.record(&mut Fields(&mut state.spans[index].fields));
    }

    fn on_close(&self, id: Id, _ctx: Context<'_, S>) {
        let mut state = self.0.lock().unwrap();
        if let Some(index) = state.open.remove(&id.into_u64()) {
            state.spans[index].end = Some(SystemTime::now());
        }
    }
}

impl Capture {
    fn install(&self) -> tracing::subscriber::DefaultGuard {
        tracing::subscriber::set_default(tracing_subscriber::registry().with(self.clone()))
    }

    fn spans(&self) -> Vec<CapturedSpan> {
        self.0.lock().unwrap().spans.clone()
    }

    fn operation(&self, name: &str) -> CapturedSpan {
        self.spans()
            .into_iter()
            .find(|s| s.name == "alloy.operation" && s.str("alloy.operation.name") == Some(name))
            .unwrap_or_else(|| panic!("no operation span named {name}"))
    }

    /// Waits for the request's server span to be finalized and closed.
    async fn closed_server_span(&self) -> CapturedSpan {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let closed = self
                .spans()
                .into_iter()
                .find(|s| s.name == "http.server.request" && s.end.is_some());
            if let Some(span) = closed {
                return span;
            }
            assert!(Instant::now() < deadline, "server span never closed");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The captured server and operation spans as one OTLP/JSON export,
    /// shaped like the OpenTelemetry bridge's output. Spans in between are
    /// skipped and children re-parented to the nearest exported ancestor.
    fn otlp_json(&self) -> String {
        let spans = self.spans();
        let exported =
            |span: &CapturedSpan| matches!(span.name, "http.server.request" | "alloy.operation");
        let items: Vec<Value> = spans
            .iter()
            .enumerate()
            .filter(|(_, span)| exported(span))
            .map(|(index, span)| {
                let mut parent = span.parent;
                while let Some(candidate) = parent {
                    if exported(&spans[candidate]) {
                        break;
                    }
                    parent = spans[candidate].parent;
                }
                let kind = match span.str("otel.kind") {
                    Some("server") => 2,
                    Some("client") => 3,
                    _ => 1,
                };
                let attributes: Vec<Value> = span
                    .fields
                    .iter()
                    .filter(|(key, _)| !key.starts_with("otel."))
                    .map(|(key, value)| json!({ "key": key, "value": otlp_value(value) }))
                    .collect();
                let end = span.end.unwrap_or_else(SystemTime::now);
                let mut item = json!({
                    "traceId": TRACE_ID,
                    "spanId": span_id(index),
                    "name": span.str("otel.name").unwrap_or(span.name),
                    "kind": kind,
                    "startTimeUnixNano": unix_nanos(span.start).to_string(),
                    "endTimeUnixNano": unix_nanos(end).to_string(),
                    "attributes": attributes,
                });
                if let Some(parent) = parent {
                    item["parentSpanId"] = Value::from(span_id(parent));
                }
                item
            })
            .collect();
        let resource = json!([
            { "key": "service.name", "value": { "stringValue": "fault-injection" } },
            { "key": "service.instance.id", "value": { "stringValue": "fault-injection-1" } },
        ]);
        json!({
            "resourceSpans": [{
                "resource": { "attributes": resource },
                "scopeSpans": [{ "scope": { "name": "ferrum-alloy-telemetry" }, "spans": items }],
            }]
        })
        .to_string()
    }
}

fn span_id(index: usize) -> String {
    format!("{:016x}", index + 1)
}

fn unix_nanos(time: SystemTime) -> u128 {
    time.duration_since(UNIX_EPOCH).unwrap().as_nanos()
}

fn otlp_value(value: &Value) -> Value {
    match value {
        Value::Bool(flag) => json!({ "boolValue": flag }),
        Value::Number(number) if number.is_f64() => json!({ "doubleValue": number }),
        Value::Number(number) => json!({ "intValue": number.to_string() }),
        Value::String(text) => json!({ "stringValue": text }),
        other => json!({ "stringValue": other.to_string() }),
    }
}

fn diagnose(capture: &Capture) -> DiagnosticReport {
    let collector = Producer::new(ProducerKind::Collector, "ferrum-alloy-test");
    import(
        &capture.otlp_json(),
        Some(TRACE_ID),
        collector,
        &ImportLimits::default(),
    )
    .unwrap()
}

#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL"]
async fn pool_wait_is_measured_separately_from_the_query() {
    let capture = Capture::default();
    let _guard = capture.install();
    let mut cfg = settings(&database_url());
    cfg.max_connections = 1;
    cfg.acquire_timeout_ms = 5_000;
    let pool = postgres::connect(&cfg, "ferrum-alloy-pool-wait").unwrap();
    let held = pool.acquire().await.unwrap();

    // The only connection is released after a known delay; the operation
    // waits for it inside its own span.
    let release = async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(held);
    };
    let wait_then_query = async {
        let mut connection = postgres::acquire(&pool).await?;
        sqlx::query("SELECT 1").execute(&mut *connection).await
    };
    let operation = postgres::query("pool.wait", "SELECT", "SELECT 1").run_result(wait_then_query);
    let ((), result) = tokio::join!(release, operation);
    result.unwrap();

    let span = capture.operation("pool.wait");
    let wait = span.f64("alloy.db.pool_wait_ms");
    let duration = span.f64("alloy.operation.duration_ms");
    assert!(
        (250.0..5_000.0).contains(&wait),
        "pool wait {wait} ms reflects the held connection"
    );
    assert!(
        duration >= wait,
        "the operation ({duration} ms) includes its pool wait ({wait} ms)"
    );
    assert_eq!(span.str("alloy.operation.outcome"), Some("completed"));
    assert_eq!(span.str("db.system.name"), Some("postgresql"));

    // The importer keeps the pool wait as its own measurement rather than
    // folding it into the operation duration.
    let report = diagnose(&capture);
    let named = |name: &str| {
        report
            .observations
            .iter()
            .find(|o| o.name == name)
            .unwrap_or_else(|| panic!("no {name} observation"))
    };
    let pool_wait = named("alloy.db.pool_wait");
    let operation = named("alloy.operation.duration");
    assert_ne!(pool_wait.id, operation.id);
    assert_eq!(pool_wait.duration_ms(), Some(wait));
    assert_eq!(operation.duration_ms(), Some(duration));
}

#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL"]
async fn an_exhausted_pool_fails_within_the_acquire_timeout() {
    let capture = Capture::default();
    let _guard = capture.install();
    let mut cfg = settings(&database_url());
    cfg.max_connections = 1;
    cfg.acquire_timeout_ms = 300;
    let pool = postgres::connect(&cfg, "ferrum-alloy-exhausted").unwrap();
    let held = pool.acquire().await.unwrap();

    let started = Instant::now();
    let result = postgres::query("pool.exhausted", "SELECT", "SELECT 1")
        .run_result(async { postgres::acquire(&pool).await.map(drop) })
        .await;
    let elapsed = started.elapsed();
    assert!(
        matches!(result, Err(sqlx::Error::PoolTimedOut)),
        "{result:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(250) && elapsed < Duration::from_secs(3),
        "bounded by acquire_timeout_ms: {elapsed:?}"
    );

    let span = capture.operation("pool.exhausted");
    let wait = span.f64("alloy.db.pool_wait_ms");
    assert!(
        (250.0..3_000.0).contains(&wait),
        "a failed acquire still records its wait: {wait} ms"
    );
    assert_eq!(span.str("alloy.operation.outcome"), Some("error"));
    assert_eq!(span.str("error.type"), Some("operation_error"));

    // The waiter gave up without taking a permit: once the holder releases
    // its connection the pool serves the next caller.
    drop(held);
    let mut connection = postgres::acquire(&pool).await.unwrap();
    sqlx::query("SELECT 1")
        .execute(&mut *connection)
        .await
        .unwrap();
    assert!(pool.size() <= 1);
}

async fn slow(State(pool): State<PgPool>) -> Result<&'static str, StatusCode> {
    postgres::query("orders.slow", "SELECT", "SELECT pg_sleep")
        .run_result(async {
            let mut connection = postgres::acquire(&pool).await?;
            sqlx::query("SELECT pg_sleep(0.3)")
                .execute(&mut *connection)
                .await
        })
        .await
        .map(|_| "slept")
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL"]
async fn a_slow_query_dominates_time_to_headers_without_claiming_server_time() {
    let capture = Capture::default();
    let _guard = capture.install();
    let cfg = settings(&database_url());
    let pool = postgres::connect(&cfg, "ferrum-alloy-slow").unwrap();
    // Connect before the measured request.
    postgres::readiness(pool.clone()).check().await.unwrap();

    let router = Router::new()
        .route("/slow", get(slow))
        .with_state(pool.clone());
    let server = support::start(
        AlloyApp::new("fault-injection").router(router),
        support::config(),
    )
    .await;
    let reply = support::fetch(&server.url("/slow")).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let server_span = capture.closed_server_span().await;
    server.shutdown().await.unwrap();

    // Telemetry: the application-observed call time reflects pg_sleep, and
    // the time to headers contains it.
    let operation = capture.operation("orders.slow");
    let op_ms = operation.f64("alloy.operation.duration_ms");
    let ttfb_ms = server_span.f64("alloy.server.time_to_headers_ms");
    assert!((250.0..10_000.0).contains(&op_ms), "operation {op_ms} ms");
    assert!(
        ttfb_ms >= op_ms,
        "time to headers {ttfb_ms} ms contains the operation {op_ms} ms"
    );
    assert!(
        operation.f64("alloy.db.pool_wait_ms") < op_ms,
        "pool wait is recorded separately"
    );
    assert_eq!(
        server_span.str("alloy.response.body.outcome"),
        Some("completed")
    );

    // Diagnosis: r002 places the operation inside the header phase.
    let report = diagnose(&capture);
    let findings = analyze(&report, &Thresholds::default());
    let codes: Vec<&str> = findings.iter().map(|f| f.code.as_str()).collect();
    assert!(
        !codes.contains(&"alloy.evidence.operation_exceeds_enclosing"),
        "{codes:?}"
    );
    let finding = findings
        .iter()
        .find(|f| f.code == "alloy.service.operation_dominates")
        .unwrap_or_else(|| panic!("no dominance finding: {codes:?}"));
    assert_eq!(
        finding.severity,
        Severity::Warning,
        "nested in the header phase"
    );
    assert_eq!(
        finding.confidence,
        Confidence::Likely,
        "offline input never yields confirmed"
    );
    assert!(finding.missing_evidence.is_empty(), "{finding:?}");
    assert!(
        finding
            .does_not_prove
            .iter()
            .any(|text| text.starts_with("database server execution time")),
        "{:?}",
        finding.does_not_prove
    );
}

fn is_connection_reset(error: &sqlx::Error) -> bool {
    match error {
        // 57P01: admin_shutdown, sent when a backend is terminated.
        sqlx::Error::Database(database) => database.code().as_deref() == Some("57P01"),
        sqlx::Error::Io(_) | sqlx::Error::Protocol(_) => true,
        _ => false,
    }
}

async fn backend_pid(connection: &mut sqlx::PgConnection) -> i32 {
    sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(connection)
        .await
        .unwrap()
}

/// Terminates a backend from a separate, unpooled connection and waits
/// until it is gone. The timeout argument needs PostgreSQL 14 or later.
async fn terminate_backend(admin: &mut sqlx::PgConnection, pid: i32) -> bool {
    sqlx::query_scalar("SELECT pg_terminate_backend($1, 5000)")
        .bind(pid)
        .fetch_one(admin)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL"]
async fn a_terminated_backend_fails_the_call_and_the_pool_recovers() {
    let capture = Capture::default();
    let _guard = capture.install();
    let mut cfg = settings(&database_url());
    cfg.max_connections = 1;
    cfg.acquire_timeout_ms = 2_000;
    let pool = postgres::connect(&cfg, "ferrum-alloy-reset").unwrap();
    let mut admin = sqlx::PgConnection::connect(&database_url()).await.unwrap();

    let mut connection = postgres::acquire(&pool).await.unwrap();
    let victim = backend_pid(&mut connection).await;
    let started = Instant::now();
    let sleep = sqlx::query("SELECT pg_sleep(30)");
    let call = postgres::query("orders.reset", "SELECT", "SELECT pg_sleep")
        .run_result(sleep.execute(&mut *connection));
    let terminate = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        terminate_backend(&mut admin, victim).await
    };
    let (result, terminated) = tokio::join!(call, terminate);
    assert!(terminated, "the backend was terminated");
    let error = result.unwrap_err();
    assert!(is_connection_reset(&error), "{error:?}");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the call failed at the reset, not at the end of pg_sleep"
    );

    let span = capture.operation("orders.reset");
    assert_eq!(span.str("alloy.operation.outcome"), Some("error"));
    assert_eq!(span.str("error.type"), Some("operation_error"));
    let duration = span.f64("alloy.operation.duration_ms");
    assert!(
        (250.0..5_000.0).contains(&duration),
        "duration {duration} ms ends at the reset"
    );

    // Returning the broken connection must discard it and release its
    // permit. With max_connections = 1 a leaked permit makes every later
    // acquire time out.
    drop(connection);
    for _ in 0..3 {
        let mut connection = postgres::acquire(&pool).await.unwrap();
        assert_ne!(
            backend_pid(&mut connection).await,
            victim,
            "a fresh backend"
        );
    }
    postgres::readiness(pool.clone()).check().await.unwrap();
    assert!(pool.size() <= 1);
    admin.close().await.unwrap();
}

/// Relays connections to the test database and counts messages clients send.
/// Every `Sync` ends one round trip: SQLx sends one per ping and one per
/// execution of a prepared statement it has cached.
struct Relay {
    /// Through the relay.
    url: String,
    /// Straight to the server the relay forwards to.
    direct_url: String,
    counts: Arc<MessageCounts>,
}

#[derive(Default)]
struct MessageCounts {
    sync: AtomicU64,
    terminate: AtomicU64,
    /// Client connections read to their end.
    ended: AtomicU64,
    /// Ends a session at its first `Sync`, as a pooler without a server does.
    hang_up: AtomicBool,
    /// Ends the session that sends the `Sync` with this number, counted from 1.
    hang_up_on: AtomicU64,
}

/// The test database as a plaintext URL that names its endpoint once. The
/// relay needs plaintext, so the server must be on this host. SQLx lets the
/// query and `PG*` variables override the host and port; both are pinned, so
/// that a backend pid read through the relay is only ever terminated on the
/// server it came from.
fn loopback_database_url() -> url::Url {
    let mut url = url::Url::parse(&database_url()).unwrap();
    let host = url.host_str().unwrap_or_default().to_owned();
    let ip = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>();
    let Some(ip) = ip.ok().filter(std::net::IpAddr::is_loopback) else {
        panic!(
            "this test relays the PostgreSQL session in plaintext, so \
             FERRUM_ALLOY_TEST_DATABASE_URL must name a loopback address \
             such as 127.0.0.1, not {host:?}"
        );
    };
    for (key, _) in url.query_pairs() {
        assert_eq!(
            key, "sslmode",
            "this test connects to the host and port in \
             FERRUM_ALLOY_TEST_DATABASE_URL and takes no other parameter"
        );
    }
    url.set_port(Some(url.port().unwrap_or(5432))).unwrap();
    url.set_query(Some(&format!("sslmode=disable&hostaddr={ip}")));
    url
}

impl Relay {
    async fn start() -> Self {
        let mut url = loopback_database_url();
        let direct_url = url.to_string();
        let target = format!("{}:{}", url.host_str().unwrap(), url.port().unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        url.set_host(Some("127.0.0.1")).unwrap();
        url.set_port(Some(listener.local_addr().unwrap().port()))
            .unwrap();
        url.set_query(Some("sslmode=disable&hostaddr=127.0.0.1"));
        let counts = Arc::new(MessageCounts::default());
        let shared = Arc::clone(&counts);
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let server = TcpStream::connect(&target).await.unwrap();
                client.set_nodelay(true).unwrap();
                server.set_nodelay(true).unwrap();
                let (from_client, mut to_client) = client.into_split();
                let (mut from_server, to_server) = server.into_split();
                let counts = Arc::clone(&shared);
                tokio::spawn(async move {
                    let _ = relay_client_messages(from_client, to_server, &counts).await;
                    counts.ended.fetch_add(1, Ordering::SeqCst);
                });
                tokio::spawn(async move {
                    let _ = tokio::io::copy(&mut from_server, &mut to_client).await;
                });
            }
        });
        Self {
            url: url.to_string(),
            direct_url,
            counts,
        }
    }

    fn syncs(&self) -> u64 {
        self.counts.sync.load(Ordering::SeqCst)
    }

    /// `Terminate`s sent, once a client connection has been read to its end.
    async fn terminates_after_a_close(&self) -> u64 {
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.counts.ended.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "no client connection ended");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        self.counts.terminate.load(Ordering::SeqCst)
    }
}

/// Forwards client messages one at a time: the startup message is a length
/// and a payload, every later one has a type byte in front.
async fn relay_client_messages(
    mut client: tokio::net::tcp::OwnedReadHalf,
    mut server: tokio::net::tcp::OwnedWriteHalf,
    counts: &MessageCounts,
) -> std::io::Result<()> {
    let mut startup = true;
    loop {
        let mut message = Vec::new();
        if !startup {
            message.push(client.read_u8().await?);
        }
        let length = client.read_u32().await?;
        message.extend_from_slice(&length.to_be_bytes());
        let body = message.len();
        // The length counts itself.
        message.resize(body + length as usize - 4, 0);
        client.read_exact(&mut message[body..]).await?;
        match message[0] {
            _ if startup => {}
            b'S' => {
                let number = counts.sync.fetch_add(1, Ordering::SeqCst) + 1;
                if counts.hang_up.load(Ordering::SeqCst)
                    || counts.hang_up_on.load(Ordering::SeqCst) == number
                {
                    return Ok(());
                }
            }
            b'X' => _ = counts.terminate.fetch_add(1, Ordering::SeqCst),
            _ => {}
        }
        startup = false;
        // Keep counting after the server hung up.
        let _ = server.write_all(&message).await;
    }
}

/// `ping_after_idle_ms` values that make the outcome independent of how
/// fast the test runs: no idle time in a test reaches the first, and a short
/// sleep always passes the second.
const NEVER_PING: u64 = 3_600_000;
const PING_PAST_1_MS: u64 = 1;

async fn idle_past_1_ms() {
    tokio::time::sleep(Duration::from_millis(20)).await;
}

fn liveness_settings(url: &str, max_connections: u32, ping_after_idle_ms: u64) -> DatabaseSettings {
    let mut settings = settings(url);
    settings.max_connections = max_connections;
    settings.acquire_timeout_ms = 30_000;
    settings.ping_after_idle_ms = ping_after_idle_ms;
    settings
}

/// Waits until `connections` are idle. SQLx returns a connection from a
/// spawned task, after a ping of its own.
async fn idle(pool: &PgPool, connections: usize) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while pool.num_idle() < connections {
        assert!(Instant::now() < deadline, "a connection never came back");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// Fills the pool, returns every connection to it, and then terminates all
/// of their backends through a connection to `admin_url`, which must reach
/// the pool's server. Returns the backend pids.
async fn kill_idle_backends(pool: &PgPool, admin_url: &str) -> Vec<i32> {
    let mut admin = sqlx::PgConnection::connect(admin_url).await.unwrap();
    let mut held = Vec::new();
    let mut victims = Vec::new();
    for _ in 0..pool.options().get_max_connections() {
        let mut connection = pool.acquire().await.unwrap();
        victims.push(backend_pid(&mut connection).await);
        held.push(connection);
    }
    drop(held);
    idle(pool, victims.len()).await;
    for victim in &victims {
        assert!(terminate_backend(&mut admin, *victim).await);
    }
    admin.close().await.unwrap();
    victims
}

async fn pooled_backend_pid(pool: &PgPool) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(pool)
        .await
}

/// `Sync`s sent by one acquire of the pool's only, idle connection.
async fn acquire_syncs(relay: &Relay, pool: &PgPool) -> u64 {
    idle(pool, 1).await;
    let before = relay.syncs();
    let connection = postgres::acquire(pool).await.unwrap();
    let syncs = relay.syncs() - before;
    drop(connection);
    syncs
}

#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL with a literal loopback address"]
async fn a_recently_used_connection_is_acquired_without_a_round_trip() {
    let relay = Relay::start().await;
    let cfg = liveness_settings(&relay.url, 1, NEVER_PING);
    let pool = postgres::connect(&cfg, "ferrum-alloy-hot-acquire").unwrap();
    // Connect and cache the statement.
    sqlx::query("SELECT 1").execute(&pool).await.unwrap();

    for _ in 0..3 {
        idle(&pool, 1).await;
        let before = relay.syncs();
        let mut connection = postgres::acquire(&pool).await.unwrap();
        assert_eq!(relay.syncs() - before, 0, "no ping on a hot acquire");
        sqlx::query("SELECT 1")
            .execute(&mut *connection)
            .await
            .unwrap();
        assert_eq!(relay.syncs() - before, 1, "only the query");
        drop(connection);
        idle(&pool, 1).await;
        assert_eq!(
            relay.syncs() - before,
            2,
            "the ping on return, which vouches for the next hot acquire"
        );
    }
}

#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL with a literal loopback address"]
async fn an_acquire_past_the_idle_threshold_or_with_zero_pings_once() {
    let relay = Relay::start().await;
    let cfg = liveness_settings(&relay.url, 1, PING_PAST_1_MS);
    let pool = postgres::connect(&cfg, "ferrum-alloy-idle-acquire").unwrap();
    sqlx::query("SELECT 1").execute(&pool).await.unwrap();
    idle(&pool, 1).await;
    idle_past_1_ms().await;
    assert_eq!(acquire_syncs(&relay, &pool).await, 1);
    pool.close().await;

    let cfg = liveness_settings(&relay.url, 1, 0);
    let pool = postgres::connect(&cfg, "ferrum-alloy-always-ping").unwrap();
    assert!(pool.options().get_test_before_acquire(), "SQLx's own check");
    sqlx::query("SELECT 1").execute(&pool).await.unwrap();
    for _ in 0..3 {
        assert_eq!(acquire_syncs(&relay, &pool).await, 1);
    }
}

#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL with a literal loopback address"]
async fn a_backend_terminated_while_idle_is_replaced_without_an_error() {
    for ping_after_idle_ms in [PING_PAST_1_MS, 0] {
        let relay = Relay::start().await;
        let cfg = liveness_settings(&relay.url, 1, ping_after_idle_ms);
        let pool = postgres::connect(&cfg, "ferrum-alloy-idle-reset").unwrap();
        let victims = kill_idle_backends(&pool, &relay.direct_url).await;
        idle_past_1_ms().await;

        let replacement = pooled_backend_pid(&pool).await.unwrap();
        assert!(!victims.contains(&replacement), "a fresh backend");
        assert_eq!(pool.size(), 1);
        // A graceful close would write to the dead connection, which can
        // stall and use up the acquire timeout.
        assert_eq!(relay.terminates_after_a_close().await, 0);
    }
}

/// The documented price of skipping the ping: each dead connection fails the
/// one query that picks it up, and nothing after that.
#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL"]
async fn dead_connections_acquired_without_a_ping_fail_one_query_each() {
    for connections in [1, 4] {
        let cfg = liveness_settings(&database_url(), connections, NEVER_PING);
        let pool = postgres::connect(&cfg, "ferrum-alloy-hot-reset").unwrap();
        let victims = kill_idle_backends(&pool, &database_url()).await;

        for _ in 0..connections {
            let error = pooled_backend_pid(&pool).await.unwrap_err();
            assert!(is_connection_reset(&error), "{error:?}");
        }
        for _ in 0..2 * connections {
            let pid = pooled_backend_pid(&pool).await.unwrap();
            assert!(!victims.contains(&pid), "a dead connection was kept");
        }
        assert!(pool.size() <= connections);
    }
}

/// Every pooled connection is dead and none would be pinged, but the
/// database is reachable, so readiness must not fail (and be cached).
#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL"]
async fn dead_pooled_connections_do_not_make_a_reachable_database_not_ready() {
    let cfg = liveness_settings(&database_url(), 4, NEVER_PING);
    let pool = postgres::connect(&cfg, "ferrum-alloy-readiness-reset").unwrap();
    let mut config = support::config();
    config.health.check_timeout_ms = 30_000;
    let app = AlloyApp::new("fault-injection")
        .router(Router::new())
        .readiness_check("postgres", postgres::readiness(pool.clone()));
    let server = support::start(app, config).await;
    kill_idle_backends(&pool, &database_url()).await;

    let reply = support::fetch(&server.url("/readyz")).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    server.shutdown().await.unwrap();
}

/// Only a dead connection is retried: a `SELECT 1` the server refuses on a
/// working one fails the check.
#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL with a literal loopback address"]
async fn readiness_does_not_retry_an_error_on_a_working_connection() {
    let relay = Relay::start().await;
    let cfg = liveness_settings(&relay.url, 1, NEVER_PING);
    let pool = postgres::connect(&cfg, "ferrum-alloy-readiness-error").unwrap();
    // An aborted transaction refuses every statement (25P02).
    sqlx::raw_sql("BEGIN").execute(&pool).await.unwrap();
    assert!(sqlx::raw_sql("SELECT 1/0").execute(&pool).await.is_err());
    idle(&pool, 1).await;

    let before = relay.syncs();
    sqlx::query("SELECT 1").execute(&pool).await.unwrap_err();
    idle(&pool, 1).await;
    let one_attempt = relay.syncs() - before;

    let before = relay.syncs();
    let error = postgres::readiness(pool.clone()).check().await.unwrap_err();
    let message = error.message();
    assert!(message.contains("transaction is aborted"), "{message}");
    idle(&pool, 1).await;
    assert_eq!(relay.syncs() - before, one_attempt);
}

/// A connection the check opened itself was never idle, so its error says
/// something about the database. A connection in use does not change that.
#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL with a literal loopback address"]
async fn readiness_does_not_retry_an_error_on_a_connection_it_opened() {
    for in_use in [false, true] {
        let relay = Relay::start().await;
        let cfg = liveness_settings(&relay.url, 3, NEVER_PING);
        let pool = postgres::connect(&cfg, "ferrum-alloy-readiness-fresh").unwrap();
        let held = if in_use {
            Some(pool.acquire().await.unwrap())
        } else {
            None
        };
        assert_eq!((pool.size(), pool.num_idle()), (u32::from(in_use), 0));

        relay.counts.hang_up.store(true, Ordering::SeqCst);
        let before = relay.syncs();
        postgres::readiness(pool.clone()).check().await.unwrap_err();
        assert_eq!(relay.syncs() - before, 1, "in use: {in_use}");
        drop(held);
    }
}

/// The idle connection fails its ping inside the acquire, which then opens the
/// one the check uses. That one was never idle either.
#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL with a literal loopback address"]
async fn readiness_does_not_retry_an_error_on_the_replacement_of_a_dead_connection() {
    for ping_after_idle_ms in [0, PING_PAST_1_MS] {
        let relay = Relay::start().await;
        let cfg = liveness_settings(&relay.url, 1, ping_after_idle_ms);
        let pool = postgres::connect(&cfg, "ferrum-alloy-readiness-replaced").unwrap();
        sqlx::query("SELECT 1").execute(&pool).await.unwrap();
        idle(&pool, 1).await;
        idle_past_1_ms().await;

        relay.counts.hang_up.store(true, Ordering::SeqCst);
        let before = relay.syncs();
        postgres::readiness(pool.clone()).check().await.unwrap_err();
        assert_eq!(
            relay.syncs() - before,
            2,
            "the ping of the idle connection and one query, with {ping_after_idle_ms}"
        );
    }
}

/// SQLx's maintenance pass takes idle connections out of the count for a moment,
/// so a dead one can be handed out although the pool reported none idle. Here a
/// caller holds the connection until the check waits for it.
#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL with a literal loopback address"]
async fn readiness_retries_a_reused_connection_the_pool_did_not_count_as_idle() {
    let relay = Relay::start().await;
    let cfg = liveness_settings(&relay.url, 1, NEVER_PING);
    let pool = postgres::connect(&cfg, "ferrum-alloy-readiness-uncounted").unwrap();
    let held = pool.acquire().await.unwrap();
    assert_eq!((pool.size(), pool.num_idle()), (1, 0));
    let mut check = postgres::readiness(pool.clone()).check();
    // It counts the idle connections, then waits for the only one.
    let waits = tokio::time::timeout(Duration::from_millis(50), &mut check).await;
    assert!(waits.is_err());

    // The ping on return passes and the check's query does not.
    let before = relay.syncs();
    relay.counts.hang_up_on.store(before + 2, Ordering::SeqCst);
    drop(held);
    check.await.unwrap();
    // The ping, the query that failed and the one on a new connection, whose own
    // ping on return may have come too.
    assert!(relay.syncs() - before >= 3);
}

/// Without the ping, the next query on the connection reads a notification
/// that arrived while it was idle. It must not fail for that.
#[tokio::test]
#[ignore = "requires FERRUM_ALLOY_TEST_DATABASE_URL"]
async fn a_notification_on_an_idle_connection_does_not_fail_the_next_query() {
    let cfg = liveness_settings(&database_url(), 1, NEVER_PING);
    let pool = postgres::connect(&cfg, "ferrum-alloy-idle-notification").unwrap();
    let listening = {
        let mut connection = pool.acquire().await.unwrap();
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *connection)
            .await
            .unwrap();
        let listen = format!("LISTEN alloy_idle_{pid}");
        sqlx::raw_sql(sqlx::AssertSqlSafe(listen))
            .execute(&mut *connection)
            .await
            .unwrap();
        pid
    };
    idle(&pool, 1).await;

    let mut other = sqlx::PgConnection::connect(&database_url()).await.unwrap();
    let notify = format!("NOTIFY alloy_idle_{listening}");
    sqlx::raw_sql(sqlx::AssertSqlSafe(notify))
        .execute(&mut other)
        .await
        .unwrap();

    for _ in 0..3 {
        assert_eq!(pooled_backend_pid(&pool).await.unwrap(), listening);
    }
}
