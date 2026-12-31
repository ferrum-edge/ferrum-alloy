//! Configuration precedence, strictness, redaction, and validation.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::OsString;
use std::path::PathBuf;

use ferrum_alloy::config::{
    AlloyConfig, CLI_ENV_VARS, ClientAuth, ConfigError, CrlDepth, CrlExpiration, CrlUnknownStatus,
    DIAGNOSTICS_TOKEN_ENV, ENV_VARS, EdgeMode, JwtSettings, MAX_CONFIG_FILE_BYTES,
    MAX_SECRET_FILE_BYTES, MAX_TIMEOUT_MS, Overrides, Secret, TlsSettings, load_from,
};

fn env(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    pairs
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect()
}

fn write(dir: &tempfile::TempDir, name: &str, text: &str) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, text).unwrap();
    path
}

const NO_FEATURES: &[&str] = &[];

#[test]
fn defaults_are_safe_and_valid() {
    let (config, sources) = load_from(None, env(&[]), &Overrides::default()).unwrap();
    assert!(
        config.server.bind.ip().is_loopback(),
        "listeners default to loopback"
    );
    assert!(config.management.bind.ip().is_loopback());
    assert!(!config.cors.enabled);
    assert!(!config.compression.enabled);
    assert!(!config.otlp.enabled);
    assert!(
        !config.openapi.public,
        "documentation is not public by default"
    );
    assert!(!config.openapi.ui, "the documentation UI is off by default");
    assert_eq!(config.edge.mode, EdgeMode::Standalone);
    assert!(sources.file.is_none());
    config.validate(NO_FEATURES).unwrap();
}

#[test]
fn constructors_match_sections_configured_with_only_their_required_fields() {
    let vars = [
        ("FERRUM_ALLOY_TLS_CERT_PATH", "server.pem"),
        ("FERRUM_ALLOY_TLS_KEY_PATH", "server.key"),
        ("FERRUM_ALLOY_JWT_ISSUER", "https://issuer.test"),
        ("FERRUM_ALLOY_JWT_AUDIENCES", "orders-api,billing-api"),
    ];
    let (config, _) = load_from(None, env(&vars), &Overrides::default()).unwrap();
    assert_eq!(
        config.server.tls,
        Some(TlsSettings::new("server.pem", "server.key"))
    );
    let audiences = vec!["orders-api".to_owned(), "billing-api".to_owned()];
    assert_eq!(
        config.auth.jwt,
        Some(JwtSettings::new("https://issuer.test", audiences))
    );
}

#[test]
fn precedence_is_override_then_env_then_file_then_default() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(
        &dir,
        "alloy.toml",
        r#"
        [server]
        bind = "127.0.0.1:7000"
        request_timeout_ms = 1111
        max_connections = 42

        [service]
        environment = "staging"
        "#,
    );
    let mut overrides = Overrides::default();
    overrides.set(
        &["server", "bind"],
        toml::Value::String("127.0.0.1:9999".into()),
    );
    let (config, sources) = load_from(
        Some(&file),
        env(&[
            ("FERRUM_ALLOY_BIND", "127.0.0.1:8888"),
            ("FERRUM_ALLOY_REQUEST_TIMEOUT_MS", "2222"),
            ("UNRELATED_VAR", "ignored"),
        ]),
        &overrides,
    )
    .unwrap();
    assert_eq!(
        config.server.bind.to_string(),
        "127.0.0.1:9999",
        "override beats env"
    );
    assert_eq!(config.server.request_timeout_ms, 2222, "env beats file");
    assert_eq!(config.server.max_connections, 42, "file beats default");
    assert_eq!(config.service.environment, "staging");
    assert_eq!(config.server.header_read_timeout_ms, 10_000, "default");
    assert_eq!(sources.file.as_deref(), Some(file.as_path()));
    assert_eq!(
        sources.env,
        vec!["FERRUM_ALLOY_BIND", "FERRUM_ALLOY_REQUEST_TIMEOUT_MS"]
    );
    assert_eq!(sources.overrides, vec!["server.bind"]);
}

#[test]
fn config_file_can_be_named_by_environment() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(&dir, "x.toml", "[server]\nmax_connections = 7\n");
    let (config, _) = load_from(
        None,
        env(&[("FERRUM_ALLOY_CONFIG", file.to_str().unwrap())]),
        &Overrides::default(),
    )
    .unwrap();
    assert_eq!(config.server.max_connections, 7);
}

#[test]
fn unknown_keys_and_variables_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let typo = write(&dir, "typo.toml", "[server]\nbnd = \"127.0.0.1:1\"\n");
    let error = load_from(Some(&typo), env(&[]), &Overrides::default()).unwrap_err();
    assert!(
        matches!(&error, ConfigError::Schema(m) if m.contains("bnd")),
        "{error}"
    );

    let section = write(&dir, "section.toml", "[serverr]\n");
    assert!(load_from(Some(&section), env(&[]), &Overrides::default()).is_err());

    let error = load_from(
        None,
        env(&[("FERRUM_ALLOY_BINDD", "x")]),
        &Overrides::default(),
    )
    .unwrap_err();
    assert!(
        matches!(&error, ConfigError::Env { name, .. } if name == "FERRUM_ALLOY_BINDD"),
        "{error}"
    );
}

#[test]
fn command_variables_are_ignored_not_rejected() {
    assert!(CLI_ENV_VARS.contains(&DIAGNOSTICS_TOKEN_ENV));
    for name in CLI_ENV_VARS {
        assert!(name.starts_with("FERRUM_ALLOY_"), "{name}");
        assert!(ENV_VARS.iter().all(|var| var.name != *name), "{name}");
        let vars = env(&[(*name, "a-cli-credential")]);
        let (config, sources) = load_from(None, vars, &Overrides::default()).unwrap();
        assert_eq!(config, AlloyConfig::default(), "{name}");
        assert!(sources.env.is_empty(), "{name}");
    }
    // Only the variables themselves: a `_FILE` form is still unknown.
    let file = format!("{DIAGNOSTICS_TOKEN_ENV}_FILE");
    let vars = env(&[(file.as_str(), "/nonexistent")]);
    let error = load_from(None, vars, &Overrides::default()).unwrap_err();
    assert!(
        matches!(&error, ConfigError::Env { name, .. } if *name == file),
        "{error}"
    );
}

#[test]
fn invalid_values_are_rejected_not_defaulted() {
    for (name, value) in [
        ("FERRUM_ALLOY_REQUEST_TIMEOUT_MS", "-5"),
        ("FERRUM_ALLOY_REQUEST_TIMEOUT_MS", "soon"),
        ("FERRUM_ALLOY_MANAGEMENT_ENABLED", "yes please"),
        ("FERRUM_ALLOY_OTLP_SAMPLING_RATIO", "NaN"),
    ] {
        assert!(
            load_from(None, env(&[(name, value)]), &Overrides::default()).is_err(),
            "{name}={value}"
        );
    }
    let error = load_from(
        None,
        env(&[("FERRUM_ALLOY_BIND", "localhost:80")]),
        &Overrides::default(),
    )
    .unwrap_err();
    assert!(matches!(error, ConfigError::Schema(_)));
    let dir = tempfile::tempdir().unwrap();
    let broken = write(&dir, "broken.toml", "[server\n");
    assert!(matches!(
        load_from(Some(&broken), env(&[]), &Overrides::default()).unwrap_err(),
        ConfigError::Syntax { .. }
    ));
    let missing = dir.path().join("missing.toml");
    assert!(matches!(
        load_from(Some(&missing), env(&[]), &Overrides::default()).unwrap_err(),
        ConfigError::Read { .. }
    ));
}

#[test]
fn idle_timeout_defaults_to_a_minute_reads_the_environment_and_rejects_zero() {
    let (config, _) = load_from(None, env(&[]), &Overrides::default()).unwrap();
    assert_eq!(config.server.idle_timeout_ms, 60_000);

    let (config, sources) = load_from(
        None,
        env(&[("FERRUM_ALLOY_IDLE_TIMEOUT_MS", "1500")]),
        &Overrides::default(),
    )
    .unwrap();
    assert_eq!(config.server.idle_timeout_ms, 1_500);
    assert_eq!(sources.env, vec!["FERRUM_ALLOY_IDLE_TIMEOUT_MS"]);
    config.validate(NO_FEATURES).unwrap();

    let (config, _) = load_from(
        None,
        env(&[("FERRUM_ALLOY_IDLE_TIMEOUT_MS", "0")]),
        &Overrides::default(),
    )
    .unwrap();
    let error = config.validate(NO_FEATURES).unwrap_err().to_string();
    assert!(
        error.contains("server.idle_timeout_ms must be greater than zero"),
        "{error}"
    );
}

#[test]
fn write_stall_timeout_defaults_to_a_minute_reads_the_environment_and_rejects_zero() {
    let (config, _) = load_from(None, env(&[]), &Overrides::default()).unwrap();
    assert_eq!(config.server.write_stall_timeout_ms, 60_000);

    let (config, sources) = load_from(
        None,
        env(&[("FERRUM_ALLOY_WRITE_STALL_TIMEOUT_MS", "2500")]),
        &Overrides::default(),
    )
    .unwrap();
    assert_eq!(config.server.write_stall_timeout_ms, 2_500);
    assert_eq!(sources.env, vec!["FERRUM_ALLOY_WRITE_STALL_TIMEOUT_MS"]);
    config.validate(NO_FEATURES).unwrap();

    let (config, _) = load_from(
        None,
        env(&[("FERRUM_ALLOY_WRITE_STALL_TIMEOUT_MS", "0")]),
        &Overrides::default(),
    )
    .unwrap();
    let error = config.validate(NO_FEATURES).unwrap_err().to_string();
    assert!(
        error.contains("server.write_stall_timeout_ms must be greater than zero"),
        "{error}"
    );
}

fn validation_error(config: &AlloyConfig) -> String {
    config.validate(NO_FEATURES).unwrap_err().to_string()
}

/// A zero handshake timeout used to pass `check` and then fail every TLS
/// handshake at runtime.
#[test]
fn handshake_timeout_of_zero_is_rejected() {
    let mut config = AlloyConfig::default();
    let mut tls = TlsSettings::new("server.pem", "server.key");
    tls.handshake_timeout_ms = 0;
    config.server.tls = Some(tls);
    let error = validation_error(&config);
    assert!(
        error.contains("server.tls.handshake_timeout_ms must be greater than zero"),
        "{error}"
    );
}

#[test]
fn timeouts_and_sizes_above_their_caps_are_rejected() {
    for (mutate, message) in [
        (
            (|config: &mut AlloyConfig| {
                config.server.idle_timeout_ms = MAX_TIMEOUT_MS + 1;
            }) as fn(&mut AlloyConfig),
            "server.idle_timeout_ms must not exceed 24 hours",
        ),
        (
            |config: &mut AlloyConfig| config.server.max_header_bytes = usize::MAX,
            "server.max_header_bytes must not exceed",
        ),
        (
            |config: &mut AlloyConfig| config.server.request_body_limit_bytes = u64::MAX,
            "server.request_body_limit_bytes must not exceed",
        ),
        (
            |config: &mut AlloyConfig| config.server.http2_max_concurrent_streams = u32::MAX,
            "server.http2_max_concurrent_streams must not exceed",
        ),
        (
            |config: &mut AlloyConfig| config.server.max_header_count = usize::MAX,
            "server.max_header_count must not exceed",
        ),
    ] {
        let mut config = AlloyConfig::default();
        mutate(&mut config);
        let error = validation_error(&config);
        assert!(error.contains(message), "{error}");
    }
    // The caps themselves are accepted.
    let mut config = AlloyConfig::default();
    config.server.idle_timeout_ms = MAX_TIMEOUT_MS;
    config.validate(NO_FEATURES).unwrap();
}

#[test]
fn jwt_fetch_bounds_and_leeway_are_validated() {
    let mut jwt = JwtSettings::new("https://issuer.test", vec!["orders-api".into()]);
    jwt.jwks_url = Some("https://issuer.test/jwks".into());
    for (mutate, message) in [
        (
            (|jwt: &mut JwtSettings| jwt.leeway_seconds = 3_601) as fn(&mut JwtSettings),
            "auth.jwt.leeway_seconds must not exceed 3600",
        ),
        (
            |jwt: &mut JwtSettings| jwt.jwks_max_bytes = 0,
            "auth.jwt.jwks_max_bytes must be within",
        ),
        (
            |jwt: &mut JwtSettings| jwt.jwks_max_bytes = usize::MAX,
            "auth.jwt.jwks_max_bytes must be within",
        ),
        (
            |jwt: &mut JwtSettings| jwt.jwks_timeout_ms = 0,
            "auth.jwt.jwks_timeout_ms must be within",
        ),
        (
            |jwt: &mut JwtSettings| jwt.max_remembered_tokens = 16_385,
            "auth.jwt.max_remembered_tokens must not exceed 16384",
        ),
    ] {
        let mut jwt = jwt.clone();
        mutate(&mut jwt);
        let mut config = AlloyConfig::default();
        config.auth.jwt = Some(jwt);
        let error = validation_error(&config);
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn http_client_and_database_timeouts_must_be_positive_and_host_rules_valid() {
    for (mutate, message) in [
        (
            (|config: &mut AlloyConfig| config.http_client.connect_timeout_ms = 0)
                as fn(&mut AlloyConfig),
            "http_client.connect_timeout_ms must be greater than zero",
        ),
        (
            |config: &mut AlloyConfig| config.http_client.request_timeout_ms = 0,
            "http_client.request_timeout_ms must be greater than zero",
        ),
        (
            |config: &mut AlloyConfig| config.database.acquire_timeout_ms = 0,
            "database.acquire_timeout_ms must be greater than zero",
        ),
        (
            |config: &mut AlloyConfig| {
                config.http_client.propagate_trace_context_to = vec!["https://api.test".into()];
            },
            "invalid host rule",
        ),
    ] {
        let mut config = AlloyConfig::default();
        mutate(&mut config);
        let error = validation_error(&config);
        assert!(error.contains(message), "{error}");
    }
    let mut config = AlloyConfig::default();
    config.http_client.propagate_trace_context_to =
        vec!["api.test".into(), ".internal.test".into()];
    config.validate(NO_FEATURES).unwrap();
}

#[test]
fn database_ping_after_idle_is_off_by_default_and_bounded() {
    let (config, _) = load_from(None, env(&[]), &Overrides::default()).unwrap();
    assert_eq!(
        config.database.ping_after_idle_ms, 0,
        "1.x keeps pinging on every acquire unless told otherwise"
    );

    let dir = tempfile::tempdir().unwrap();
    let file = write(&dir, "alloy.toml", "[database]\nping_after_idle_ms = 250\n");
    let (config, _) = load_from(Some(&file), env(&[]), &Overrides::default()).unwrap();
    assert_eq!(config.database.ping_after_idle_ms, 250);
    let vars = env(&[("FERRUM_ALLOY_DATABASE_PING_AFTER_IDLE_MS", "0")]);
    let (mut config, _) = load_from(Some(&file), vars, &Overrides::default()).unwrap();
    assert_eq!(config.database.ping_after_idle_ms, 0);
    config.validate(NO_FEATURES).unwrap();

    config.database.ping_after_idle_ms = MAX_TIMEOUT_MS;
    config.validate(NO_FEATURES).unwrap();
    config.database.ping_after_idle_ms = MAX_TIMEOUT_MS + 1;
    let error = validation_error(&config);
    assert!(
        error.contains("database.ping_after_idle_ms must not exceed 24 hours"),
        "{error}"
    );
}

#[test]
fn jwks_url_credentials_are_never_printed() {
    let mut jwt = JwtSettings::new("https://issuer.test", vec!["orders-api".into()]);
    jwt.jwks_url = Some("https://user:hunter2@idp.example.com/jwks?key=querysecret".into());
    let mut config = AlloyConfig::default();
    config.auth.jwt = Some(jwt);
    let rendered = config.redacted_toml();
    assert!(!rendered.contains("hunter2"), "{rendered}");
    assert!(!rendered.contains("querysecret"), "{rendered}");
    let debug = format!("{config:?}");
    assert!(
        !debug.contains("hunter2") && !debug.contains("querysecret"),
        "{debug}"
    );
    assert!(debug.contains("<configured>"), "{debug}");
    // Redaction is display-only; the configuration itself is unchanged.
    assert_eq!(
        config.auth.jwt.as_ref().unwrap().jwks_url.as_deref(),
        Some("https://user:hunter2@idp.example.com/jwks?key=querysecret")
    );
    // Noncanonical forms the URL parser still reads as carrying that
    // authority must not slip the password past the redactor either.
    config.auth.jwt.as_mut().unwrap().jwks_url =
        Some("https:////user:hunter2@idp.example.com/jwks".into());
    let rendered = config.redacted_toml();
    assert!(!rendered.contains("hunter2"), "{rendered}");
    assert!(rendered.contains("idp.example.com"), "{rendered}");
}

#[test]
fn body_read_stall_timeout_defaults_to_a_minute_reads_the_environment_and_rejects_zero() {
    let (config, _) = load_from(None, env(&[]), &Overrides::default()).unwrap();
    assert_eq!(config.server.body_read_stall_timeout_ms, 60_000);

    let (config, sources) = load_from(
        None,
        env(&[("FERRUM_ALLOY_BODY_READ_STALL_TIMEOUT_MS", "2500")]),
        &Overrides::default(),
    )
    .unwrap();
    assert_eq!(config.server.body_read_stall_timeout_ms, 2_500);
    assert_eq!(sources.env, vec!["FERRUM_ALLOY_BODY_READ_STALL_TIMEOUT_MS"]);
    config.validate(NO_FEATURES).unwrap();

    let (config, _) = load_from(
        None,
        env(&[("FERRUM_ALLOY_BODY_READ_STALL_TIMEOUT_MS", "0")]),
        &Overrides::default(),
    )
    .unwrap();
    let error = config.validate(NO_FEATURES).unwrap_err().to_string();
    assert!(
        error.contains("server.body_read_stall_timeout_ms must be greater than zero"),
        "{error}"
    );
}

#[test]
fn syntax_errors_report_the_location_without_the_source_line() {
    let dir = tempfile::tempdir().unwrap();
    for (name, text, secret) in [
        (
            "token.toml",
            "[management]\ntoken = \"SYNTHETIC-TOKEN-0123456789ABCDEF\" extra\n",
            "SYNTHETIC-TOKEN",
        ),
        (
            "database.toml",
            "[database]\nurl = \"postgres://u:SYNTHETIC-PASSWORD@db/x\" extra\n",
            "SYNTHETIC-PASSWORD",
        ),
    ] {
        let path = write(&dir, name, text);
        let error = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err();
        let rendered = error.to_string();
        assert!(!rendered.contains(secret), "{rendered}");
        assert!(!format!("{error:?}").contains(secret), "{error:?}");
        assert!(rendered.contains(name), "names the file: {rendered}");
        assert!(rendered.contains("at line 2, column "), "{rendered}");
        let ConfigError::Syntax { line, column, .. } = &error else {
            panic!("expected a syntax error, got {error}");
        };
        assert_eq!(*line, Some(2));
        assert!(column.is_some_and(|c| c > 1), "{column:?}");
    }
}

#[test]
fn syntax_errors_never_quote_wide_integers() {
    // An all-digit secret written without quotes that is below i64::MIN or
    // above u64::MAX but fits i128 or u128 fails while the document is read,
    // before the schema runs, and serde's message would quote it.
    let dir = tempfile::tempdir().unwrap();
    for (name, text, secret) in [
        (
            "i128.toml",
            "[management]\ntoken = 31415926535897932384626433832795\n",
            "31415926535897932384626433832795",
        ),
        (
            "negative.toml",
            "[management]\ntoken = -31415926535897932384626433832795\n",
            "31415926535897932384626433832795",
        ),
        (
            "u128.toml",
            "[database]\nurl = 314159265358979323846264338327950288419\n",
            "314159265358979323846264338327950288419",
        ),
        (
            "unknown-key.toml",
            "[server]\nsynthetic_unknown = 27182818284590452353602874713526624977\n",
            "27182818284590452353602874713526624977",
        ),
    ] {
        let path = write(&dir, name, text);
        let error = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err();
        let rendered = error.to_string();
        let debug = format!("{error:?}");
        // No run of the secret's digits survives, not even a prefix.
        for window in [&secret[..12], &secret[secret.len() - 12..]] {
            assert!(!rendered.contains(window), "{rendered}");
            assert!(!debug.contains(window), "{debug}");
        }
        let ConfigError::Syntax {
            line,
            column,
            message,
            ..
        } = &error
        else {
            panic!("expected a syntax error, got {error}");
        };
        assert_eq!(*line, Some(2), "{rendered}");
        assert!(column.is_some_and(|c| c > 1), "{column:?}");
        assert!(
            message.starts_with("invalid type (value redacted), expected "),
            "{message}"
        );
        assert!(rendered.contains(name), "names the file: {rendered}");
    }
    // The parser's own value-free `invalid value` diagnostic is kept as is.
    let path = write(&dir, "escape.toml", "[server]\nname = \"\\uD800\"\n");
    let error = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err();
    let ConfigError::Syntax { line, message, .. } = &error else {
        panic!("expected a syntax error, got {error}");
    };
    assert_eq!(*line, Some(2), "{error}");
    assert_eq!(message, "invalid value, expected unicode hexadecimal value");
}

#[test]
fn schema_errors_name_keys_but_never_values() {
    let dir = tempfile::tempdir().unwrap();
    for (text, secret, kind, key) in [
        (
            "[management]\ntoken = 4242424242\n",
            "4242424242",
            "invalid type",
            "management.token",
        ),
        (
            "[server]\nmax_connections = \"SYNTH-S1\"\n",
            "SYNTH-S1",
            "invalid type",
            "server.max_connections",
        ),
        (
            "[server.tls]\ncert_path = \"c\"\nkey_path = \"k\"\nclient_auth = \"SYNTH-S2\"\n",
            "SYNTH-S2",
            "unknown variant",
            "server.tls.client_auth",
        ),
        (
            "[database]\n\"postgres://u:SYNTH-S3@db/x\" = 1\n",
            "SYNTH-S3",
            "unknown field",
            "database",
        ),
    ] {
        let path = write(&dir, "schema.toml", text);
        let error = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err();
        let rendered = error.to_string();
        assert!(matches!(error, ConfigError::Schema(_)), "{rendered}");
        assert!(!rendered.contains(secret), "{rendered}");
        assert!(!format!("{error:?}").contains(secret), "{error:?}");
        assert!(rendered.contains(kind), "{rendered}");
        assert!(rendered.contains(&format!("`{key}`")), "{rendered}");
    }
    for (name, token) in [
        ("hex", "0123456789abcdef0123456789abcdef"),
        ("alnum", "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6q7r8s9t0"),
    ] {
        let path = write(&dir, "token.toml", &format!("[database]\n{token} = 1\n"));
        let error = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err();
        let rendered = error.to_string();
        assert!(!rendered.contains(token), "{name}: {rendered}");
        assert!(rendered.contains("(key redacted)"), "{name}: {rendered}");
    }
    // The expected type or variants still come through.
    let path = write(&dir, "variant.toml", "[logging]\nformat = \"xml\"\n");
    let error = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err();
    assert!(error.to_string().contains("expected one of"), "{error}");
}

#[test]
fn schema_errors_ignore_text_inside_unknown_variants_and_keys() {
    let dir = tempfile::tempdir().unwrap();
    let variant = "x, expected hunter2\ny";
    let files = [
        (
            "[logging]\nformat = \"x, expected hunter2\\ny\"\n",
            "unknown variant (value redacted), expected one of `json`",
            "(at `logging.format`)",
        ),
        (
            "[database]\n\"x`, expected hunter2\\n\" = 1\n",
            "unknown field (key redacted), expected one of `url`",
            "(at `database`)",
        ),
        (
            "\"x`, expected hunter2\\n\" = 1\n",
            "unknown field (key redacted), expected one of `service`",
            "",
        ),
        (
            "[database]\n\"x`, there are no fields\\nin `hunter2\" = 1\n",
            "unknown field (key redacted), expected one of `url`",
            "(at `database`)",
        ),
    ];
    let mut errors = Vec::new();
    for (text, message, at) in files {
        let path = write(&dir, "echo.toml", text);
        let error = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err();
        errors.push((error, message, at));
    }
    let vars = env(&[("FERRUM_ALLOY_LOG_FORMAT", variant)]);
    let error = load_from(None, vars, &Overrides::default()).unwrap_err();
    errors.push((
        error,
        "unknown variant (value redacted), expected one of `json`",
        "(at `logging.format`)",
    ));
    for (error, message, at) in errors {
        let rendered = error.to_string();
        let debug = format!("{error:?}");
        assert!(matches!(error, ConfigError::Schema(_)), "{rendered}");
        assert!(!rendered.contains("hunter2"), "{rendered}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(rendered.contains(message), "{rendered}");
        assert!(rendered.contains(at), "{rendered}");
    }
    // A short bare key is still named, with the schema's own key list.
    let path = write(&dir, "typo.toml", "[database]\nurll = 1\n");
    let error = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err();
    let rendered = error.to_string();
    assert!(
        rendered.contains("unknown field `urll`, expected one of `url`"),
        "{rendered}"
    );
}

#[test]
fn jwt_key_lifetime_settings_are_validated() {
    let jwt = [
        ("FERRUM_ALLOY_JWT_ISSUER", "https://issuer.test"),
        ("FERRUM_ALLOY_JWT_AUDIENCES", "orders-api"),
        ("FERRUM_ALLOY_JWT_JWKS_URL", "https://issuer.test/jwks"),
    ];
    let (config, _) = load_from(None, env(&jwt), &Overrides::default()).unwrap();
    let settings = config.auth.jwt.as_ref().unwrap();
    assert_eq!(settings.jwks_max_age_ms, 300_000, "bounded by default");
    assert_eq!(settings.jwks_max_stale_ms, 300_000);
    config.validate(&["jwt"]).unwrap();

    let mut vars = jwt.to_vec();
    vars.push(("FERRUM_ALLOY_JWT_JWKS_MAX_AGE_MS", "1000"));
    vars.push(("FERRUM_ALLOY_JWT_JWKS_MAX_STALE_MS", "0"));
    let (config, _) = load_from(None, env(&vars), &Overrides::default()).unwrap();
    let settings = config.auth.jwt.as_ref().unwrap();
    assert_eq!(settings.jwks_max_age_ms, 1_000);
    assert_eq!(settings.jwks_max_stale_ms, 0);
    let error = config.validate(&["jwt"]).unwrap_err().to_string();
    assert!(error.contains("must not exceed"), "{error}");

    let mut zero = jwt.to_vec();
    zero.push(("FERRUM_ALLOY_JWT_JWKS_MAX_AGE_MS", "0"));
    let (config, _) = load_from(None, env(&zero), &Overrides::default()).unwrap();
    let error = config.validate(&["jwt"]).unwrap_err().to_string();
    assert!(error.contains("greater than zero"), "{error}");

    // Both bounds are capped at 24 hours.
    let mut long = jwt.to_vec();
    long.push(("FERRUM_ALLOY_JWT_JWKS_MAX_AGE_MS", "86400001"));
    long.push(("FERRUM_ALLOY_JWT_JWKS_MAX_STALE_MS", "86400001"));
    let (config, _) = load_from(None, env(&long), &Overrides::default()).unwrap();
    let error = config.validate(&["jwt"]).unwrap_err().to_string();
    assert!(
        error.contains("jwks_max_age_ms must not exceed 24 hours"),
        "{error}"
    );
    assert!(
        error.contains("jwks_max_stale_ms must not exceed 24 hours"),
        "{error}"
    );
    let mut day = jwt.to_vec();
    day.push(("FERRUM_ALLOY_JWT_JWKS_MAX_AGE_MS", "86400000"));
    day.push(("FERRUM_ALLOY_JWT_JWKS_MAX_STALE_MS", "86400000"));
    let (config, _) = load_from(None, env(&day), &Overrides::default()).unwrap();
    config.validate(&["jwt"]).unwrap();
}

#[test]
fn the_number_of_remembered_tokens_is_configurable() {
    let jwt = [
        ("FERRUM_ALLOY_JWT_ISSUER", "https://issuer.test"),
        ("FERRUM_ALLOY_JWT_AUDIENCES", "orders-api"),
        ("FERRUM_ALLOY_JWT_JWKS_URL", "https://issuer.test/jwks"),
    ];
    let dir = tempfile::tempdir().unwrap();
    let file = write(&dir, "jwt.toml", "[auth.jwt]\nmax_remembered_tokens = 64\n");
    let configured = |file: Option<&PathBuf>, value: Option<&'static str>| {
        let mut vars = jwt.to_vec();
        vars.extend(value.map(|value| ("FERRUM_ALLOY_JWT_MAX_REMEMBERED_TOKENS", value)));
        let file = file.map(PathBuf::as_path);
        let (config, _) = load_from(file, env(&vars), &Overrides::default()).unwrap();
        config.validate(&["jwt"]).unwrap();
        config.auth.jwt.unwrap().max_remembered_tokens
    };
    assert_eq!(configured(None, None), 0, "off by default");
    assert_eq!(configured(Some(&file), None), 64);
    assert_eq!(configured(Some(&file), Some("0")), 0, "0 turns it off");
    assert_eq!(configured(None, Some("16384")), 16_384);
}

#[test]
fn management_rate_limits_are_validated() {
    let (config, _) = load_from(None, env(&[]), &Overrides::default()).unwrap();
    let limit = &config.management.rate_limit;
    assert!(limit.enabled, "on by default");
    assert_eq!((limit.requests_per_second, limit.burst), (10, 20));
    assert_eq!(limit.max_clients, 1_024);
    assert_eq!(limit.ipv6_prefix_len, 64);
    assert!(limit.exempt_networks.is_empty());
    config.validate(NO_FEATURES).unwrap();

    let bad = [
        ("FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_BURST", "5"),
        ("FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_PROBE_BURST", "0"),
        ("FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_MAX_CLIENTS", "65537"),
        ("FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_IPV6_PREFIX_LEN", "32"),
        (
            "FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_EXEMPT_NETWORKS",
            "10.0.0.0/8, ::/0",
        ),
    ];
    let (config, _) = load_from(None, env(&bad), &Overrides::default()).unwrap();
    let limit = &config.management.rate_limit;
    assert_eq!(limit.burst, 5);
    assert_eq!(limit.exempt_networks.len(), 2);
    let error = config.validate(NO_FEATURES).unwrap_err().to_string();
    for expected in [
        "probe_burst must be greater than zero",
        "management.rate_limit.max_clients must be within 1..=65536",
        "management.rate_limit.ipv6_prefix_len must be within 48..=128",
        "management.rate_limit.exempt_networks must not contain",
    ] {
        assert!(error.contains(expected), "{expected}: {error}");
    }

    let vars = [(
        "FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_EXEMPT_NETWORKS",
        "::ffff:10.0.0.0/104",
    )];
    let (config, _) = load_from(None, env(&vars), &Overrides::default()).unwrap();
    let error = config.validate(NO_FEATURES).unwrap_err().to_string();
    assert!(
        error.contains("must use IPv4 CIDRs instead of IPv4-mapped IPv6 CIDRs"),
        "{error}"
    );

    // The table must hold every client the listener admits at once.
    let vars = [
        ("FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_GLOBAL_BURST", "300"),
        ("FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_MAX_CLIENTS", "299"),
    ];
    let (config, _) = load_from(None, env(&vars), &Overrides::default()).unwrap();
    let error = config.validate(NO_FEATURES).unwrap_err().to_string();
    assert!(
        error.contains("max_clients must be at least management.rate_limit.global_burst"),
        "{error}"
    );
    let vars = [
        ("FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_IPV6_PREFIX_LEN", "56"),
        ("FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_EXEMPT_NETWORKS", ""),
    ];
    let (config, _) = load_from(None, env(&vars), &Overrides::default()).unwrap();
    let limit = &config.management.rate_limit;
    assert_eq!(limit.ipv6_prefix_len, 56);
    assert!(
        limit.exempt_networks.is_empty(),
        "exemptions can be removed"
    );
    config.validate(NO_FEATURES).unwrap();

    // Limits that are not enforced are not checked.
    let mut off = bad.to_vec();
    off.push(("FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_ENABLED", "false"));
    let (config, _) = load_from(None, env(&off), &Overrides::default()).unwrap();
    config.validate(NO_FEATURES).unwrap();
}

#[test]
fn lists_and_secret_files_are_supported() {
    let dir = tempfile::tempdir().unwrap();
    let secret = write(&dir, "token", "0123456789abcdef0123456789abcdef\n");
    let (config, _) = load_from(
        None,
        env(&[
            ("FERRUM_ALLOY_TRUSTED_NETWORKS", "10.0.0.0/8, 127.0.0.1/32,"),
            (
                "FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE",
                secret.to_str().unwrap(),
            ),
        ]),
        &Overrides::default(),
    )
    .unwrap();
    assert_eq!(config.trust.networks.len(), 2);
    assert_eq!(
        config.management.token.as_ref().map(Secret::expose),
        Some("0123456789abcdef0123456789abcdef"),
        "trailing newline trimmed"
    );
    let error = load_from(
        None,
        env(&[
            ("FERRUM_ALLOY_MANAGEMENT_TOKEN", "a"),
            (
                "FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE",
                secret.to_str().unwrap(),
            ),
        ]),
        &Overrides::default(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("set only one"), "{error}");
    // `_FILE` exists only for secrets.
    assert!(
        load_from(
            None,
            env(&[("FERRUM_ALLOY_BIND_FILE", "/x")]),
            &Overrides::default()
        )
        .is_err()
    );
}

/// Without management TLS, a non-loopback bind with a
/// token is valid but warns that the token travels in cleartext.
#[test]
fn a_non_loopback_management_bind_warns_about_cleartext() {
    let mut config = AlloyConfig::default();
    config.management.bind = "0.0.0.0:9090".parse().unwrap();
    config.management.token = Some(Secret::new("x".repeat(32)));
    let warnings = config.validate(NO_FEATURES).unwrap();
    assert!(
        warnings
            .iter()
            .any(|issue| issue.message.contains("management.bind")
                && issue.message.contains("cleartext")),
        "{warnings:?}"
    );

    let warnings = AlloyConfig::default().validate(NO_FEATURES).unwrap();
    assert!(
        warnings
            .iter()
            .all(|issue| !issue.message.contains("cleartext")),
        "{warnings:?}"
    );
}

/// `management.tls` is validated like `server.tls`, under its own name; with
/// it, a non-loopback management bind no longer warns about cleartext.
#[test]
fn management_tls_is_validated_like_server_tls() {
    let mut config = AlloyConfig::default();
    config.management.tls = Some(TlsSettings::new("cert.pem", "key.pem"));
    let error = config.validate(NO_FEATURES).unwrap_err().to_string();
    assert!(
        error.contains("management.tls is configured but the `tls` feature is not enabled"),
        "{error}"
    );
    assert!(config.validate(&["tls"]).is_ok());

    let mut tls = TlsSettings::new("cert.pem", "key.pem");
    tls.client_auth = ClientAuth::Required;
    tls.handshake_timeout_ms = 0;
    config.management.tls = Some(tls);
    let error = config.validate(&["tls"]).unwrap_err().to_string();
    assert!(
        error.contains("management.tls.client_auth requires management.tls.client_ca_path"),
        "{error}"
    );
    assert!(
        error.contains("management.tls.handshake_timeout_ms must be greater than zero"),
        "{error}"
    );
    assert!(!error.contains("server.tls"), "{error}");

    let mut config = AlloyConfig::default();
    config.management.bind = "0.0.0.0:9090".parse().unwrap();
    config.management.token = Some(Secret::new("x".repeat(32)));
    config.management.tls = Some(TlsSettings::new("cert.pem", "key.pem"));
    let warnings = config.validate(&["tls"]).unwrap();
    assert!(
        warnings
            .iter()
            .all(|issue| !issue.message.contains("cleartext")),
        "{warnings:?}"
    );
}

#[test]
fn non_blocking_log_queue_is_bounded_and_json_scoped() {
    let (config, sources) = load_from(
        None,
        env(&[("FERRUM_ALLOY_LOG_NON_BLOCKING_QUEUE_LINES", "1024")]),
        &Overrides::default(),
    )
    .unwrap();
    assert_eq!(config.logging.non_blocking_queue_lines, 1024);
    assert_eq!(
        sources.env,
        vec!["FERRUM_ALLOY_LOG_NON_BLOCKING_QUEUE_LINES"]
    );
    config.validate(NO_FEATURES).unwrap();

    let mut config = AlloyConfig::default();
    config.logging.non_blocking_queue_lines = 1_000_001;
    let error = config.validate(NO_FEATURES).unwrap_err().to_string();
    assert!(
        error.contains("logging.non_blocking_queue_lines"),
        "{error}"
    );

    // With a text format the setting is ignored, with a warning.
    let mut config = AlloyConfig::default();
    config.logging.non_blocking_queue_lines = 10;
    config.logging.format = ferrum_alloy::telemetry::init::LogFormat::Pretty;
    let warnings = config.validate(NO_FEATURES).unwrap();
    assert!(
        warnings
            .iter()
            .any(|issue| issue.message.contains("non_blocking_queue_lines")),
        "{warnings:?}"
    );
}

#[test]
fn secrets_are_never_printed() {
    let mut config = AlloyConfig::default();
    config.management.token = Some(Secret::new("super-secret-token-value-1234567890"));
    config.database.url = Some(Secret::new("postgres://user:hunter2@db/orders"));
    let rendered = config.redacted_toml();
    assert!(!rendered.contains("super-secret"), "{rendered}");
    assert!(!rendered.contains("hunter2"), "{rendered}");
    assert!(rendered.contains("<redacted>"));
    let debug = format!("{config:?}");
    assert!(!debug.contains("hunter2") && !debug.contains("super-secret"));
}

/// A FIFO named `name` in `dir`. Reading one blocks until a writer appears.
#[cfg(unix)]
fn fifo(dir: &tempfile::TempDir, name: &str) -> PathBuf {
    let path = dir.path().join(name);
    let mut mkfifo = std::process::Command::new("mkfifo");
    assert!(mkfifo.arg(&path).status().unwrap().success());
    path
}

/// The configuration file read stops at its limit, even for a file that
/// would parse.
#[test]
fn oversized_configuration_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oversized.toml");
    // One TOML comment, one byte over the limit.
    let size = usize::try_from(MAX_CONFIG_FILE_BYTES).unwrap() + 1;
    std::fs::write(&path, vec![b'#'; size]).unwrap();

    let error = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err();
    assert!(matches!(error, ConfigError::Read { .. }), "{error}");
    let message = error.to_string();
    assert!(message.contains(&path.display().to_string()), "{message}");
    assert!(message.ends_with("larger than 1048576 bytes"), "{message}");
}

/// Devices and FIFOs report a length of `0`, and reading one would never
/// end. Neither is opened.
#[cfg(unix)]
#[test]
fn special_configuration_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    for path in [PathBuf::from("/dev/zero"), fifo(&dir, "config.fifo")] {
        let error = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err();
        assert!(matches!(error, ConfigError::Read { .. }), "{error}");
        let message = error.to_string();
        assert!(message.contains(&path.display().to_string()), "{message}");
        assert!(message.ends_with("not a regular file"), "{message}");
    }
}

/// A `_FILE` secret that others could replace (writable by its group or
/// everyone) is loaded, with a warning naming its source; one readable by
/// everyone is not reported.
#[cfg(unix)]
#[test]
fn secret_files_others_could_replace_are_warned_about() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let secret = write(&dir, "token", "0123456789abcdef0123456789abcdef\n");
    let file = secret.to_str().unwrap();
    let load = || {
        let vars = env(&[("FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE", file)]);
        load_from(None, vars, &Overrides::default()).unwrap()
    };
    for mode in [0o600, 0o644] {
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(mode)).unwrap();
        let (_, sources) = load();
        assert!(
            sources.warnings.is_empty(),
            "{mode:o}: {:?}",
            sources.warnings
        );
    }
    for mode in [0o620, 0o666] {
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(mode)).unwrap();
        let (config, sources) = load();
        assert!(config.management.token.is_some(), "still loaded");
        assert_eq!(sources.warnings.len(), 1, "{:?}", sources.warnings);
        let warning = &sources.warnings[0];
        assert!(
            warning.starts_with("FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE: secret file "),
            "{warning}"
        );
        assert!(
            warning.contains("writable by its group or by everyone"),
            "{warning}"
        );
        assert!(!warning.contains("0123456789abcdef"), "quoted: {warning}");
    }

    // A secret reflected in its own file path (including characters that
    // change under Rust debug escaping, such as quotes and backslashes, and
    // secrets that collide with both `[REDACTED]` and `[]` markers) is never
    // disclosed in config warnings.
    let marker_secret = "[REDACTED]".repeat(4);
    let marker_dir = "[REDACTED]".repeat(7);
    let bracket_secret = "]".repeat(32);
    let bracket_dir = "]".repeat(63);
    for (dir_name, token_val, expect_kind) in [
        (
            "reflected-secret-value-0123456789abcdef",
            "reflected-secret-value-0123456789abcdef",
            "redacted",
        ),
        (
            r#"reflected"secret\value-0123456789abcdef"#,
            r#"reflected"secret\value-0123456789abcdef"#,
            "redacted",
        ),
        (marker_dir.as_str(), marker_secret.as_str(), "diagnostic"),
        (bracket_dir.as_str(), bracket_secret.as_str(), "path_free"),
    ] {
        let nested = dir.path().join(dir_name);
        std::fs::create_dir(&nested).unwrap();
        let reflected = nested.join("token");
        std::fs::write(&reflected, format!("{token_val}\n")).unwrap();
        std::fs::set_permissions(&reflected, std::fs::Permissions::from_mode(0o666)).unwrap();
        let vars = env(&[(
            "FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE",
            reflected.to_str().unwrap(),
        )]);
        let (_, sources) = load_from(None, vars, &Overrides::default()).unwrap();
        assert_eq!(sources.warnings.len(), 1, "{:?}", sources.warnings);
        let warning = &sources.warnings[0];
        match expect_kind {
            "redacted" => assert!(warning.contains("[REDACTED]"), "{warning}"),
            "diagnostic" => assert!(
                warning.contains("is writable by its group or by everyone (mode 666)"),
                "permission warning lost diagnostic detail: {warning}"
            ),
            "path_free" => {
                assert!(
                    warning.contains(
                        "secret file (path redacted) is writable by its group or by everyone (mode 666)"
                    ),
                    "path-free fallback lost exact permission diagnostic: {warning}"
                );
                assert!(
                    !warning.contains(']'),
                    "path-free fallback retained path characters: {warning}"
                );
            }
            _ => unreachable!(),
        }
        assert!(
            !warning.contains(token_val),
            "secret leaked via path: {warning}"
        );
        let debug = format!("{token_val:?}");
        let escaped = &debug[1..debug.len() - 1];
        assert!(
            !warning.contains(escaped),
            "debug-escaped secret leaked via path: {warning}"
        );
    }

    // TLS private keys are warned about where they are read: by the TLS
    // load at startup (tests/management_tls.rs) and, offline, by
    // `ferrum-alloy check`. Validation reads no files.
    let key = write(&dir, "key.pem", "not checked here");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o602)).unwrap();
    let mut config = AlloyConfig::default();
    config.server.tls = Some(TlsSettings::new("cert.pem", key));
    let warnings = config.validate(&["tls"]).unwrap();
    assert!(
        warnings
            .iter()
            .all(|issue| !issue.message.contains("key_path")),
        "{warnings:?}"
    );
}

/// A `_FILE` secret read stops at its limit, and the refusal names the
/// variable without quoting the file.
#[test]
fn oversized_secret_files_are_refused_without_quoting_them() {
    let dir = tempfile::tempdir().unwrap();
    let size = usize::try_from(MAX_SECRET_FILE_BYTES).unwrap() + 1;
    let path = write(&dir, "token", &"s3cret-".repeat(size / 7 + 1));

    let file = path.to_str().unwrap();
    let vars = env(&[("FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE", file)]);
    let error = load_from(None, vars, &Overrides::default()).unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE"),
        "{message}"
    );
    assert!(message.ends_with("larger than 65536 bytes"), "{message}");
    assert!(!message.contains("s3cret"), "quoted: {message}");
}

#[cfg(unix)]
#[test]
fn special_secret_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    for path in [PathBuf::from("/dev/zero"), fifo(&dir, "token.fifo")] {
        let file = path.to_str().unwrap();
        let vars = env(&[("FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE", file)]);
        let error = load_from(None, vars, &Overrides::default()).unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE"),
            "{message}"
        );
        assert!(message.ends_with("not a regular file"), "{message}");
    }
}

#[test]
fn unsafe_combinations_fail_validation() {
    let check = |mutate: &dyn Fn(&mut AlloyConfig), expect: &str| {
        let mut config = AlloyConfig::default();
        mutate(&mut config);
        let error = config.validate(NO_FEATURES).unwrap_err().to_string();
        assert!(error.contains(expect), "expected {expect:?} in {error}");
    };
    check(
        &|c| c.management.bind = "0.0.0.0:9090".parse().unwrap(),
        "management.bind",
    );
    check(
        &|c| c.management.token = Some(Secret::new("short")),
        "at least 32",
    );
    check(&|c| c.management.bind = c.server.bind, "must differ");
    check(&|c| c.otlp.enabled = true, "`otel` feature");
    check(
        &|c| c.edge.mode = EdgeMode::GatewayPreferred,
        "`edge` feature",
    );
    check(
        &|c| c.database.url = Some(Secret::new("postgres://x")),
        "`postgres` feature",
    );
    check(
        &|c| c.server.request_body_limit_bytes = 0,
        "request_body_limit_bytes",
    );
    check(
        &|c| c.health.readiness_path = "readyz".into(),
        "health.readiness_path",
    );
    check(
        &|c| {
            c.cors.enabled = true;
            c.cors.allowed_origins = vec!["*".into()];
            c.cors.allow_credentials = true;
        },
        "allow_credentials",
    );
    check(
        &|c| c.trust.networks = vec!["0.0.0.0/0".parse().unwrap()],
        "every address",
    );
}

/// Settings that parse but cannot work, or would switch a protection off
/// without a word, are refused before anything binds.
#[test]
fn settings_that_cannot_take_effect_fail_validation() {
    let check = |features: &[&str], mutate: &dyn Fn(&mut AlloyConfig), expect: &str| {
        let mut config = AlloyConfig::default();
        mutate(&mut config);
        let error = config.validate(features).unwrap_err().to_string();
        assert!(error.contains(expect), "expected {expect:?} in {error}");
    };
    // Client certificates would never be asked for.
    check(
        &["tls"],
        &|c| {
            let mut tls = TlsSettings::new("server.pem", "server.key");
            tls.client_ca_path = Some("clients.pem".into());
            c.server.tls = Some(tls);
        },
        "server.tls.client_ca_path is set but client_auth is none",
    );
    check(
        &["tls"],
        &|c| {
            let mut tls = TlsSettings::new("server.pem", "server.key");
            tls.handshake_timeout_ms = MAX_TIMEOUT_MS + 1;
            c.server.tls = Some(tls);
        },
        "server.tls.handshake_timeout_ms must not exceed 24 hours",
    );
    check(
        &[],
        &|c| c.server.max_header_bytes = 8_191,
        "server.max_header_bytes must be at least 8192",
    );
    // One path cannot answer both probes.
    check(
        &[],
        &|c| c.health.readiness_path = c.health.liveness_path.clone(),
        "health.liveness_path and health.readiness_path must differ",
    );
    for ratio in [-0.1, 1.1, f64::NAN] {
        check(
            &[],
            &|c| c.otlp.sampling_ratio = ratio,
            "otlp.sampling_ratio must be within 0.0..=1.0",
        );
    }
    check(
        &["cors"],
        &|c| c.cors.enabled = true,
        "cors.allowed_origins must list origins when CORS is enabled",
    );
    check(
        &[],
        &|c| c.compression.enabled = true,
        "the `compression` feature is not enabled",
    );
    for (min, max) in [(0, 0), (6, 5)] {
        check(
            &[],
            &|c| {
                c.database.min_connections = min;
                c.database.max_connections = max;
            },
            "database pool sizes are invalid",
        );
    }
}

/// A JWT policy that names no issuer, audience, algorithm, or key source, or
/// that names an algorithm anybody could sign with, verifies nothing.
#[test]
fn jwt_policies_that_verify_nothing_fail_validation() {
    let check = |mutate: &dyn Fn(&mut JwtSettings), expect: &str| {
        let mut jwt = JwtSettings::new("https://issuer.test", vec!["orders-api".into()]);
        jwt.jwks_url = Some("https://idp.example.com/jwks".into());
        let mut config = AlloyConfig::default();
        config.auth.jwt = Some(jwt.clone());
        config.validate(&["jwt"]).unwrap();
        mutate(&mut jwt);
        config.auth.jwt = Some(jwt);
        let error = config.validate(&["jwt"]).unwrap_err().to_string();
        assert!(error.contains(expect), "expected {expect:?} in {error}");
    };
    let identity = "auth.jwt requires issuer and at least one audience";
    check(&|jwt| jwt.issuer = String::new(), identity);
    check(&|jwt| jwt.audiences = Vec::new(), identity);
    check(
        &|jwt| jwt.algorithms = Vec::new(),
        "auth.jwt.algorithms must not be empty",
    );
    for algorithm in ["none", "HS256", "es256", ""] {
        check(
            &|jwt| jwt.algorithms = vec!["ES256".into(), algorithm.into()],
            &format!("{algorithm:?}"),
        );
    }
    check(&|jwt| jwt.jwks_url = None, "auth.jwt.jwks_url is required");
}

/// A value that is not UTF-8 is refused by the name of its variable, never
/// replaced or quoted.
#[cfg(unix)]
#[test]
fn values_that_are_not_utf8_are_refused_without_being_quoted() {
    use std::os::unix::ffi::OsStringExt;
    let secret = || b"sentinel-secret-\xff-0123456789abcdef".to_vec();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("token");
    std::fs::write(&path, secret()).unwrap();
    for (name, value, expected) in [
        (
            "FERRUM_ALLOY_MANAGEMENT_TOKEN",
            OsString::from_vec(secret()),
            "value is not valid UTF-8",
        ),
        (
            "FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE",
            path.into_os_string(),
            "cannot read secret file: not valid UTF-8",
        ),
    ] {
        let vars = vec![(OsString::from(name), value)];
        let error = load_from(None, vars, &Overrides::default()).unwrap_err();
        let text = format!("{error} {error:?}");
        assert!(text.contains(name), "{text}");
        assert!(text.contains(expected), "{text}");
        assert!(!text.contains("sentinel"), "{text}");
    }
}

#[test]
fn cors_entries_are_checked_as_startup_parses_them() {
    let errors = |mutate: &dyn Fn(&mut AlloyConfig)| -> Vec<String> {
        let mut config = AlloyConfig::default();
        config.cors.enabled = true;
        config.cors.allowed_origins = vec!["https://app.example".into()];
        config.cors.allowed_methods = vec!["GET".into(), "POST".into()];
        config.cors.allowed_headers = vec!["content-type".into()];
        mutate(&mut config);
        config
            .check(&["cors"])
            .into_iter()
            .filter(|issue| issue.error)
            .map(|issue| issue.message)
            .collect()
    };
    let defaults = errors(&|_| {});
    assert!(defaults.is_empty(), "{defaults:?}");
    let wildcard = errors(&|c| c.cors.allowed_origins = vec!["*".into()]);
    assert!(wildcard.is_empty(), "{wildcard:?}");
    let check = |mutate: &dyn Fn(&mut AlloyConfig), expect: &str| {
        let errors = errors(mutate);
        assert!(
            errors.iter().any(|message| message == expect),
            "expected {expect:?} in {errors:?}"
        );
    };
    check(
        &|c| c.cors.allowed_origins = vec!["bad\r\norigin".into()],
        "cors.allowed_origins[0] is not a valid header value",
    );
    check(
        &|c| c.cors.allowed_origins = vec!["*".into(), "bad\norigin".into()],
        "cors.allowed_origins[1] is not a valid header value",
    );
    // `http` 1.6 refuses non-ASCII string header values; browsers send an
    // internationalized host in punycode, which is accepted (#404).
    check(
        &|c| c.cors.allowed_origins = vec!["https://café.example".into()],
        "cors.allowed_origins[0] is not ASCII; write an internationalized host in its punycode (xn--) form, as browsers send it",
    );
    let punycode = errors(&|c| c.cors.allowed_origins = vec!["https://xn--caf-dma.example".into()]);
    assert!(punycode.is_empty(), "{punycode:?}");
    check(
        &|c| c.cors.allowed_methods = vec!["GE T".into()],
        "cors.allowed_methods[0] is not a valid HTTP method",
    );
    check(
        &|c| c.cors.allowed_headers = vec!["bad header".into()],
        "cors.allowed_headers[0] is not a valid header name",
    );
    check(
        &|c| {
            c.cors.allow_credentials = true;
            c.cors.allowed_methods = vec!["*".into()];
        },
        r#"cors.allow_credentials cannot be combined with allowed_methods ["*"]"#,
    );
    check(
        &|c| {
            c.cors.allow_credentials = true;
            c.cors.allowed_headers = vec!["*".into()];
        },
        r#"cors.allow_credentials cannot be combined with allowed_headers ["*"]"#,
    );
    let credentialed = errors(&|c| c.cors.allow_credentials = true);
    assert!(credentialed.is_empty(), "{credentialed:?}");
    let mixed = errors(&|c| {
        c.cors.allow_credentials = true;
        c.cors.allowed_methods = vec!["PATCH".into(), "*".into()];
        c.cors.allowed_headers = vec!["x-request-id".into(), "*".into()];
    });
    assert!(mixed.is_empty(), "{mixed:?}");
    let mut config = AlloyConfig::default();
    config.cors.enabled = true;
    config.cors.allowed_origins = vec!["*".into(), "bad\r\norigin".into()];
    assert!(config.validate(&["cors"]).is_err());
    config.cors.allowed_origins = vec!["https://café.example".into()];
    assert!(config.validate(&["cors"]).is_err());
}

/// `ipnet` 2.12.3 refuses an IPv4 octet with a leading zero and an IPv6
/// `::` that stands for no group, as std and Ferrum Edge's
/// `FERRUM_TRUSTED_PROXIES` parser do. Every CIDR key refuses them when the
/// configuration loads, from a file or the environment, and the error names
/// the key and the fix without quoting the value (#404).
#[test]
fn cidr_entries_with_leading_zero_octets_or_extra_ipv6_groups_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let keys = [
        ("trust", "networks", Some("FERRUM_ALLOY_TRUSTED_NETWORKS")),
        (
            "management.rate_limit",
            "exempt_networks",
            Some("FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_EXEMPT_NETWORKS"),
        ),
        ("edge", "trusted_proxies", None),
    ];
    for (section, key, var) in keys {
        for bad in [
            "010.0.0.0/8",
            "10.0.0.01/32",
            "::ffff:010.0.0.1/128",
            "1:2:3:4::5:6:7:8/128",
        ] {
            let path = write(
                &dir,
                "cidr.toml",
                &format!("[{section}]\n{key} = [\"{bad}\"]\n"),
            );
            let mut errors =
                vec![load_from(Some(&path), env(&[]), &Overrides::default()).unwrap_err()];
            if let Some(var) = var {
                errors
                    .push(load_from(None, env(&[(var, bad)]), &Overrides::default()).unwrap_err());
            }
            for error in errors {
                let rendered = error.to_string();
                assert!(matches!(error, ConfigError::Schema(_)), "{rendered}");
                assert!(
                    rendered.contains(
                        "invalid IP address syntax (write IPv4 octets without leading zeros"
                    ),
                    "{section}.{key} = {bad:?}: {rendered}"
                );
                assert!(
                    rendered.contains(&format!("(at `{section}.{key}`)")),
                    "{rendered}"
                );
                assert!(!rendered.contains(bad), "{rendered}");
            }
        }
        for good in [
            "10.0.0.0/8",
            "10.0.0.1/32",
            "2001:db8::/32",
            "1:2:3:4:5:6:7:8/128",
        ] {
            let path = write(
                &dir,
                "cidr.toml",
                &format!("[{section}]\n{key} = [\"{good}\"]\n"),
            );
            load_from(Some(&path), env(&[]), &Overrides::default())
                .unwrap_or_else(|e| panic!("{section}.{key} = {good:?}: {e}"));
        }
    }
}

/// `telemetry.request_id.header` and `logging.filter` are checked with the
/// constructors startup uses, so `check` refuses what startup refuses
/// (#392).
#[test]
fn request_id_header_and_log_filter_are_checked_as_startup_checks_them() {
    let errors = |mutate: &dyn Fn(&mut AlloyConfig)| -> Vec<String> {
        let mut config = AlloyConfig::default();
        mutate(&mut config);
        config
            .check(NO_FEATURES)
            .into_iter()
            .filter(|issue| issue.error)
            .map(|issue| issue.message)
            .collect()
    };
    for header in [
        "authorization",
        "Authorization",
        "set-cookie",
        "cache-control",
        "traceparent",
        "x-consumer-username",
        "server-timing",
        "",
        "x request id",
        "x-request-id ",
    ] {
        let found = errors(&|c| c.telemetry.request_id.header = header.into());
        assert!(
            found.len() == 1
                && found[0].starts_with("telemetry.request_id.header: invalid request id header"),
            "{header:?}: {found:?}"
        );
        let startup = ferrum_alloy::telemetry::TelemetryLayer::new({
            let mut config = AlloyConfig::default();
            config.telemetry.request_id.header = header.into();
            config.telemetry
        });
        assert!(startup.is_err(), "{header:?}: startup refuses it too");
    }
    for filter in ["info,ferrum_alloy=loud", "foo=bar"] {
        let found = errors(&|c| c.logging.filter = Some(filter.into()));
        assert!(
            found.len() == 1 && found[0].starts_with("logging.filter: invalid log filter"),
            "{filter:?}: {found:?}"
        );
    }
    for valid in [
        errors(&|_| {}),
        errors(&|c| c.telemetry.request_id.header = "X-Correlation-Id".into()),
        errors(&|c| c.logging.filter = Some("debug,hyper=off".into())),
    ] {
        assert!(valid.is_empty(), "{valid:?}");
    }
    let mut config = AlloyConfig::default();
    config.telemetry.request_id.header = "authorization".into();
    assert!(config.validate(NO_FEATURES).is_err());
}

#[test]
fn enabled_otlp_export_is_checked_as_startup_checks_it() {
    let errors = |mutate: &dyn Fn(&mut AlloyConfig)| -> Vec<String> {
        let mut config = AlloyConfig::default();
        config.otlp.enabled = true;
        mutate(&mut config);
        config
            .check(&["otel"])
            .into_iter()
            .filter(|issue| issue.error)
            .map(|issue| issue.message)
            .collect()
    };
    let check = |mutate: &dyn Fn(&mut AlloyConfig), expect: &str| {
        let errors = errors(mutate);
        assert!(
            errors.iter().any(|message| message == expect),
            "expected {expect:?} in {errors:?}"
        );
        assert!(
            errors.iter().all(|message| !message.contains("secret")),
            "{errors:?}"
        );
    };
    let defaults = errors(&|_| {});
    assert!(defaults.is_empty(), "{defaults:?}");
    check(
        &|c| c.otlp.timeout_ms = 0,
        "otlp.timeout_ms must be greater than zero",
    );
    check(
        &|c| c.otlp.timeout_ms = MAX_TIMEOUT_MS + 1,
        "otlp.timeout_ms must not exceed 24 hours (86400000)",
    );
    let at_cap = errors(&|c| c.otlp.timeout_ms = MAX_TIMEOUT_MS);
    assert!(at_cap.is_empty(), "{at_cap:?}");
    check(
        &|c| c.otlp.scheduled_delay_ms = 0,
        "otlp.scheduled_delay_ms must be greater than zero",
    );
    check(
        &|c| c.otlp.max_queue_bytes = 0,
        "otlp.max_queue_bytes must be greater than zero",
    );
    check(
        &|c| c.otlp.max_request_bytes = 0,
        "otlp.max_request_bytes must be greater than zero",
    );
    check(
        &|c| c.otlp.max_export_batch = c.otlp.max_queue_spans + 1,
        "otlp.max_export_batch must not exceed otlp.max_queue_spans",
    );
    check(
        &|c| c.otlp.endpoint = Some("grpc://collector:4317".into()),
        "otlp.endpoint must be a valid http(s) URL without credentials",
    );
    check(
        &|c| c.otlp.endpoint = Some("https://user:secret@collector/v1/traces".into()),
        "otlp.endpoint must be a valid http(s) URL without credentials",
    );

    // Startup validates these only when export is enabled.
    let mut disabled = AlloyConfig::default();
    disabled.otlp.timeout_ms = 0;
    disabled.otlp.endpoint = Some("grpc://collector:4317".into());
    disabled.validate(NO_FEATURES).unwrap();
}

#[test]
fn semaphore_capacities_are_bounded_before_construction() {
    // Both counts become Tokio semaphore permits; above MAX_PERMITS the
    // semaphore constructor would panic, so validation must reject them.
    let max = tokio::sync::Semaphore::MAX_PERMITS;
    for field in ["max_connections", "max_in_flight_requests"] {
        let mut config = AlloyConfig::default();
        match field {
            "max_connections" => config.server.max_connections = max + 1,
            _ => config.server.max_in_flight_requests = max + 1,
        }
        let error = config.validate(NO_FEATURES).unwrap_err().to_string();
        assert!(error.contains(field), "{field}: {error}");

        let mut config = AlloyConfig::default();
        match field {
            "max_connections" => config.server.max_connections = max,
            _ => config.server.max_in_flight_requests = max,
        }
        config.validate(NO_FEATURES).unwrap();
    }
    // Admission disabled (0 = unlimited) stays accepted.
    let mut config = AlloyConfig::default();
    config.server.max_in_flight_requests = 0;
    config.validate(NO_FEATURES).unwrap();
}

#[test]
fn jwks_url_check_and_verifier_share_one_parsed_policy() {
    let accepted = [
        "https://idp.example.com/jwks",
        "http://127.0.0.1:8080/jwks",
        "http://[::1]:8080/jwks",
        "https://localhost/jwks",
    ];
    let rejected = [
        "http://idp.example.com/jwks",
        "http://localhost/jwks",
        "http://LOCALHOST:8080/jwks",
        "http://localhost.evil.example/jwks",
        "http://127.0.0.1.evil.example/jwks",
        "http://user@localhost.evil.example/jwks",
        "http://localhost@idp.example/jwks",
        "http://idp.example\\@localhost/jwks",
        "https://idp.example:99999/jwks",
        "https://[not-ipv6]/jwks",
        "https://xn--/jwks",
        "https://",
        "not a url",
    ];
    let features = &["jwt"];
    for url in accepted {
        let mut config = AlloyConfig::default();
        let mut jwt = JwtSettings::new("https://issuer.test", vec!["api".into()]);
        jwt.jwks_url = Some(url.into());
        config.auth.jwt = Some(jwt);
        config
            .validate(features)
            .unwrap_or_else(|e| panic!("{url} should validate: {e}"));
    }
    for url in rejected {
        let mut config = AlloyConfig::default();
        let mut jwt = JwtSettings::new("https://issuer.test", vec!["api".into()]);
        jwt.jwks_url = Some(url.into());
        config.auth.jwt = Some(jwt);
        let error = config.validate(features).unwrap_err().to_string();
        assert!(error.contains("jwks_url"), "{url}: {error}");
    }
}

#[test]
fn openapi_ui_needs_its_feature_and_a_path_of_its_own() {
    let features = &["openapi", "openapi-ui"];
    let mut config = AlloyConfig::default();
    config.openapi.ui = true;
    config.validate(features).unwrap();
    let error = config.validate(&["openapi"]).unwrap_err().to_string();
    assert!(error.contains("`openapi-ui` feature"), "{error}");

    for (ui_path, expected) in [
        ("docs", "openapi.ui_path must be a path like /docs"),
        ("/", "openapi.ui_path must be a path like /docs"),
        ("/docs/", "openapi.ui_path must be a path like /docs"),
        (
            "//evil.example",
            "openapi.ui_path must be a path like /docs",
        ),
        ("/a/../docs", "openapi.ui_path must be a path like /docs"),
        ("/do cs", "openapi.ui_path must be a path like /docs"),
        (r#"/docs"x"#, "openapi.ui_path must be a path like /docs"),
        ("/docs?x", "openapi.ui_path must be a path like /docs"),
        ("/openapi.json", "another served path"),
        ("/health", "another served path"),
        ("/metrics", "another served path"),
        ("/livez", "another served path"),
        ("/readyz", "another served path"),
        ("/diagnostics", "outside /diagnostics"),
        ("/diagnostics/ui", "outside /diagnostics"),
    ] {
        let mut config = AlloyConfig::default();
        config.openapi.ui = true;
        config.openapi.ui_path = ui_path.into();
        let error = config.validate(features).unwrap_err().to_string();
        assert!(error.contains(expected), "{ui_path}: {error}");
    }

    let mut config = AlloyConfig::default();
    config.openapi.ui = true;
    config.openapi.ui_path = "/api".into();
    config.openapi.path = "/api/openapi.json".into();
    let error = config.validate(features).unwrap_err().to_string();
    assert!(error.contains("another served path"), "{error}");
    config.openapi.ui_path = "/api/docs".into();
    config.validate(features).unwrap();

    let mut config = AlloyConfig::default();
    config.openapi.ui_path = "not checked while the UI is off".into();
    config.validate(NO_FEATURES).unwrap();
}

#[test]
fn a_public_openapi_ui_is_flagged() {
    let mut config = AlloyConfig::default();
    config.openapi.ui = true;
    config.openapi.public = true;
    let warnings = config.validate(&["openapi", "openapi-ui"]).unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.message.contains("documentation UI unauthenticated")),
        "{warnings:?}"
    );
}

#[test]
fn gateway_modes_require_verified_identities() {
    let features = &["edge"];
    let mut config = AlloyConfig::default();
    config.edge.mode = EdgeMode::GatewayRequired;
    config.trust.networks = vec!["10.0.0.0/8".parse().unwrap()];
    let error = config.validate(features).unwrap_err().to_string();
    assert!(error.contains("trust.identities"), "{error}");
    config.trust.identities = vec!["spiffe://ferrum.test/ns/edge/sa/gateway".into()];
    config.validate(features).unwrap();

    let mut config = AlloyConfig::default();
    config.edge.accept_consumer_identity = true;
    config.trust.networks = vec!["10.0.0.0/8".parse().unwrap()];
    assert!(
        config
            .validate(features)
            .unwrap_err()
            .to_string()
            .contains("network trust")
    );
}

/// Every `[edge]` setting the Edge policy layer applies needs the `edge`
/// feature, in `standalone` mode too: without it no layer is installed, so
/// the setting would be silently ignored.
#[test]
fn edge_settings_require_the_edge_feature_in_every_mode() {
    let errors = |mutate: &dyn Fn(&mut AlloyConfig), features: &[&str]| -> Vec<String> {
        let mut config = AlloyConfig::default();
        config.trust.identities = vec!["spiffe://ferrum.test/ns/edge/sa/gateway".into()];
        mutate(&mut config);
        config
            .check(features)
            .into_iter()
            .filter(|issue| issue.error)
            .map(|issue| issue.message)
            .collect()
    };
    let requires_edge = |mutate: &dyn Fn(&mut AlloyConfig), expect: &str| {
        let without = errors(mutate, &["tls"]);
        assert!(
            without.iter().any(|message| message == expect),
            "expected {expect:?} in {without:?}"
        );
        let with = errors(mutate, &["tls", "edge"]);
        assert!(with.is_empty(), "{with:?}");
    };
    requires_edge(
        &|c| c.edge.accept_consumer_identity = true,
        "edge.accept_consumer_identity requires the `edge` feature",
    );
    requires_edge(
        &|c| c.edge.trusted_proxies = vec!["10.0.0.0/8".parse().unwrap()],
        "edge.trusted_proxies requires the `edge` feature",
    );
    requires_edge(
        &|c| c.edge.mode = EdgeMode::GatewayPreferred,
        "edge.mode requires the `edge` feature",
    );
    let mut config = AlloyConfig::default();
    config.trust.identities = vec!["spiffe://ferrum.test/ns/edge/sa/gateway".into()];
    config.edge.accept_consumer_identity = true;
    assert!(
        config
            .validate(&["tls"])
            .unwrap_err()
            .to_string()
            .contains("`edge` feature")
    );
    let defaults = errors(&|_| {}, &["tls"]);
    assert!(defaults.is_empty(), "{defaults:?}");
}

/// `edge.trusted_proxies` mirrors Edge's `FERRUM_TRUSTED_PROXIES`; a `/0`
/// would trust every forwarded entry, so it is refused (#308).
#[test]
fn edge_trusted_proxies_parse_and_refuse_whole_families() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        &dir,
        "alloy.toml",
        "[edge]\ntrusted_proxies = [\"10.0.0.0/8\", \"2001:db8::/32\"]\n",
    );
    let (config, _) = load_from(Some(&path), env(&[]), &Overrides::default()).unwrap();
    assert_eq!(config.edge.trusted_proxies.len(), 2);
    config.validate(&["edge"]).unwrap();

    for whole in ["0.0.0.0/0", "::/0", "::ffff:0.0.0.0/96"] {
        let mut config = AlloyConfig::default();
        config.edge.trusted_proxies = vec![whole.parse().unwrap()];
        let error = config.validate(&["edge"]).unwrap_err().to_string();
        assert!(error.contains("edge.trusted_proxies"), "{whole}: {error}");
    }
}

#[test]
fn warnings_flag_risky_but_valid_choices() {
    let mut config = AlloyConfig::default();
    config.server.bind = "0.0.0.0:8080".parse().unwrap();
    config.telemetry.trace_context.accept_incoming = ferrum_alloy::telemetry::AcceptPolicy::Any;
    config.telemetry.request_id.accept_incoming = ferrum_alloy::telemetry::AcceptPolicy::Any;
    let warnings = config.validate(NO_FEATURES).unwrap();
    let text: Vec<&str> = warnings.iter().map(|w| w.message.as_str()).collect();
    assert!(text.iter().any(|w| w.contains("non-loopback")), "{text:?}");
    assert!(
        text.iter().any(|w| w.contains("force sampling")),
        "{text:?}"
    );
    assert!(
        text.iter()
            .any(|w| w.contains("request_id.accept_incoming")),
        "{text:?}"
    );
}

#[test]
fn incoming_request_ids_are_kept_only_from_trusted_peers_by_default() {
    let config = AlloyConfig::default();
    let policy = config.telemetry.request_id.accept_incoming;
    assert_eq!(policy, ferrum_alloy::telemetry::AcceptPolicy::TrustedPeers);
    let warnings = config.validate(NO_FEATURES).unwrap();
    let text: Vec<&str> = warnings.iter().map(|w| w.message.as_str()).collect();
    assert!(
        !text
            .iter()
            .any(|w| w.contains("request_id.accept_incoming")),
        "{text:?}"
    );
}

/// A TLS configuration with required client authentication, plus `extra`
/// variables.
fn tls_config(extra: &[(&str, &str)]) -> AlloyConfig {
    let mut vars = vec![
        ("FERRUM_ALLOY_TLS_CERT_PATH", "c"),
        ("FERRUM_ALLOY_TLS_KEY_PATH", "k"),
        ("FERRUM_ALLOY_TLS_CLIENT_CA_PATH", "ca.pem"),
        ("FERRUM_ALLOY_TLS_CLIENT_AUTH", "required"),
    ];
    vars.extend_from_slice(extra);
    load_from(None, env(&vars), &Overrides::default())
        .unwrap()
        .0
}

#[test]
fn client_crl_settings_default_to_fail_closed_and_read_the_environment() {
    let config = tls_config(&[]);
    let tls = config.server.tls.as_ref().unwrap();
    assert!(tls.client_crl_paths.is_empty());
    assert_eq!(tls.client_crl_depth, CrlDepth::Chain);
    assert_eq!(tls.client_crl_unknown_status, CrlUnknownStatus::Deny);
    assert_eq!(tls.client_crl_expiration, CrlExpiration::Enforce);
    assert!(config.validate(&["tls"]).unwrap().is_empty());

    let config = tls_config(&[
        (
            "FERRUM_ALLOY_TLS_CLIENT_CRL_PATHS",
            "root.crl, intermediate.crl",
        ),
        ("FERRUM_ALLOY_TLS_CLIENT_CRL_DEPTH", "end_entity"),
        ("FERRUM_ALLOY_TLS_CLIENT_CRL_UNKNOWN_STATUS", "allow"),
        ("FERRUM_ALLOY_TLS_CLIENT_CRL_EXPIRATION", "ignore"),
    ]);
    let tls = config.server.tls.as_ref().unwrap();
    let expected: Vec<PathBuf> = vec!["root.crl".into(), "intermediate.crl".into()];
    assert_eq!(tls.client_crl_paths, expected);
    assert_eq!(tls.client_crl_depth, CrlDepth::EndEntity);
    assert_eq!(tls.client_crl_unknown_status, CrlUnknownStatus::Allow);
    assert_eq!(tls.client_crl_expiration, CrlExpiration::Ignore);
    let warnings = config.validate(&["tls"]).unwrap();
    let text: Vec<&str> = warnings.iter().map(|w| w.message.as_str()).collect();
    assert!(
        text.iter().any(|w| w.contains("unknown_status = allow")),
        "{text:?}"
    );
    assert!(
        text.iter().any(|w| w.contains("expiration = ignore")),
        "{text:?}"
    );
}

#[test]
fn client_crl_settings_are_validated() {
    let mut config = tls_config(&[("FERRUM_ALLOY_TLS_CLIENT_CRL_PATHS", "ca.crl")]);
    if let Some(tls) = config.server.tls.as_mut() {
        tls.client_auth = ClientAuth::None;
        tls.client_ca_path = None;
    }
    let error = config.validate(&["tls"]).unwrap_err().to_string();
    assert!(
        error.contains("server.tls.client_crl_paths is set but client_auth is none"),
        "{error}"
    );

    for (name, value) in [
        ("FERRUM_ALLOY_TLS_CLIENT_CRL_DEPTH", "end_entity"),
        ("FERRUM_ALLOY_TLS_CLIENT_CRL_UNKNOWN_STATUS", "allow"),
        ("FERRUM_ALLOY_TLS_CLIENT_CRL_EXPIRATION", "ignore"),
    ] {
        let error = tls_config(&[(name, value)])
            .validate(&["tls"])
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("has no effect without client_crl_paths"),
            "{name}: {error}"
        );
    }
}

#[test]
fn tls_reload_interval_defaults_to_a_minute_and_is_validated() {
    let config = tls_config(&[]);
    let tls = config.server.tls.as_ref().unwrap();
    assert_eq!(tls.reload_interval_ms, 60_000);

    for (value, valid) in [
        ("0", true),
        ("99", false),
        ("100", true),
        ("86400000", true),
        ("86400001", false),
    ] {
        let config = tls_config(&[("FERRUM_ALLOY_TLS_RELOAD_INTERVAL_MS", value)]);
        let tls = config.server.tls.as_ref().unwrap();
        assert_eq!(tls.reload_interval_ms.to_string(), value);
        match config.validate(&["tls"]) {
            Ok(_) => assert!(valid, "{value} was accepted"),
            Err(error) => {
                let error = error.to_string();
                assert!(!valid, "{value}: {error}");
                assert!(error.contains("reload_interval_ms"), "{error}");
            }
        }
    }
}

#[test]
fn diagnostics_retention_bounds_are_validated() {
    let (config, _) = load_from(None, env(&[]), &Overrides::default()).unwrap();
    assert_eq!(config.diagnostics.max_records, 1_024);
    assert_eq!(config.diagnostics.max_bytes, 1024 * 1024);
    assert_eq!(config.diagnostics.max_age_ms, 15 * 60 * 1000);

    for max_age in ["0", "1000", "86400000"] {
        let vars = [
            ("FERRUM_ALLOY_DIAGNOSTICS_MAX_RECORDS", "65536"),
            ("FERRUM_ALLOY_DIAGNOSTICS_MAX_BYTES", "4096"),
            ("FERRUM_ALLOY_DIAGNOSTICS_MAX_AGE_MS", max_age),
        ];
        let (config, _) = load_from(None, env(&vars), &Overrides::default()).unwrap();
        assert_eq!(config.diagnostics.max_records, 65_536);
        assert_eq!(config.diagnostics.max_age_ms.to_string(), max_age);
        config.validate(NO_FEATURES).unwrap();
    }

    for (name, value, expected) in [
        (
            "FERRUM_ALLOY_DIAGNOSTICS_MAX_RECORDS",
            "0",
            "diagnostics.max_records must be within 1..=65536",
        ),
        (
            "FERRUM_ALLOY_DIAGNOSTICS_MAX_RECORDS",
            "65537",
            "diagnostics.max_records must be within 1..=65536",
        ),
        (
            "FERRUM_ALLOY_DIAGNOSTICS_MAX_BYTES",
            "4095",
            "diagnostics.max_bytes must be within 4096..=67108864",
        ),
        (
            "FERRUM_ALLOY_DIAGNOSTICS_MAX_BYTES",
            "67108865",
            "diagnostics.max_bytes must be within 4096..=67108864",
        ),
        (
            "FERRUM_ALLOY_DIAGNOSTICS_MAX_AGE_MS",
            "999",
            "diagnostics.max_age_ms must be 0 (disabled) or within 1000..=86400000",
        ),
        (
            "FERRUM_ALLOY_DIAGNOSTICS_MAX_AGE_MS",
            "86400001",
            "diagnostics.max_age_ms must be 0 (disabled) or within 1000..=86400000",
        ),
    ] {
        let (config, _) = load_from(None, env(&[(name, value)]), &Overrides::default()).unwrap();
        let error = config.validate(NO_FEATURES).unwrap_err().to_string();
        assert!(error.contains(expected), "{name}={value}: {error}");
    }
}

#[test]
fn every_environment_variable_is_documented() {
    let docs = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/configuration.md"),
    )
    .unwrap();
    for var in ENV_VARS {
        assert!(
            docs.contains(var.name),
            "{} is missing from docs/configuration.md",
            var.name
        );
    }
    for name in CLI_ENV_VARS {
        assert!(
            docs.contains(*name),
            "{name} is missing from docs/configuration.md"
        );
    }
    assert!(docs.contains("FERRUM_ALLOY_CONFIG"));
}

#[test]
fn env_var_table_maps_to_real_config_paths() {
    // Setting each variable to a type-appropriate value must deserialize.
    for var in ENV_VARS {
        let value = match var.kind {
            ferrum_alloy::config::EnvKind::Uint => "5",
            ferrum_alloy::config::EnvKind::Float => "0.5",
            ferrum_alloy::config::EnvKind::Bool => "false",
            ferrum_alloy::config::EnvKind::List => match var.name {
                "FERRUM_ALLOY_TRUSTED_NETWORKS" => "10.0.0.0/8",
                "FERRUM_ALLOY_MANAGEMENT_RATE_LIMIT_EXEMPT_NETWORKS" => "10.0.0.0/8",
                _ => "a,b",
            },
            _ => match var.name {
                "FERRUM_ALLOY_BIND" | "FERRUM_ALLOY_MANAGEMENT_BIND" => "127.0.0.1:1234",
                "FERRUM_ALLOY_LOG_FORMAT" => "json",
                "FERRUM_ALLOY_TRACE_CONTEXT_ACCEPT" => "never",
                "FERRUM_ALLOY_SERVER_TIMING" => "disabled",
                "FERRUM_ALLOY_EDGE_MODE" => "standalone",
                "FERRUM_ALLOY_TLS_CLIENT_AUTH" | "FERRUM_ALLOY_MANAGEMENT_TLS_CLIENT_AUTH" => {
                    "none"
                }
                "FERRUM_ALLOY_TLS_CLIENT_CRL_DEPTH"
                | "FERRUM_ALLOY_MANAGEMENT_TLS_CLIENT_CRL_DEPTH" => "end_entity",
                "FERRUM_ALLOY_TLS_CLIENT_CRL_UNKNOWN_STATUS"
                | "FERRUM_ALLOY_MANAGEMENT_TLS_CLIENT_CRL_UNKNOWN_STATUS" => "allow",
                "FERRUM_ALLOY_TLS_CLIENT_CRL_EXPIRATION"
                | "FERRUM_ALLOY_MANAGEMENT_TLS_CLIENT_CRL_EXPIRATION" => "ignore",
                _ => "value",
            },
        };
        let mut vars = vec![(var.name, value)];
        // TLS and JWT sections need their required siblings.
        if var.path.starts_with(&["server", "tls"]) {
            vars.extend([
                ("FERRUM_ALLOY_TLS_CERT_PATH", "c"),
                ("FERRUM_ALLOY_TLS_KEY_PATH", "k"),
            ]);
        }
        if var.path.starts_with(&["management", "tls"]) {
            vars.extend([
                ("FERRUM_ALLOY_MANAGEMENT_TLS_CERT_PATH", "c"),
                ("FERRUM_ALLOY_MANAGEMENT_TLS_KEY_PATH", "k"),
            ]);
        }
        if var.path.starts_with(&["auth", "jwt"]) {
            vars.extend([
                ("FERRUM_ALLOY_JWT_ISSUER", "i"),
                ("FERRUM_ALLOY_JWT_AUDIENCES", "a"),
            ]);
        }
        vars.sort();
        vars.dedup_by_key(|(name, _)| *name);
        let result = load_from(None, env(&vars), &Overrides::default());
        assert!(result.is_ok(), "{} = {value}: {:?}", var.name, result.err());
    }
}
