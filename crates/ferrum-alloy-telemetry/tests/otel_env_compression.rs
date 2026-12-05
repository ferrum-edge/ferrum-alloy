//! A compression codec requested through `OTEL_EXPORTER_OTLP_*COMPRESSION`
//! that this build's exporter lacks fails pipeline startup instead of being
//! silently ignored. (This test build does not enable the exporter's
//! `gzip-http` or `zstd-http` feature.)

#![cfg(all(feature = "otel", feature = "axum"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use std::process::Command;
use std::sync::Arc;

use ferrum_alloy_telemetry::metrics::Metrics;
use ferrum_alloy_telemetry::otel::{OtelError, OtelPipeline, OtlpConfig, ServiceResource};

const VARS: [&str; 2] = [
    "OTEL_EXPORTER_OTLP_TRACES_COMPRESSION",
    "OTEL_EXPORTER_OTLP_COMPRESSION",
];

fn run_child(test: &str, vars: &[(&str, &str)]) -> String {
    let mut command = Command::new(std::env::current_exe().unwrap());
    for name in VARS {
        command.env_remove(name);
    }
    for (name, value) in vars {
        command.env(name, value);
    }
    let output = command
        .args(["--exact", test, "--ignored", "--nocapture"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "child test failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("1 passed"), "{stdout}");
    stdout
}

#[test]
fn a_requested_codec_fails_startup_naming_the_variable() {
    for (vars, expected) in [
        (
            vec![("OTEL_EXPORTER_OTLP_COMPRESSION", "gzip")],
            "OTEL_EXPORTER_OTLP_COMPRESSION=gzip: the OTLP exporter in this build has no gzip codec",
        ),
        (
            vec![("OTEL_EXPORTER_OTLP_TRACES_COMPRESSION", "ZSTD")],
            "OTEL_EXPORTER_OTLP_TRACES_COMPRESSION=zstd: the OTLP exporter in this build has no zstd codec",
        ),
        (
            vec![("OTEL_EXPORTER_OTLP_COMPRESSION", "brotli")],
            "OTEL_EXPORTER_OTLP_COMPRESSION has an unsupported value",
        ),
    ] {
        let stdout = run_child("compression_child_fails_startup", &vars);
        assert!(stdout.contains(expected), "{stdout}");
        assert!(!stdout.contains("brotli"), "{stdout}");
    }
}

#[test]
fn none_or_unset_starts() {
    for vars in [
        vec![],
        vec![("OTEL_EXPORTER_OTLP_COMPRESSION", "none")],
        vec![
            ("OTEL_EXPORTER_OTLP_TRACES_COMPRESSION", "none"),
            ("OTEL_EXPORTER_OTLP_COMPRESSION", "gzip"),
        ],
    ] {
        run_child("compression_child_starts", &vars);
    }
}

fn pipeline() -> Result<OtelPipeline, OtelError> {
    let mut config = OtlpConfig::default();
    config.endpoint = Some("http://127.0.0.1:9/v1/traces".into());
    OtelPipeline::otlp(
        &ServiceResource::new("env-compression-test"),
        &config,
        Arc::new(Metrics::default()),
    )
}

#[test]
#[ignore = "runs in an isolated process with compression environment variables set"]
fn compression_child_fails_startup() {
    let error = pipeline().unwrap_err();
    println!("{error}");
}

#[test]
#[ignore = "runs in an isolated process with compression environment variables set"]
fn compression_child_starts() {
    let pipeline = pipeline().unwrap();
    pipeline
        .shutdown(std::time::Duration::from_secs(1))
        .unwrap();
}
