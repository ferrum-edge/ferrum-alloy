//! `OTEL_EXPORTER_OTLP_*COMPRESSION` as Alloy's OTLP pipeline reads it: a
//! codec the exporter has compiled in compresses exports; one it lacks fails
//! pipeline startup naming the variable instead of being silently ignored.
//! Alloy's own features compile no codec in, but an application (or
//! `--features opentelemetry-otlp/gzip-http`) can, so the expectations
//! follow what this build's exporter supports.

#![cfg(all(feature = "otel", feature = "axum"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use ferrum_alloy_telemetry::metrics::Metrics;
use ferrum_alloy_telemetry::otel::{OtelError, OtelPipeline, OtlpConfig, ServiceResource};
use opentelemetry_otlp::{Compression, WithExportConfig as _, WithHttpConfig as _};
use tracing_subscriber::layer::SubscriberExt as _;

const VARS: [&str; 2] = [
    "OTEL_EXPORTER_OTLP_TRACES_COMPRESSION",
    "OTEL_EXPORTER_OTLP_COMPRESSION",
];

/// Whether this build's exporter has `codec` compiled in. The client is
/// explicit because reqwest's implicit one needs a process-wide rustls
/// crypto provider.
fn compiled_in(codec: Compression) -> bool {
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(rustls::RootCertStore::empty())
    .with_no_client_auth();
    let client = reqwest::blocking::Client::builder()
        .tls_backend_preconfigured(tls)
        .build()
        .unwrap();
    opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .with_http_client(client)
        .with_endpoint("http://127.0.0.1:9/v1/traces")
        .with_compression(codec)
        .build()
        .is_ok()
}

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

/// Starts the pipeline in a child with `vars` and returns either the
/// `content-encoding` of its first export (`none` when absent) or the
/// startup error.
fn export_encoding(vars: &[(&str, &str)]) -> Result<String, String> {
    let stdout = run_child("compression_child_exports", vars);
    let line = |prefix: &str| {
        stdout
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .map(str::to_owned)
    };
    match (line("encoding="), line("startup error=")) {
        (Some(encoding), None) => Ok(encoding),
        (None, Some(error)) => Err(error),
        _ => panic!("unexpected child output:\n{stdout}"),
    }
}

#[test]
fn a_requested_codec_compresses_or_fails_startup_naming_the_variable() {
    for (variable, value, codec, name) in [
        (VARS[1], "gzip", Compression::Gzip, "gzip"),
        (VARS[0], "ZSTD", Compression::Zstd, "zstd"),
    ] {
        let result = export_encoding(&[(variable, value)]);
        if compiled_in(codec) {
            assert_eq!(result, Ok(name.to_owned()), "{variable}={value}");
        } else {
            let error = result.unwrap_err();
            let expected =
                format!("{variable}={name}: the OTLP exporter in this build has no {name} codec");
            assert!(error.contains(&expected), "{error}");
        }
    }
}

#[test]
fn an_unknown_value_fails_startup_without_echoing_it() {
    let error = export_encoding(&[(VARS[1], "brotli")]).unwrap_err();
    assert!(
        error.contains("OTEL_EXPORTER_OTLP_COMPRESSION has an unsupported value"),
        "{error}"
    );
    assert!(!error.contains("brotli"), "{error}");
}

#[test]
fn none_unset_or_empty_export_uncompressed() {
    for vars in [
        vec![],
        vec![(VARS[1], "none")],
        vec![(VARS[0], "None"), (VARS[1], "gzip")],
        vec![(VARS[0], ""), (VARS[1], "NONE")],
    ] {
        assert_eq!(export_encoding(&vars), Ok("none".to_owned()), "{vars:?}");
    }
}

/// Accepts one OTLP request on `listener` and returns its
/// `content-encoding` header (`none` when absent).
fn receive_one(listener: &TcpListener) -> String {
    let (stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut encoding = "none".to_owned();
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "content-encoding" => encoding = value.to_owned(),
                "content-length" => length = value.parse().unwrap(),
                _ => {}
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    reader
        .get_mut()
        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
        .unwrap();
    encoding
}

#[test]
#[ignore = "runs in an isolated process with compression environment variables set"]
fn compression_child_exports() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut config = OtlpConfig::default();
    config.endpoint = Some(format!(
        "http://{}/v1/traces",
        listener.local_addr().unwrap()
    ));
    let pipeline = match OtelPipeline::otlp(
        &ServiceResource::new("env-compression-test"),
        &config,
        Arc::new(Metrics::default()),
    ) {
        Ok(pipeline) => pipeline,
        Err(error) => {
            let error: OtelError = error;
            println!("startup error={error}");
            return;
        }
    };
    let sink = std::thread::spawn(move || receive_one(&listener));
    let subscriber = tracing_subscriber::registry().with(pipeline.layer());
    tracing::subscriber::with_default(subscriber, || {
        tracing::info_span!("compression-probe").in_scope(|| {});
    });
    pipeline.force_flush().unwrap();
    println!("encoding={}", sink.join().unwrap());
    pipeline.shutdown(Duration::from_secs(1)).unwrap();
}
