//! Hosted HTTP fixtures for the service `diagnose --url` retrieval path.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{ErrorKind, Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};

#[path = "support/trickle.rs"]
mod trickle;

const TOKEN_ENV: &str = "FERRUM_ALLOY_DIAGNOSTICS_TOKEN";
const TOKEN: &str = "private-service-lookup-credential";

fn bin() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferrum-alloy"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("FERRUM_ALLOY_") {
            command.env_remove(name);
        }
    }
    command.env(TOKEN_ENV, TOKEN);
    command
}

fn report() -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = root.join("contracts/fixtures/reports/db-operation-dominates.json");
    String::from_utf8(std::fs::read(path).unwrap()).unwrap()
}

fn diagnose(url: &str, timeout_ms: &str) -> Output {
    bin()
        .args([
            "diagnose",
            "--url",
            url,
            "--request-id",
            "req-1",
            "--timeout-ms",
            timeout_ms,
            "--format",
            "json",
        ])
        .output()
        .unwrap()
}

/// Serve a report and record the request.
fn serve(body: String) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error)
                    if error.kind() == ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("service request did not arrive: {error}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream.set_nodelay(true).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut byte = [0; 1];
        while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
            request.push(byte[0]);
            assert!(request.len() < 32 * 1024);
        }
        assert!(request.ends_with(b"\r\n\r\n"));
        let response_body_bytes = body.len();
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
             content-length: {response_body_bytes}\r\nconnection: close\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).unwrap();
        if let Err(error) = stream.write_all(body.as_bytes()) {
            trickle::assert_client_disconnect(&error, "body write");
        }
        String::from_utf8(request).unwrap()
    });
    (url, server)
}

fn assert_private(output: &Output) {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!text.contains(TOKEN), "{text}");
}

/// The error on stderr, after checking that stdout is only the JSON document
/// that reports the same one.
fn json_error(output: &Output) -> String {
    let error = String::from_utf8_lossy(&output.stderr).into_owned();
    let document: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let reason = error.strip_prefix("error: ").unwrap().trim_end();
    assert_eq!(document, serde_json::json!({ "errors": [reason] }));
    error
}

#[test]
fn an_ordinary_service_report_is_fetched_successfully() {
    let body = report();
    let (url, server) = serve(body);
    let output = diagnose(&url, "1000");
    let request = server.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("alloy.service.operation_dominates"));
    assert!(request.starts_with("GET /diagnostics/v1/requests/req-1 HTTP/1.1\r\n"));
    assert!(
        request
            .to_ascii_lowercase()
            .contains(&format!("authorization: bearer {TOKEN}"))
    );
    assert_private(&output);
}

/// A hostile or wrong service receives the credential and can reflect it
/// into the report; no output may repeat it.
#[test]
fn a_reflected_service_credential_is_redacted_from_output() {
    let body = report().replace("orders-1", TOKEN);
    let (url, server) = serve(body);
    let output = diagnose(&url, "1000");
    server.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_private(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("[REDACTED]"));
}

/// A `--token-file` credential never appears in the environment, so the
/// redactor must learn it from the resolved credential itself — for the
/// terminal and for `--write-report`, whose purpose is sharing evidence.
#[test]
fn a_reflected_token_file_credential_is_redacted_everywhere() {
    let dir = tempfile::tempdir().unwrap();
    let token_file = dir.path().join("token");
    std::fs::write(&token_file, format!("{TOKEN}\n")).unwrap();
    let saved = dir.path().join("report.json");
    let body = report().replace("orders-1", TOKEN);
    let (url, server) = serve(body);
    let output = bin()
        .env_remove(TOKEN_ENV)
        .args([
            "diagnose",
            "--url",
            &url,
            "--request-id",
            "req-1",
            "--token-file",
            token_file.to_str().unwrap(),
            "--write-report",
            saved.to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    server.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_private(&output);
    let written = std::fs::read_to_string(&saved).unwrap();
    assert!(!written.contains(TOKEN), "{written}");
    assert!(written.contains("[REDACTED]"), "{written}");
}

/// When `--token-file` has overly permissive permissions and its credential
/// collides with both redaction markers (`[REDACTED]` and `[]`) via the path,
/// `diagnose` must still emit the structured path-free permission diagnostic
/// without printing a bare `warning:` or leaking the token or path.
#[cfg(unix)]
#[test]
fn token_file_permission_warning_preserves_diagnostic_on_redaction_marker_collision() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let colliding_dir = dir.path().join("]".repeat(63));
    std::fs::create_dir(&colliding_dir).unwrap();
    let token_file = colliding_dir.join("token");
    let token = "]".repeat(32);
    std::fs::write(&token_file, format!("{token}\n")).unwrap();
    std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o666)).unwrap();

    let (url, server) = serve(report());
    let output = bin()
        .env_remove(TOKEN_ENV)
        .args([
            "diagnose",
            "--url",
            &url,
            "--request-id",
            "req-1",
            "--token-file",
            token_file.to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    server.join().unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("warning: secret file (path redacted)"),
        "expected structured path-free warning, got: {stderr}"
    );
    assert!(
        stderr.contains("(mode 666)"),
        "expected exact mode diagnostic to be preserved, got: {stderr}"
    );
    assert!(
        !stderr.contains(']'),
        "warning must not contain colliding bracket token or path: {stderr}"
    );
    assert!(!stderr.contains(&token), "{stderr}");
}

/// Parser bounds must never turn a complete reflected token into a
/// fragment that exact credential redaction cannot recognize.
#[test]
fn bounded_warnings_do_not_disclose_reflected_credential_fragments() {
    let token = "Q7w8E9r0T1y2U3i4O5p6A7s8D9f0G1h2";
    for case in [
        "long-key",
        "unicode-key",
        "short-keys",
        "name",
        "verification",
        "availability",
        "short-key",
    ] {
        let mut value: serde_json::Value = serde_json::from_str(&report()).unwrap();
        let long_value = format!("{}{token}{}", "n".repeat(450), "z".repeat(100));
        match case {
            "long-key" => value[format!("x{token}{}", "z".repeat(32))] = 0.into(),
            "unicode-key" => value[format!("😀{token}{}", "z".repeat(32))] = 0.into(),
            "short-keys" => {
                for index in 0..8 {
                    value[format!("{index}{}{token}", "x".repeat(31))] = 0.into();
                }
            }
            "name" => value["observations"][0]["name"] = long_value.into(),
            "verification" => value["collection"]["verification"] = long_value.into(),
            "availability" => value["observations"][0]["availability"] = long_value.into(),
            "short-key" => value[format!("x{token}")] = 0.into(),
            _ => unreachable!(),
        }
        value["x-safe"] = 1.into();
        for format in ["human", "json"] {
            for live in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let input = dir.path().join("input.json");
                let token_file = dir.path().join("token");
                let saved = dir.path().join("saved.json");
                std::fs::write(&input, value.to_string()).unwrap();
                std::fs::write(&token_file, format!("{token}\n")).unwrap();
                let mut command = bin();
                command.args(["diagnose", "--format", format, "--write-report"]);
                command.arg(&saved);
                let server = if live {
                    let (url, server) = serve(value.to_string());
                    command.env_remove(TOKEN_ENV).args([
                        "--url",
                        &url,
                        "--request-id",
                        "req-1",
                        "--token-file",
                    ]);
                    command.arg(&token_file);
                    Some(server)
                } else {
                    command.env(TOKEN_ENV, token).arg("--input").arg(&input);
                    None
                };
                let output = command.output().unwrap();
                if let Some(server) = server {
                    let request = server.join().unwrap();
                    assert!(request.to_ascii_lowercase().contains(&format!(
                        "authorization: bearer {}",
                        token.to_ascii_lowercase()
                    )));
                }
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                assert!(
                    output.status.success(),
                    "{case}/{format}/live={live}: {text}"
                );
                assert!(
                    !text.contains(&token[..8]),
                    "{case}/{format}/live={live}: {text}"
                );
                let written = std::fs::read_to_string(saved).unwrap();
                assert!(!written.contains(&token[..8]), "{case}: {written}");
                assert!(written.contains("x-safe"));
                if case == "short-key" {
                    assert!(text.contains("[REDACTED]"), "{text}");
                    assert!(text.contains("x-safe"), "{text}");
                }
            }
        }
    }
}

#[test]
fn a_trickling_service_body_cannot_extend_the_whole_operation_deadline() {
    let proof = trickle::prove_trickle_deadline(&report(), diagnose);
    assert!(
        proof
            .request
            .starts_with("GET /diagnostics/v1/requests/req-1 HTTP/1.1\r\n")
    );
    assert!(
        proof
            .request
            .to_ascii_lowercase()
            .contains(&format!("authorization: bearer {TOKEN}"))
    );
    let output = proof.output;
    assert_eq!(output.status.code(), Some(1));
    let error = json_error(&output);
    assert!(error.contains("reading the report failed"), "{error}");
    // The cause, not only reqwest's "body error", is named.
    assert!(error.contains("timed out"), "{error}");
    assert!(!error.contains(&proof.url), "{error}");
    assert_private(&output);
}

/// A fetched report that `diagnose --input` can save at exactly the byte
/// limit can also be saved by `diagnose --url`, even when the credential
/// occurs in the fetched note, where redacting it lengthens that note.
#[test]
fn a_report_saved_at_the_limit_from_a_file_also_saves_when_fetched() {
    const LIMIT: usize = 4 * 1024 * 1024;
    const CREDENTIAL: &str = "fetched";
    let dir = tempfile::tempdir().unwrap();
    // A live_export report padded with `full` 2,000-byte notes and one of
    // `rest` bytes; compact JSON is used near the limit.
    let body = |full: usize, rest: usize| {
        let mut value: serde_json::Value = serde_json::from_str(&report()).unwrap();
        value["collection"]["method"] = "live_export".into();
        let mut notes = vec![serde_json::Value::from("x".repeat(2_000)); full];
        notes.push("y".repeat(rest).into());
        value["collection"]["notes"] = notes.into();
        serde_json::to_string(&value).unwrap()
    };
    let save_from_file = |body: &str| {
        let input = dir.path().join("input.json");
        let saved = dir.path().join("from-file.json");
        let _ = std::fs::remove_file(&saved);
        std::fs::write(&input, body).unwrap();
        let output = bin()
            .env(TOKEN_ENV, CREDENTIAL)
            .arg("diagnose")
            .arg("--input")
            .arg(&input)
            .arg("--write-report")
            .arg(&saved)
            .args(["--format", "json"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        std::fs::metadata(&saved).unwrap().len() as usize
    };
    // Measure, then fill the remaining room exactly.
    let (full, rest) = (2_085, 0);
    let room = LIMIT - save_from_file(&body(full, rest));
    let (full, rest) = (full + room / 2_003, room % 2_003);
    assert!(rest < 2_048, "{room}");
    let body = body(full, rest);
    assert_eq!(save_from_file(&body), LIMIT);

    let (url, server) = serve(body);
    let saved = dir.path().join("fetched.json");
    let output = bin()
        .env(TOKEN_ENV, CREDENTIAL)
        .args(["diagnose", "--url", &url, "--request-id", "req-1"])
        .arg("--write-report")
        .arg(&saved)
        .args(["--format", "json"])
        .output()
        .unwrap();
    server.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let written = std::fs::read(&saved).unwrap();
    assert!(written.len() <= LIMIT, "{}", written.len());
    assert!(!String::from_utf8_lossy(&written).contains(CREDENTIAL));
    // The saved copy rereads, and gets the offline note when it does.
    let reread = bin()
        .env_remove(TOKEN_ENV)
        .arg("diagnose")
        .arg("--input")
        .arg(&saved)
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert!(reread.status.success(), "{reread:?}");
}

/// Only the note this run's fetch appended can be left out of a saved
/// copy: a fetched note already in a saved report survives a resave.
#[test]
fn resaving_a_fetched_report_keeps_its_fetched_note() {
    let dir = tempfile::tempdir().unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&report()).unwrap();
    value["collection"]["method"] = "live_export".into();
    let (url, server) = serve(value.to_string());
    let first = dir.path().join("first.json");
    let output = bin()
        .args(["diagnose", "--url", &url, "--request-id", "req-1"])
        .arg("--write-report")
        .arg(&first)
        .output()
        .unwrap();
    server.join().unwrap();
    assert!(output.status.success(), "{output:?}");

    // Resave with a credential that occurs in the fetched note.
    let second = dir.path().join("second.json");
    let output = bin()
        .env(TOKEN_ENV, "fetched")
        .arg("diagnose")
        .arg("--input")
        .arg(&first)
        .arg("--write-report")
        .arg(&second)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&second).unwrap()).unwrap();
    assert_eq!(
        saved["collection"]["notes"],
        serde_json::json!([
            "[REDACTED] from the service; the live-export claim was not verified",
            "read from an offline file; the live-export claim was not verified",
        ])
    );
}
