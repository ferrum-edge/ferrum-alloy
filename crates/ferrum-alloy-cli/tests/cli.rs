//! The `ferrum-alloy` binary: exit codes, formats, and safety rules.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferrum-alloy"));
    // Keep the caller's FERRUM_ALLOY_* variables out of the tests.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("FERRUM_ALLOY_") {
            command.env_remove(name);
        }
    }
    command
}

fn run(args: &[&str]) -> Output {
    bin().args(args).output().unwrap()
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture(path: &str) -> String {
    repo()
        .join("contracts/fixtures")
        .join(path)
        .to_string_lossy()
        .into_owned()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

#[test]
fn version_reports_contract_versions() {
    let output = run(&["version", "--format", "json"]);
    assert_eq!(code(&output), 0);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["edge_contract"]["release"], "v1.4.0");
    assert!(
        json["diagnostic_report_schema"]
            .as_str()
            .unwrap()
            .contains("ferrum.diagnostic_report")
    );
}

/// `ferrum.service_manifest` v1 (with `[agents]`) is the shared,
/// implemented contract; current output and new starters say so.
#[test]
fn current_output_does_not_call_the_manifest_proposed() {
    let output = run(&["version", "--format", "json"]);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let schema = json["service_manifest_schema"].as_str().unwrap();
    assert_eq!(schema, "ferrum.service_manifest 1.x");
    let help = run(&["edge", "export", "--help"]);
    assert_eq!(code(&help), 0, "{}", stderr(&help));
    assert!(stdout(&help).contains("ferrum.service_manifest"));
    assert!(!stdout(&help).contains("PROPOSED"), "{}", stdout(&help));

    let dir = tempfile::tempdir().unwrap();
    for (name, with) in [("plain", None), ("tools", Some("openapi"))] {
        let target = dir.path().join(name);
        let mut args = vec![
            "new".to_owned(),
            name.to_owned(),
            "--path".to_owned(),
            target.to_string_lossy().into_owned(),
            "--alloy-path".to_owned(),
            repo()
                .join("crates/ferrum-alloy")
                .to_string_lossy()
                .into_owned(),
        ];
        if let Some(with) = with {
            args.extend(["--with".to_owned(), with.to_owned()]);
        }
        let output = bin().args(&args).output().unwrap();
        assert_eq!(code(&output), 0, "{name}: {}", stderr(&output));
        let manifest = std::fs::read_to_string(target.join("ferrum-service.toml")).unwrap();
        assert!(!manifest.contains("PROPOSED"), "{name}:\n{manifest}");
        assert!(manifest.contains("shared"), "{name}:\n{manifest}");
    }
}

/// `--features full` is the umbrella crate's union of every integration.
#[test]
fn check_accepts_the_full_feature() {
    let output = run(&[
        "check",
        "--no-env",
        "--features",
        "full",
        "--format",
        "json",
    ]);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let human = run(&["check", "--no-env", "--features", "full"]);
    assert_eq!(code(&human), 0, "{}", stderr(&human));
    assert!(
        stdout(&human).contains("features assumed: otel, edge, tls, postgres"),
        "{}",
        stdout(&human)
    );
    assert_eq!(code(&run(&["check", "--no-env", "--features", "fulll"])), 3);

    // `default` is the umbrella crate's default set: no integrations.
    let dir = tempfile::tempdir().unwrap();
    let plain = write(
        dir.path(),
        "plain.toml",
        "[server]\nbind = \"127.0.0.1:8080\"\n",
    );
    let otlp = write(dir.path(), "otlp.toml", "[otlp]\nenabled = true\n");
    let default = |config: &str| {
        code(&run(&[
            "check",
            "--no-env",
            "--config",
            config,
            "--features",
            "default",
        ]))
    };
    assert_eq!(default(&plain), 0);
    assert_eq!(default(&otlp), 3, "OTLP export needs the `otel` feature");
}

#[test]
fn usage_errors_exit_2() {
    assert_eq!(code(&run(&["no-such-command"])), 2);
    assert_eq!(code(&run(&["diagnose"])), 2, "a source is required");
}

/// Text in an argument that would drive a terminal, reorder text, or add a
/// line of its own.
const HOSTILE: &str = "x\u{1b}[31m\u{1b}]0;t\u{7}\r\u{9b}2J\u{202E}\nerror: forged";
/// What stderr shows for [`HOSTILE`].
const HOSTILE_SHOWN: &str = "x?[31m?]0;t?\\r?2J?\\nerror: forged";

/// Usage errors repeat what was typed without its control characters, and
/// keep clap's own colors, text, and exit code.
#[test]
fn usage_errors_do_not_repeat_control_characters() {
    // As on a terminal: clap and its writer strip escapes from a pipe.
    let run = |args: &[&str], color: bool| {
        let (set, removed) = if color {
            ("CLICOLOR_FORCE", "NO_COLOR")
        } else {
            ("NO_COLOR", "CLICOLOR_FORCE")
        };
        bin()
            .args(args)
            .env(set, "1")
            .env_remove(removed)
            .env("TERM", "xterm-256color")
            .output()
            .unwrap()
    };
    let option = format!("--{HOSTILE}");
    let assigned = format!("--timeout-ms={HOSTILE}");
    for args in [
        vec![HOSTILE],
        vec!["edge", HOSTILE],
        vec!["version", HOSTILE],
        vec!["version", &option],
        vec!["version", "--format", HOSTILE],
        vec!["new", "demo", "--with", HOSTILE],
        vec!["diagnose", "--input", "report.json", &assigned],
    ] {
        // The same arguments, already printable, are the expected report.
        let shown: Vec<String> = args
            .iter()
            .map(|arg| arg.replace(HOSTILE, HOSTILE_SHOWN))
            .collect();
        let shown: Vec<&str> = shown.iter().map(String::as_str).collect();
        for color in [true, false] {
            let output = run(&args, color);
            let text = stderr(&output);
            assert_eq!(code(&output), 2, "{args:?}: {text:?}");
            assert_eq!(stdout(&output), "", "{args:?}");
            assert_eq!(text, stderr(&run(&shown, color)), "{args:?}");
            assert!(text.contains(HOSTILE_SHOWN), "{args:?}: {text:?}");
            assert_eq!(text.contains('\u{1b}'), color, "{args:?}: {text:?}");
        }
    }

    // JSON output never held the typed text, and still says the same.
    let hostile = run(&["version", "--format=json", &option], true);
    let plain = run(&["version", "--format=json", "--x"], true);
    assert_eq!(code(&hostile), 2);
    assert_eq!(stdout(&hostile), stdout(&plain));
}

/// Alloy's own messages show a typed path on one line, without its control
/// characters, and keep their exit codes.
#[cfg(unix)]
#[test]
fn messages_do_not_repeat_control_characters_of_a_path() {
    let dir = tempfile::tempdir().unwrap();
    let absent = dir.path().join(HOSTILE);
    let absent = absent.to_str().unwrap();
    let below = format!("{absent}/out.json");
    let document = write(
        dir.path(),
        "openapi.json",
        r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{}}"#,
    );
    let report = fixture("reports/unattributed-interval.json");
    let export = ["openapi", "export", "--input", &document, "--output"];
    for (args, exit) in [
        (vec!["check", "--no-env", "--config", absent], 3),
        (vec!["diagnose", "--input", absent], 3),
        (
            vec!["diagnose", "--input", &report, "--write-report", &below],
            1,
        ),
        (vec!["edge", "export", "--manifest", absent], 3),
        (vec!["openapi", "export", "--project", absent], 3),
        ([&export[..], &[&below]].concat(), 1),
        ([&export[..], &[absent, "--check"]].concat(), 4),
        (vec!["new", "demo", "--alloy-path", absent], 3),
        (vec!["new", "demo", "--path", &below], 1),
        // Written, and named in the confirmation. Last: it creates the file.
        ([&export[..], &[absent]].concat(), 0),
    ] {
        let output = run(&args);
        let text = stderr(&output);
        assert_eq!(code(&output), exit, "{args:?}: {text:?}");
        assert!(text.contains(HOSTILE_SHOWN), "{args:?}: {text:?}");
        assert_eq!(text.lines().count(), 1, "{args:?}: {text:?}");
        let raw = |c: char| c.is_control() && c != '\n' || c == '\u{202E}';
        assert!(!text.contains(raw), "{args:?}: {text:?}");
    }
}

/// Human-readable stdout shows a path given as an argument or read from a
/// file the same way; JSON output keeps it as it is.
#[cfg(unix)]
#[test]
fn stdout_does_not_repeat_control_characters_of_a_path() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
    // The output has `lines` lines, `shown` of which name the path.
    let assert_shown = |output: &Output, shown: usize, lines: usize| {
        let text = stdout(output);
        assert_eq!(code(output), 0, "{text:?} {}", stderr(output));
        assert_eq!(text.matches(HOSTILE_SHOWN).count(), shown, "{text:?}");
        assert_eq!(text.lines().count(), lines, "{text:?}");
        let raw = |c: char| c.is_control() && c != '\n' || c == '\u{202E}';
        assert!(!text.contains(raw), "{text:?}");
    };

    // `check` names the file, and a key file that the file names, which the
    // warning quotes with its own escapes.
    let key = path(&format!("key-{HOSTILE}"));
    std::fs::write(&key, "").unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o666)).unwrap();
    let config = |key: &str| {
        let key = toml::Value::String(key.to_owned());
        format!("[server.tls]\ncert_path = \"cert.pem\"\nkey_path = {key}\n")
    };
    let hostile = write(dir.path(), HOSTILE, &config(&key));
    let plain_key = path("key-plain");
    std::fs::copy(&key, &plain_key).unwrap();
    let plain = write(dir.path(), "plain.toml", &config(&plain_key));
    let check = |config: &str| run(&["check", "--no-env", "--config", config]);
    let lines = stdout(&check(&plain)).lines().count();
    let checked = check(&hostile);
    assert_shown(&checked, 1, lines);
    let quoted = r"key-x\u{1b}[31m";
    assert!(stdout(&checked).contains(quoted), "{}", stdout(&checked));
    let json = run(&["check", "--no-env", "--format=json", "--config", &hostile]);
    let json = json_document(&json);
    assert_eq!(json["sources"]["file"], hostile.as_str());
    let warning = json["warnings"][0].as_str().unwrap();
    assert!(warning.contains(quoted), "{json}");

    // `openapi export --check` names the document it compared.
    let document = r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{}}"#;
    let input = write(dir.path(), "openapi.json", document);
    let output = path(&format!("out-{HOSTILE}"));
    let export = ["openapi", "export", "--input", &input, "--output", &output];
    assert_eq!(code(&run(&export)), 0);
    assert_shown(&run(&[&export[..], &["--check"]].concat()), 1, 1);

    // `new` names the project directory.
    let alloy = repo().join("crates/ferrum-alloy");
    let alloy = alloy.to_str().unwrap();
    let target = path(&format!("new-{HOSTILE}"));
    let new = ["new", "demo", "--alloy-path", alloy, "--path", &target];
    assert_shown(&run(&new), 1, 5);
}

/// A command to copy names the real path, or is left out.
#[cfg(unix)]
#[test]
fn printed_commands_never_name_another_path() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let manifest = write(
        dir.path(),
        "service.toml",
        &std::fs::read_to_string(repo().join("examples/edge-observability/ferrum-service.toml"))
            .unwrap(),
    );
    let cargo = write(dir.path(), "cargo", "#!/bin/sh\nexit 1\n");
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let alloy = repo().join("crates/ferrum-alloy");
    let alloy = alloy.to_str().unwrap();
    for (name, copyable) in [("a b", true), ("a\tb", false), ("a\nb", false)] {
        let target = dir.path().join(name);
        let target = target.to_str().unwrap();
        let yaml = format!("{target}.yaml");
        let new = run(&["new", "demo", "--alloy-path", alloy, "--path", target]);
        let edge = run(&["edge", "export", "--manifest", &manifest, "--output", &yaml]);
        let openapi = bin()
            .args(["openapi", "export", "--project", target])
            .env("CARGO", &cargo)
            .output()
            .unwrap();
        assert_eq!(code(&new), 0, "{}", stderr(&new));
        assert_eq!(code(&edge), 0, "{}", stderr(&edge));
        for (text, command) in [
            (stdout(&new), format!("  cd '{target}'\n")),
            (
                stderr(&edge),
                format!("ferrum-edge validate -m file -c '{yaml}')\n"),
            ),
            (
                stderr(&openapi),
                format!("cargo run --quiet --manifest-path '{target}/Cargo.toml' --bin openapi\n"),
            ),
        ] {
            let (start, _) = command.split_once('\'').unwrap();
            assert_eq!(text.contains(&command), copyable, "{name:?}: {text:?}");
            assert_eq!(text.contains(start), copyable, "{name:?}: {text:?}");
            let reason = "the path has control or other unprintable characters";
            assert_eq!(text.contains(reason), !copyable, "{name:?}: {text:?}");
        }
    }
}

/// Invalid UTF-8 is reported without any typed text, the command's own name
/// included.
#[cfg(unix)]
#[test]
fn invalid_utf8_with_control_characters_is_not_repeated() {
    use std::os::unix::{ffi::OsStrExt as _, process::CommandExt as _};

    let output = bin()
        .arg0("a\n\u{1b}[31mb")
        .arg("new")
        .arg(std::ffi::OsStr::from_bytes(b"x\x1b[31m\n\xff"))
        .env("CLICOLOR_FORCE", "1")
        .output()
        .unwrap();
    assert_eq!(code(&output), 2);
    assert_eq!(
        stderr(&output),
        "error: invalid UTF-8 was detected in one or more arguments; see --help\n"
    );
}

/// How messages show a path does not change what is redacted elsewhere: a
/// credential with a line break is not its escaped spelling.
#[test]
fn json_and_saved_reports_keep_text_that_only_resembles_a_credential() {
    let dir = tempfile::tempdir().unwrap();
    let credential = "a\"\nb";
    let similar = r#"a"\nb"#.repeat(205);
    let report = std::fs::read_to_string(fixture("reports/unattributed-interval.json")).unwrap();
    let mut report: serde_json::Value = serde_json::from_str(&report).unwrap();
    report["collection"]["notes"] = serde_json::json!([similar, format!("x {credential} y")]);
    let input = write(dir.path(), "report.json", &report.to_string());
    let saved = dir.path().join("saved.json");
    let output = bin()
        .args(["diagnose", "--format=json", "--input", &input])
        .arg("--write-report")
        .arg(&saved)
        .env("FERRUM_ALLOY_EDGE_DIAGNOSTICS_TOKEN", credential)
        .output()
        .unwrap();
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let saved = serde_json::from_slice(&std::fs::read(&saved).unwrap()).unwrap();
    for report in [&json_document(&output)["report"], &saved] {
        let notes = &report["collection"]["notes"];
        assert_eq!(notes[0], similar.as_str());
        assert_eq!(notes[1], "x [REDACTED] y");
    }
}

/// The one JSON document on stdout, whatever the exit status.
fn json_document(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("{e}: {:?} {:?}", stdout(output), stderr(output)))
}

/// An unknown feature is a validation failure like any other (#434).
#[test]
fn check_reports_an_unknown_feature_as_json() {
    let args = ["check", "--no-env", "--features", "nope"];
    let output = run(&[&args[..], &["--format", "json"]].concat());
    assert_eq!(code(&output), 3);
    assert_eq!(stderr(&output), "");
    let expected = serde_json::json!({
        "valid": false,
        "errors": ["unknown feature in --features; valid names: otel, edge, tls, \
            postgres, openapi, openapi-ui, jwt, http-client, compression, cors, \
            diagnostics, full, default"],
    });
    assert_eq!(json_document(&output), expected);

    let human = run(&args);
    assert_eq!(code(&human), 3);
    assert_eq!(stdout(&human), "");
    assert_eq!(stderr(&human), "error: unknown feature \"nope\"\n");
}

/// With `--format json` every failing exit prints one JSON document with the
/// reason, keeps its exit code, and still explains itself on stderr (#434).
#[test]
fn json_mode_prints_a_document_on_every_failing_exit() {
    let report = fixture("reports/unattributed-interval.json");
    let unsupported = fixture("reports/unsupported-major.json");
    let trace = fixture("otlp/edge-alloy-trace.jsonl");
    let dir = tempfile::tempdir().unwrap();
    // Several traces, and none chosen.
    let args = ["diagnose", "--format", "json", "--otlp", &trace];
    let output = run(&args);
    assert_eq!(code(&output), 3);
    let reason = stderr(&output);
    let reason = reason.strip_prefix("error: ").unwrap().trim_end();
    let expected = serde_json::json!({ "errors": [reason] });
    assert_eq!(json_document(&output), expected);

    // Where the text on stderr repeats the value given for an option, the
    // document names the option instead.
    const VALUE: &str = "misplaced-credential-value";
    let absent = dir.path().join(VALUE);
    let absent = absent.to_str().unwrap();
    let nowhere = format!("{absent}/out.json");
    let binary = dir.path().join(format!("{VALUE}.bin"));
    std::fs::write(&binary, [0xff]).unwrap();
    let binary = binary.to_str().unwrap();
    let copy = dir.path().join(format!("{VALUE}.json"));
    std::fs::copy(&unsupported, &copy).unwrap();
    let copy = copy.to_str().unwrap();
    let absent_trace = "0123456789abcdef0123456789abcdef";
    let url = ["--request-id", "req-7", "--url", "http://127.0.0.1:9"];
    let missing = std::fs::read(absent).unwrap_err().to_string();
    for (args, exit, option, reason, value) in [
        (vec!["--input", absent], 3, "--input", &*missing, VALUE),
        (vec!["--input", VALUE], 3, "--input", &missing, VALUE),
        (vec!["--otlp", absent], 3, "--otlp", &missing, VALUE),
        (vec!["--otlp", binary], 3, "--otlp", "not UTF-8", VALUE),
        (
            vec!["--input", copy],
            3,
            "--input",
            "unsupported schema_version",
            VALUE,
        ),
        (
            [&url[..], &["--token-file", VALUE]].concat(),
            3,
            "--token-file",
            &missing,
            VALUE,
        ),
        (
            [&url[..], &["--token-file", binary]].concat(),
            3,
            "--token-file",
            "not UTF-8",
            VALUE,
        ),
        (
            vec![
                "--edge-admin-url",
                "https://edge.invalid",
                "--edge-observation",
                VALUE,
            ],
            3,
            "--edge-observation",
            &missing,
            VALUE,
        ),
        (
            vec!["--input", &report, "--write-report", &nowhere],
            1,
            "--write-report",
            "open directory: ",
            VALUE,
        ),
        (
            vec!["--input", &report, "--write-report", "."],
            3,
            "--write-report",
            "names no file",
            ". names",
        ),
        (
            vec!["--otlp", &trace, "--trace-id", absent_trace],
            3,
            "--trace-id",
            "no spans found",
            absent_trace,
        ),
        (
            url.to_vec(),
            1,
            "--url",
            "fetching the report failed: ",
            "127.0.0.1",
        ),
    ] {
        let args = [&["diagnose", "--format=json"][..], &args].concat();
        let output = run(&args);
        assert_eq!(code(&output), exit, "{args:?}: {}", stderr(&output));
        let document = json_document(&output);
        let errors = document["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{args:?}: {document}");
        let error = errors[0].as_str().unwrap();
        let expected = format!("{option}: {reason}");
        assert!(error.starts_with(&expected), "{args:?}: {error}");
        assert!(!stdout(&output).contains(value), "{args:?}: {error}");
        assert!(stderr(&output).contains(value), "{args:?}");
    }

    // Rejected arguments, before or after the subcommand. The document says
    // what is wrong and what is valid, not what was typed.
    for (args, reason) in [
        (
            &["diagnose", "--format", "json"][..],
            "one or more required arguments were not provided: \
             <--input <INPUT>|--otlp <OTLP>|--url <URL>|--edge-observation <EDGE_OBSERVATION>>; \
             see --help",
        ),
        (
            &["check", "--format", "json", "--nope"],
            "unexpected argument found; see --help",
        ),
        (
            &["--nope", "check", "--format=json"],
            "unexpected argument found; see --help",
        ),
        (
            &["--format", "json", "version"],
            "unexpected argument found; see --help",
        ),
        (
            &["version", "--format", "json", "nope"],
            "unexpected argument found; see --help",
        ),
        (
            &["diagnose", "--format", "json", "--timeout-ms", "nope"],
            "invalid value for one of the arguments: --timeout-ms <TIMEOUT_MS>; see --help",
        ),
        (
            &["check", "--format", "nope", "--format", "json"],
            "one of the values isn't valid for an argument: --format <FORMAT>; \
             valid values: human, json; see --help",
        ),
        (
            &["check", "--format", "json", "--format", "json"],
            "an argument cannot be used with one or more of the other specified arguments: \
             --format <FORMAT>; given more than once: --format <FORMAT>; see --help",
        ),
    ] {
        let output = run(args);
        assert_eq!(code(&output), 2, "{args:?}");
        let expected = serde_json::json!({ "errors": [reason] });
        assert_eq!(json_document(&output), expected, "{args:?}");
        assert!(stderr(&output).starts_with("error: "), "{args:?}");
    }

    // Without JSON output, failures leave stdout empty as before.
    for args in [
        &["diagnose", "--input", "no-such-file"][..],
        &["check", "--nope"],
        &["check", "--format", "yaml"],
        &["edge", "export", "--format", "json"],
        &["--nope", "edge", "check", "--format", "json"],
        &["check", "--nope", "--", "--format", "json"],
    ] {
        let output = run(args);
        assert_ne!(code(&output), 0, "{args:?}");
        assert_eq!(stdout(&output), "", "{args:?}");
    }
    // Help is text that was asked for, not a failure.
    let help = run(&["check", "--format", "json", "--help"]);
    assert_eq!(code(&help), 0);
    assert!(stdout(&help).contains("Usage:"));
}

/// A credential given in the wrong place is never repeated in the document,
/// wherever it came from; the text on stderr is unchanged.
#[test]
fn json_errors_never_repeat_rejected_text() {
    const SECRET: &str = "misplaced-credential-value";
    let dir = tempfile::tempdir().unwrap();
    let token = write(dir.path(), "token", SECRET);
    let flag = format!("--{SECRET}");
    let url = [
        "diagnose",
        "--format=json",
        "--url",
        "http://127.0.0.1:9",
        "--request-id",
        "req-7",
        "--token-file",
        &token,
    ];
    for (args, exit) in [
        ([&url[..], &[SECRET]].concat(), 2),
        ([&url[..], &[&flag]].concat(), 2),
        ([&url[..], &["--timeout-ms", SECRET]].concat(), 2),
        (vec!["check", "--format", SECRET, "--format", "json"], 2),
        (vec![SECRET, "check", "--format", "json"], 2),
        (
            vec!["check", "--format=json", "--no-env", "--features", SECRET],
            3,
        ),
    ] {
        let output = run(&args);
        assert_eq!(code(&output), exit, "{args:?}: {}", stderr(&output));
        let document = json_document(&output).to_string();
        assert!(!document.contains(SECRET), "{args:?}: {document}");
        if exit == 2 {
            assert!(stderr(&output).contains(SECRET), "{args:?}");
        }
    }
}

#[test]
fn diagnose_explains_reports_in_both_formats() {
    let human = run(&[
        "diagnose",
        "--input",
        &fixture("reports/unattributed-interval.json"),
    ]);
    assert_eq!(code(&human), 0, "{}", stderr(&human));
    assert!(stdout(&human).contains("Large unattributed interval"));
    assert!(stdout(&human).contains("provenance is unverified"));

    let json = run(&[
        "diagnose",
        "--input",
        &fixture("reports/db-operation-dominates.json"),
        "--format",
        "json",
    ]);
    assert_eq!(code(&json), 0);
    let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(
        value["report"]["findings"][0]["code"],
        "alloy.service.operation_dominates"
    );
}

/// Output without a credential, which skips redaction, is byte for byte the
/// output with one that occurs nowhere, which walks everything. A saved
/// report holds the same data (redaction only changes its key order).
#[test]
fn diagnose_output_is_the_same_with_no_credential_and_an_unrelated_one() {
    let dir = tempfile::tempdir().unwrap();
    let report = fixture("reports/db-operation-dominates.json");
    let trace = fixture("otlp/edge-alloy-trace.jsonl");
    let selected = "4bf92f3577b34da6a3ce929d0e0e4736";
    let sources: [&[&str]; 3] = [
        &["--input", &report],
        &["--otlp", &trace, "--trace-id", selected],
        &["--otlp", &trace, "--list-traces"],
    ];
    for source in sources {
        for format in ["human", "json"] {
            let outputs = [None, Some("an-unrelated-credential")].map(|credential| {
                let saved = dir.path().join("saved.json");
                let mut command = bin();
                if let Some(credential) = credential {
                    command.env("FERRUM_ALLOY_DIAGNOSTICS_TOKEN", credential);
                }
                command.arg("diagnose").args(source);
                command.args(["--format", format, "--write-report"]);
                let output = command.arg(&saved).output().unwrap();
                assert_eq!(code(&output), 0, "{}", stderr(&output));
                // Listing traces writes no report.
                let written = saved.exists().then(|| read_json(&saved));
                let _ = std::fs::remove_file(&saved);
                (output.stdout, output.stderr, written)
            });
            assert_eq!(outputs[0], outputs[1], "{source:?} {format}");
            let listing = source.contains(&"--list-traces");
            assert_eq!(outputs[0].2.is_none(), listing, "{source:?}");
        }
    }
}

#[test]
fn diagnose_downgrades_forged_trust_claims() {
    let output = run(&[
        "diagnose",
        "--input",
        &fixture("reports/forged-verified-claim.json"),
        "--format",
        "json",
    ]);
    assert_eq!(code(&output), 0);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["claimed_verification"], "verified");
    assert_eq!(value["report"]["collection"]["verification"], "unverified");
    assert_eq!(value["report"]["findings"][0]["confidence"], "likely");
}

#[test]
fn diagnose_rejects_invalid_reports_with_exit_3() {
    let output = run(&[
        "diagnose",
        "--input",
        &fixture("reports/unsupported-major.json"),
    ]);
    assert_eq!(code(&output), 3);
    assert!(stderr(&output).contains("schema_version"));
    let dir = tempfile::tempdir().unwrap();
    let garbage = dir.path().join("garbage.json");
    std::fs::write(&garbage, "{").unwrap();
    assert_eq!(
        code(&run(&["diagnose", "--input", garbage.to_str().unwrap()])),
        3
    );
}

#[test]
fn diagnose_sanitizes_errors_from_hostile_report_keys_in_both_formats() {
    let dir = tempfile::tempdir().unwrap();
    let key = "\\u001b[2J";
    let report = format!(
        "{{\"schema\":\"ferrum.diagnostic_report\",\"schema_version\":\"1.0\",\"{key}\":\"{}\"}}",
        "x".repeat(2_049)
    );
    let path = write(dir.path(), "hostile-report.json", &report);

    for format in ["human", "json"] {
        let output = run(&["diagnose", "--input", &path, "--format", format]);
        assert_eq!(code(&output), 3);
        let error = stderr(&output);
        assert!(!error.contains('\u{1b}'));
        // The parser escapes control characters in key paths (`\u{1b}`), so the
        // CLI never sees a raw ESC; JSON output may escape the backslash again.
        assert!(error.contains("u{1b}[2J"), "{error}");
    }
}

#[test]
fn diagnose_reads_otlp_exports() {
    let path = fixture("otlp/edge-alloy-trace.jsonl");
    let list = run(&["diagnose", "--otlp", &path, "--list-traces"]);
    assert_eq!(code(&list), 0);
    assert_eq!(stdout(&list).lines().count(), 2);
    let ambiguous = run(&["diagnose", "--otlp", &path]);
    assert_eq!(code(&ambiguous), 3);
    let dir = tempfile::tempdir().unwrap();
    let written = dir.path().join("report.json");
    let output = run(&[
        "diagnose",
        "--otlp",
        &path,
        "--trace-id",
        "4bf92f3577b34da6a3ce929d0e0e4736",
        "--write-report",
        written.to_str().unwrap(),
    ]);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert!(stdout(&output).contains("alloy.gateway.unattributed_interval"));
    // The written report is itself a valid input.
    let again = run(&["diagnose", "--input", written.to_str().unwrap()]);
    assert_eq!(code(&again), 0, "{}", stderr(&again));
}

#[test]
fn diagnose_otlp_bounds_do_not_disclose_credential_fragments() {
    let token = "Q7w8E9r0T1y2U3i4O5p6A7s8D9f0G1h2";
    for prefix in ["x".repeat(500), "界".repeat(166)] {
        let value = format!("{prefix}{token}tail");
        let document = serde_json::json!({ "resourceSpans": [{
            "resource": { "attributes": [{ "key": "service.name", "value": { "stringValue": "ordinary-service" } }] },
            "scopeSpans": [{
                "scope": { "name": "ferrum-alloy-telemetry" },
                "spans": [{
                    "traceId": "4bf92f3577b34da6a3ce929d0e0e4736",
                    "spanId": "1111111111111111",
                    "name": "server",
                    "kind": 2,
                    "startTimeUnixNano": "1000000000",
                    "endTimeUnixNano": "1001000000",
                    "attributes": [
                        { "key": "alloy.request_id", "value": { "stringValue": value } },
                        { "key": "http.route", "value": { "stringValue": value } },
                        { "key": "alloy.server.time_to_headers_ms", "value": { "doubleValue": 1.0 } }
                    ]
                }, {
                    "traceId": "4bf92f3577b34da6a3ce929d0e0e4736",
                    "spanId": "2222222222222222",
                    "parentSpanId": "1111111111111111",
                    "name": value,
                    "kind": 1,
                    "startTimeUnixNano": "1000000000",
                    "endTimeUnixNano": "1001000000",
                    "attributes": [{ "key": "alloy.operation.duration_ms", "value": { "doubleValue": 1.0 } }]
                }]
            }]
        }] });
        for credential_env in [
            "FERRUM_ALLOY_DIAGNOSTICS_TOKEN",
            "FERRUM_ALLOY_EDGE_DIAGNOSTICS_TOKEN",
        ] {
            for format in ["human", "json"] {
                // Plain and JSON-escaped (`\uXXXX`) spellings decode to the same
                // credential; neither may leak a fragment.
                for escaped in [false, true] {
                    let raw = document.to_string();
                    let raw = if escaped {
                        let escaped_token: String = token
                            .chars()
                            .map(|c| format!("\\u{:04x}", c as u32))
                            .collect();
                        raw.replace(token, &escaped_token)
                    } else {
                        raw
                    };
                    let dir = tempfile::tempdir().unwrap();
                    let input = write(dir.path(), "otlp.json", &raw);
                    let saved = dir.path().join("report.json");
                    let output = bin()
                        .env(credential_env, token)
                        .args([
                            "diagnose",
                            "--otlp",
                            &input,
                            "--format",
                            format,
                            "--write-report",
                        ])
                        .arg(&saved)
                        .output()
                        .unwrap();
                    assert_eq!(code(&output), 0, "{}", stderr(&output));
                    let text = format!("{}{}", stdout(&output), stderr(&output));
                    assert!(!text.contains(&token[..8]), "{text}");
                    let written = std::fs::read_to_string(&saved).unwrap();
                    assert!(!written.contains(&token[..8]), "{written}");
                    assert!(written.contains("ordinary-service"));
                    let report = read_json(&saved);
                    assert!(
                        report["subject"]["request_id"]
                            .as_str()
                            .unwrap()
                            .starts_with("digest:")
                    );
                    assert!(report["observations"].as_array().unwrap().iter().any(|o| {
                        o["attributes"]["operation.name"]
                            .as_str()
                            .is_some_and(|name| name.starts_with("digest:"))
                    }));
                }
            }
        }
    }
}

#[test]
fn diagnose_writes_reports_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let path = fixture("otlp/edge-alloy-trace.jsonl");
    let target = dir.path().join("report.json");
    let args = [
        "diagnose",
        "--otlp",
        &path,
        "--trace-id",
        "4bf92f3577b34da6a3ce929d0e0e4736",
        "--write-report",
        target.to_str().unwrap(),
    ];
    let entries = || -> Vec<std::ffi::OsString> {
        std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect()
    };
    // A directory cannot be replaced by the report. The failed rename leaves
    // the temporary entry alone because its identity may have changed.
    std::fs::create_dir(&target).unwrap();
    let output = run(&args);
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    assert!(target.is_dir());
    let failed_entries = entries();
    assert_eq!(failed_entries.len(), 2);
    let temporary = failed_entries
        .iter()
        .find(|name| *name != "report.json")
        .unwrap();
    let expected = std::fs::read(dir.path().join(temporary)).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&expected).unwrap();
    assert!(report.is_object());

    std::fs::remove_dir(&target).unwrap();
    let output = run(&args);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert!(target.is_file());
    assert_eq!(entries().len(), 2);
    assert_eq!(std::fs::read(dir.path().join(temporary)).unwrap(), expected);
}

#[cfg(unix)]
#[test]
fn diagnose_keeps_reports_private_and_preserves_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = fixture("otlp/edge-alloy-trace.jsonl");
    let target = dir.path().join("report.json");
    let args = [
        "diagnose",
        "--otlp",
        &path,
        "--trace-id",
        "4bf92f3577b34da6a3ce929d0e0e4736",
        "--write-report",
        target.to_str().unwrap(),
    ];

    let output = run(&args);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert_eq!(
        target.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );

    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
    let output = run(&args);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert_eq!(
        target.metadata().unwrap().permissions().mode() & 0o777,
        0o640
    );

    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o4640)).unwrap();
    assert_eq!(
        target.metadata().unwrap().permissions().mode() & 0o7777,
        0o4640
    );
    let output = run(&args);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert_eq!(
        target.metadata().unwrap().permissions().mode() & 0o7777,
        0o640
    );
}

#[cfg(unix)]
#[test]
fn diagnose_replaces_symlinks_without_preserving_target_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = tempfile::tempdir().unwrap();
    let path = fixture("otlp/edge-alloy-trace.jsonl");
    let regular_target = dir.path().join("regular-target.json");
    let regular_link = dir.path().join("regular-link.json");
    let directory_target = dir.path().join("directory-target");
    let directory_link = dir.path().join("directory-link.json");

    std::fs::write(&regular_target, b"keep this content").unwrap();
    std::fs::set_permissions(&regular_target, std::fs::Permissions::from_mode(0o644)).unwrap();
    symlink(&regular_target, &regular_link).unwrap();
    std::fs::create_dir(&directory_target).unwrap();
    symlink(&directory_target, &directory_link).unwrap();

    let run_report = |target: &Path| {
        run(&[
            "diagnose",
            "--otlp",
            &path,
            "--trace-id",
            "4bf92f3577b34da6a3ce929d0e0e4736",
            "--write-report",
            target.to_str().unwrap(),
        ])
    };

    let output = run_report(&regular_link);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let metadata = std::fs::symlink_metadata(&regular_link).unwrap();
    assert!(metadata.file_type().is_file());
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    assert_eq!(
        std::fs::read(&regular_target).unwrap(),
        b"keep this content"
    );
    assert_eq!(
        regular_target.metadata().unwrap().permissions().mode() & 0o777,
        0o644
    );

    let output = run_report(&directory_link);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let metadata = std::fs::symlink_metadata(&directory_link).unwrap();
    assert!(metadata.file_type().is_file());
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    assert!(directory_target.is_dir());
    assert_eq!(std::fs::read_dir(&directory_target).unwrap().count(), 0);
}

/// One trace of `count` Alloy SERVER spans, five observations each.
fn many_server_spans(count: u64) -> String {
    let attributes: Vec<serde_json::Value> = [
        ("alloy.server.time_to_headers_ms", 100.0),
        ("alloy.server.body_duration_ms", 100.0),
        ("alloy.server.duration_ms", 200.0),
        ("alloy.admission.wait_ms", 0.0),
    ]
    .iter()
    .map(|(key, value)| serde_json::json!({ "key": key, "value": { "doubleValue": value } }))
    .collect();
    let spans: Vec<serde_json::Value> = (1..=count)
        .map(|i| {
            let start = 1_790_000_000_000_000_000u64 + i * 1_000_000;
            serde_json::json!({
                "traceId": "3c4d5e6f708192a3b4c5d6e7f8091a2b",
                "spanId": format!("{i:016x}"),
                "kind": 2,
                "startTimeUnixNano": start.to_string(),
                "endTimeUnixNano": (start + 200_000_000).to_string(),
                "attributes": attributes,
            })
        })
        .collect();
    serde_json::json!({
        "resourceSpans": [{
            "resource": {
                "attributes": [{
                    "key": "service.name",
                    "value": { "stringValue": "orders-api" },
                }],
            },
            "scopeSpans": [{ "scope": { "name": "ferrum-alloy-telemetry" }, "spans": spans }],
        }],
    })
    .to_string()
}

#[test]
fn diagnose_refuses_otlp_reports_that_input_could_not_read_back() {
    // Within the OTLP input bounds, but 5,005 observations are more than a
    // report may hold.
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "traces.jsonl", &many_server_spans(1_001));
    let written = dir.path().join("report.json");
    let output = run(&[
        "diagnose",
        "--otlp",
        &path,
        "--write-report",
        written.to_str().unwrap(),
    ]);
    assert_eq!(code(&output), 3, "{}", stderr(&output));
    assert!(
        stderr(&output).contains("more than 5000 observations"),
        "{}",
        stderr(&output)
    );
    assert!(!written.exists(), "no report is written");
}

/// Devices and FIFOs report a length of `0`; reading one would never end.
#[cfg(unix)]
#[test]
fn diagnose_refuses_special_files_with_exit_3() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("report.fifo");
    let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success());
    for path in ["/dev/zero", fifo.to_str().unwrap()] {
        for flag in ["--input", "--otlp"] {
            let output = run(&["diagnose", flag, path]);
            assert_eq!(code(&output), 3, "{flag} {path}: {}", stderr(&output));
            assert!(stderr(&output).contains("is not a regular file"));
        }
        let args = [
            "diagnose",
            "--url",
            "http://127.0.0.1:9/",
            "--request-id",
            "req-7",
            "--token-file",
            path,
        ];
        let output = bin().env_remove(TOKEN_ENV).args(args).output().unwrap();
        assert_eq!(code(&output), 3, "token {path}: {}", stderr(&output));
        assert!(stderr(&output).contains("is not a regular file"));
    }
}

/// The credential variable of `diagnose --url`.
const TOKEN_ENV: &str = "FERRUM_ALLOY_DIAGNOSTICS_TOKEN";

/// A live report as a service serves it, with a forged `verified` claim
/// and a request id carrying a terminal escape sequence and a bidirectional
/// override.
fn live_report() -> String {
    serde_json::json!({
        "schema": "ferrum.diagnostic_report",
        "schema_version": "1.0",
        "collection": {
            "collector": { "kind": "alloy", "name": "ferrum-alloy" },
            "method": "live_export",
            "verification": "verified"
        },
        "subject": { "request_id": "req-7\u{1b}[2J\u{202E}", "service": "orders" },
        "observations": [{
            "id": "alloy:00f067aa0ba902b7:time_to_headers",
            "producer": { "kind": "alloy", "name": "ferrum-alloy-telemetry" },
            "kind": "measurement",
            "name": "alloy.server.time_to_headers",
            "availability": "measured",
            "value": 12.5,
            "unit": "ms",
            "clock": "monotonic_local",
            "scope": { "leg": "service", "service": "orders" },
            "span": {
                "trace_id": "4bf92f3577b34da6a3ce929d0e0e4736",
                "span_id": "00f067aa0ba902b7"
            },
            "trust": "verified"
        }]
    })
    .to_string()
}

/// Answers one HTTP/1.1 request on a loopback port with `status` and
/// `body`. The handle yields the request head it received, and fails when
/// no request arrives within 20 seconds.
fn serve_once(status: &'static str, body: String) -> (u16, std::thread::JoinHandle<String>) {
    use std::io::{ErrorKind, Read as _, Write as _};
    use std::time::{Duration, Instant};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("no request arrived: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
            head.push(byte[0]);
        }
        let length = body.len();
        let response = format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
        );
        stream.write_all(response.as_bytes()).unwrap();
        String::from_utf8_lossy(&head).into_owned()
    });
    (port, handle)
}

#[test]
fn diagnose_url_fetches_a_live_report_with_the_credential_from_the_environment() {
    let (port, server) = serve_once("200 OK", live_report());
    let url = format!("http://127.0.0.1:{port}");
    let args = [
        "diagnose",
        "--url",
        &url,
        "--request-id",
        "req-7",
        "--format",
        "json",
    ];
    let output = bin()
        .env(TOKEN_ENV, "live-secret-credential")
        .args(args)
        .output()
        .unwrap();
    let head = server.join().unwrap();
    assert_eq!(code(&output), 0, "{}", stderr(&output));

    let expected = "GET /diagnostics/v1/requests/req-7 HTTP/1.1";
    assert_eq!(head.lines().next(), Some(expected));
    let head = head.to_ascii_lowercase();
    assert!(head.contains("authorization: bearer live-secret-credential"));

    let text = format!("{}{}", stdout(&output), stderr(&output));
    assert!(!text.contains("live-secret-credential"), "{text}");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["claimed_verification"], "verified");
    let collection = &value["report"]["collection"];
    assert_eq!(collection["verification"], "unverified");
    assert_eq!(collection["method"], "live_export");
    // The provenance note says the report was fetched, not read from a file.
    assert_eq!(
        collection["notes"],
        serde_json::json!(["fetched from the service; the live-export claim was not verified"])
    );
    for finding in value["report"]["findings"].as_array().into_iter().flatten() {
        assert_ne!(finding["confidence"], "confirmed", "{finding}");
    }
}

#[test]
fn diagnose_url_reads_a_token_file_and_keeps_escapes_off_the_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let token = write(dir.path(), "token", "file-secret-credential\n");
    let (port, server) = serve_once("200 OK", live_report());
    let url = format!("http://127.0.0.1:{port}/");
    let args = [
        "diagnose",
        "--url",
        &url,
        "--request-id",
        "req-7",
        "--token-file",
        &token,
    ];
    let output = bin().env_remove(TOKEN_ENV).args(args).output().unwrap();
    let head = server.join().unwrap().to_ascii_lowercase();
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert!(head.contains("authorization: bearer file-secret-credential"));
    let text = stdout(&output);
    assert!(text.contains("provenance is unverified"), "{text}");
    assert!(!text.contains('\u{1b}'), "{text:?}");
    assert!(!text.contains('\u{202E}'), "{text:?}");
    assert!(!text.contains("file-secret-credential"));
}

/// A token or secret file others could replace (writable by its group or
/// everyone) is still used, with a warning; the credential is never quoted.
#[cfg(unix)]
#[test]
fn secret_files_others_could_replace_are_warned_about() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let token = write(dir.path(), "token", "file-secret-credential-0123456789\n");
    let writable = |mode: u32| {
        std::fs::set_permissions(&token, std::fs::Permissions::from_mode(mode)).unwrap();
    };

    // `check` with a `_FILE` secret, in JSON and human output.
    let check = |format: &str| {
        bin()
            .env("FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE", &token)
            .args(["check", "--features", "default", "--format", format])
            .output()
            .unwrap()
    };
    writable(0o600);
    let output = check("json");
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let quiet = value["warnings"].as_array().unwrap().iter().all(|warning| {
        !warning
            .as_str()
            .unwrap()
            .contains("FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE")
    });
    assert!(quiet, "{value:#}");
    writable(0o666);
    let output = check("json");
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["valid"], true);
    let warned = value["warnings"].as_array().unwrap().iter().any(|warning| {
        let warning = warning.as_str().unwrap();
        warning.starts_with("FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE: secret file ")
            && warning.contains("writable by its group or by everyone (mode 666)")
    });
    assert!(warned, "{value:#}");
    let human = check("human");
    assert_eq!(code(&human), 0, "{}", stderr(&human));
    let text = stdout(&human);
    assert!(
        text.contains("warning: FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE: secret file "),
        "{text}"
    );
    assert!(!text.contains("file-secret-credential"), "{text}");

    // A TLS private key, inspected by path offline.
    let key = write(dir.path(), "server.key", "not read by check");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o620)).unwrap();
    let toml = format!("[server.tls]\ncert_path = \"cert.pem\"\nkey_path = {key:?}\n");
    let config_path = write(dir.path(), "tls.toml", &toml);
    let output = run(&[
        "check",
        "--no-env",
        "--config",
        &config_path,
        "--features",
        "tls",
        "--format",
        "json",
    ]);
    assert_eq!(code(&output), 0, "{}", stdout(&output));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let warned = value["warnings"].as_array().unwrap().iter().any(|warning| {
        let warning = warning.as_str().unwrap();
        warning.starts_with("server.tls.key_path: secret file ") && warning.contains("(mode 620)")
    });
    assert!(warned, "{value:#}");

    // `diagnose --token-file`, from a path that itself names the credential:
    // the warning is redacted like every other output.
    let nested = dir.path().join("file-secret-credential-0123456789");
    std::fs::create_dir(&nested).unwrap();
    let reflected = write(&nested, "token", "file-secret-credential-0123456789\n");
    std::fs::set_permissions(&reflected, std::fs::Permissions::from_mode(0o666)).unwrap();
    let (port, server) = serve_once("200 OK", live_report());
    let url = format!("http://127.0.0.1:{port}/");
    let args = [
        "diagnose",
        "--url",
        &url,
        "--request-id",
        "req-7",
        "--token-file",
        &reflected,
    ];
    let output = bin().env_remove(TOKEN_ENV).args(args).output().unwrap();
    server.join().unwrap();
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let error = stderr(&output);
    assert!(error.contains("warning: secret file "), "{error}");
    assert!(error.contains("(mode 666)"), "{error}");
    assert!(error.contains("[REDACTED]"), "{error}");
    assert!(!error.contains("file-secret-credential"), "{error}");

    // `check` (human and JSON with `--show-effective`) also redacts a secret
    // reflected in its own `_FILE` path.
    for format in ["human", "json"] {
        let output = bin()
            .env("FERRUM_ALLOY_MANAGEMENT_TOKEN_FILE", &reflected)
            .args([
                "check",
                "--features",
                "default",
                "--format",
                format,
                "--show-effective",
            ])
            .output()
            .unwrap();
        assert_eq!(code(&output), 0, "{}", stderr(&output));
        let text = stdout(&output);
        assert!(text.contains("[REDACTED]"), "{format}: {text}");
        assert!(
            !text.contains("file-secret-credential"),
            "{format} leaked secret via path: {text}"
        );
    }
}

#[test]
fn diagnose_url_reports_a_refusal_without_details() {
    let problem = r#"{"title":"Not found","status":404}"#;
    let (port, server) = serve_once("404 Not Found", problem.to_owned());
    let url = format!("http://127.0.0.1:{port}");
    let args = ["diagnose", "--url", &url, "--request-id", "req-7"];
    let output = bin()
        .env(TOKEN_ENV, "a-credential")
        .args(args)
        .output()
        .unwrap();
    server.join().unwrap();
    assert_eq!(code(&output), 1);
    let error = stderr(&output);
    assert!(error.contains("no report"), "{error}");
}

/// Serves one TLS handshake on a local port with `chain` and `key`, and
/// returns the `https://` URL and the server thread. The client is expected
/// to reject the certificate, so no request arrives.
fn serve_tls_once(
    chain: Vec<rustls::pki_types::CertificateDer<'static>>,
    key: &rcgen::KeyPair,
) -> (String, std::thread::JoinHandle<()>) {
    use std::io::{ErrorKind, Read as _};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use rustls::pki_types::PrivatePkcs8KeyDer;

    // rustls deprecated the ring provider (no post-quantum key exchange);
    // the crypto stack stays on ring, see deny.toml.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, PrivatePkcs8KeyDer::from(key.serialize_der()).into())
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(20);
        let socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("no TLS connection arrived: {e}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let connection = rustls::ServerConnection::new(Arc::new(config)).unwrap();
        let mut stream = rustls::StreamOwned::new(connection, socket);
        let mut byte = [0; 1];
        assert!(!matches!(stream.read(&mut byte), Ok(1)));
    });
    (url, server)
}

#[test]
fn diagnose_url_names_an_untrusted_certificate_as_the_cause() {
    use rcgen::{CertificateParams, KeyPair};

    // A certificate no platform trust store holds, as from a private CA.
    let key = KeyPair::generate().unwrap();
    let params = CertificateParams::new(vec!["127.0.0.1".into()]).unwrap();
    let certificate = params.self_signed(&key).unwrap();
    let (url, server) = serve_tls_once(vec![certificate.der().clone()], &key);
    let args = ["diagnose", "--url", &url, "--request-id", "req-7"];
    let output = bin()
        .env(TOKEN_ENV, "a-credential")
        .args(args)
        .output()
        .unwrap();
    server.join().unwrap();
    assert_eq!(code(&output), 1);
    let error = stderr(&output);
    assert!(error.contains("fetching the report failed"), "{error}");
    // reqwest's own message names only the URL; the cause says why.
    assert!(error.contains("invalid peer certificate"), "{error}");
    assert!(!error.contains("a-credential"), "{error}");
}

/// A private CA and a leaf for 127.0.0.1 it issued, each with its own
/// name, as a real private CA would issue them.
fn private_ca_leaf() -> (rcgen::Certificate, rcgen::Certificate, rcgen::KeyPair) {
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, KeyPair};

    let ca_key = KeyPair::generate().unwrap();
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params
        .distinguished_name
        .push(DnType::CommonName, "Alloy test private root");
    let ca = ca_params.self_signed(&ca_key).unwrap();
    let issuer = rcgen::Issuer::new(ca_params, ca_key);
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(vec!["127.0.0.1".into()]).unwrap();
    params
        .distinguished_name
        .push(DnType::CommonName, "Alloy test service");
    params.use_authority_key_identifier_extension = true;
    let leaf = params.signed_by(&key, &issuer).unwrap();
    (ca, leaf, key)
}

/// Runs `diagnose --url` against a server sending `chain`, and returns its
/// standard error after checking it failed.
fn diagnose_against(
    chain: Vec<rustls::pki_types::CertificateDer<'static>>,
    key: &rcgen::KeyPair,
) -> String {
    let (url, server) = serve_tls_once(chain, key);
    let output = bin()
        .env(TOKEN_ENV, "a-credential")
        .args(["diagnose", "--url", &url, "--request-id", "req-7"])
        .output()
        .unwrap();
    server.join().unwrap();
    assert_eq!(code(&output), 1);
    stderr(&output)
}

#[test]
fn diagnose_url_says_a_private_root_the_server_sends_is_not_trusted() {
    // The server sends its leaf and the private root that issued it, which
    // no platform trust store holds. macOS reports this differently from a
    // leaf alone (`errSecNotTrusted` instead of a chain failure); every
    // platform must say the certificate is not trusted.
    let (ca, leaf, key) = private_ca_leaf();
    let error = diagnose_against(vec![leaf.der().clone(), ca.der().clone()], &key);
    assert!(error.contains("invalid peer certificate"), "{error}");
    assert!(error.contains("not trusted"), "{error}");
    if cfg!(target_os = "macos") {
        assert!(error.contains("NotTrusted"), "{error}");
    }
    if cfg!(target_os = "linux") {
        assert!(error.contains("UnknownIssuer"), "{error}");
    }
}

#[test]
fn diagnose_url_says_a_private_leaf_sent_without_its_issuer_is_not_trusted() {
    // The server sends only a leaf from a private CA: no platform can find
    // its issuer (Windows reports `CERT_E_CHAINING` for this).
    let (_ca, leaf, key) = private_ca_leaf();
    let error = diagnose_against(vec![leaf.der().clone()], &key);
    assert!(error.contains("invalid peer certificate"), "{error}");
    assert!(error.contains("not trusted"), "{error}");
    assert!(!error.contains("withheld"), "{error}");
}

#[test]
fn diagnose_url_never_prints_text_from_the_peer_certificate() {
    use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair, SanType};

    // A CA the client is told to trust (honored where the platform verifier
    // reads `SSL_CERT_FILE`, as on Linux), and a leaf for another name whose
    // URI subject alternative name carries a credential and a line feed.
    // Name verification fails, and webpki's message lists the leaf's names.
    let ca_key = KeyPair::generate().unwrap();
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca = ca_params.self_signed(&ca_key).unwrap();
    let issuer = rcgen::Issuer::new(ca_params, ca_key);
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(vec!["other.test".into()]).unwrap();
    params.subject_alt_names.push(SanType::URI(
        "https://user:PEER-SECRET@example.test/\nerror: forged line"
            .try_into()
            .unwrap(),
    ));
    let leaf = params.signed_by(&key, &issuer).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let ca_file = dir.path().join("ca.pem");
    std::fs::write(&ca_file, ca.pem()).unwrap();

    let (url, server) = serve_tls_once(vec![leaf.der().clone(), ca.der().clone()], &key);
    let output = bin()
        .env(TOKEN_ENV, "a-credential")
        .env("SSL_CERT_FILE", &ca_file)
        .args(["diagnose", "--url", &url, "--request-id", "req-7"])
        .output()
        .unwrap();
    server.join().unwrap();
    assert_eq!(code(&output), 1);
    let error = stderr(&output);
    assert!(error.contains("invalid peer certificate"), "{error}");
    if cfg!(target_os = "linux") {
        assert!(error.contains("NotValidForName"), "{error}");
    }
    assert!(!error.contains("PEER-SECRET"), "{error}");
    assert!(!error.contains("forged"), "{error}");
    assert_eq!(error.trim_end().lines().count(), 1, "{error}");
}

#[test]
fn diagnose_url_never_takes_a_credential_from_arguments() {
    let url = "http://127.0.0.1:9";
    for flag in [["--token", "argv-secret"], ["--bearer", "argv-secret"]] {
        let mut args = vec!["diagnose", "--url", url, "--request-id", "req-7"];
        args.extend(flag);
        let output = bin().env_remove(TOKEN_ENV).args(&args).output().unwrap();
        assert_eq!(code(&output), 2, "{}", stderr(&output));
    }
    let output = run(&[
        "diagnose",
        "--url",
        url,
        "--request-id",
        "req-7",
        "--token=argv-secret",
    ]);
    assert_eq!(code(&output), 2);
    // Credentials in the URL are refused, and never repeated.
    let output = run(&[
        "diagnose",
        "--url",
        "http://user:argv-secret@127.0.0.1:9",
        "--request-id",
        "req-7",
    ]);
    assert_eq!(code(&output), 3);
    let error = stderr(&output);
    assert!(!error.contains("argv-secret"), "{error}");
}

#[test]
fn diagnose_url_sends_credentials_over_plain_http_only_to_loopback() {
    let args = [
        "diagnose",
        "--url",
        "http://192.0.2.1:9090",
        "--request-id",
        "req-7",
    ];
    let output = bin()
        .env(TOKEN_ENV, "a-credential")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(code(&output), 3);
    let error = stderr(&output);
    assert!(error.contains("loopback"), "{error}");
}

fn write(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn check_validates_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let valid = write(
        dir.path(),
        "ok.toml",
        "[server]\nbind = \"127.0.0.1:8080\"\n",
    );
    let output = run(&["check", "--config", &valid]);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert!(stdout(&output).contains("configuration is valid"));
    assert!(stdout(&output).contains("live probes"));

    let exposed = write(
        dir.path(),
        "exposed.toml",
        "[management]\nbind = \"0.0.0.0:9090\"\n",
    );
    let output = run(&["check", "--config", &exposed]);
    assert_eq!(code(&output), 3);
    assert!(stdout(&output).contains("management.token"));

    let typo = write(dir.path(), "typo.toml", "[server]\nbnd = 1\n");
    assert_eq!(code(&run(&["check", "--config", &typo])), 3);

    let otlp = write(dir.path(), "otlp.toml", "[otlp]\nenabled = true\n");
    assert_eq!(
        code(&run(&["check", "--config", &otlp])),
        0,
        "all features assumed by default"
    );
    assert_eq!(
        code(&run(&["check", "--config", &otlp, "--features", "tls"])),
        3
    );
}

#[test]
fn check_refuses_edge_settings_without_the_edge_feature() {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in [
        (
            "identity.toml",
            "[trust]\nidentities = [\"spiffe://ferrum.test/ns/edge/sa/gateway\"]\n[edge]\naccept_consumer_identity = true\n",
        ),
        (
            "proxies.toml",
            "[edge]\ntrusted_proxies = [\"10.0.0.0/8\"]\n",
        ),
    ] {
        let path = write(dir.path(), name, text);
        let output = run(&["check", "--config", &path, "--features", "tls"]);
        assert_eq!(code(&output), 3, "{name}: {}", stdout(&output));
        assert!(
            stdout(&output).contains("requires the `edge` feature"),
            "{name}: {}",
            stdout(&output)
        );
        let output = run(&["check", "--config", &path, "--format", "json"]);
        assert_eq!(code(&output), 0, "{name}: {}", stdout(&output));
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let edge = json["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "edge-integration")
            .unwrap_or_else(|| panic!("{name}: {json}"));
        assert_eq!(edge["enabled"], true, "{name}: {json}");
    }
}

/// Management TLS and its client verification are reported apart from the
/// application listener's.
#[test]
fn check_reports_management_tls_capabilities() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        dir.path(),
        "management-tls.toml",
        "[management.tls]\ncert_path = \"cert.pem\"\nkey_path = \"key.pem\"\nclient_ca_path = \"ca.pem\"\nclient_auth = \"required\"\n",
    );
    let output = run(&[
        "check",
        "--no-env",
        "--config",
        &path,
        "--features",
        "tls",
        "--format",
        "json",
    ]);
    assert_eq!(code(&output), 0, "{}", stdout(&output));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let enabled = |name: &str| {
        json["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("{name}: {json}"))["enabled"]
            .clone()
    };
    assert_eq!(enabled("management-tls"), true, "{json}");
    assert_eq!(enabled("management-mtls"), true, "{json}");
    assert_eq!(enabled("tls"), false, "the application listener: {json}");
    assert_eq!(enabled("mtls-client-verification"), false, "{json}");
}

#[test]
fn check_refuses_cors_entries_startup_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let base = "[cors]\nenabled = true\n";
    let valid = write(
        dir.path(),
        "cors.toml",
        &format!(
            "{base}allowed_origins = [\"https://app.example\"]\nallowed_methods = [\"GET\"]\nallowed_headers = [\"content-type\"]\n"
        ),
    );
    let output = run(&["check", "--config", &valid]);
    assert_eq!(code(&output), 0, "{}", stdout(&output));
    for (name, entries, expect) in [
        (
            "origin.toml",
            "allowed_origins = [\"*\", \"bad\\norigin\"]\n",
            "cors.allowed_origins[1] is not a valid header value",
        ),
        (
            "method.toml",
            "allowed_origins = [\"*\"]\nallowed_methods = [\"GE T\"]\n",
            "cors.allowed_methods[0] is not a valid HTTP method",
        ),
        (
            "header.toml",
            "allowed_origins = [\"*\"]\nallowed_headers = [\"bad header\"]\n",
            "cors.allowed_headers[0] is not a valid header name",
        ),
    ] {
        let path = write(dir.path(), name, &format!("{base}{entries}"));
        let output = run(&["check", "--config", &path]);
        assert_eq!(code(&output), 3, "{name}: {}", stdout(&output));
        assert!(
            stdout(&output).contains(expect),
            "{name}: {}",
            stdout(&output)
        );
    }
    let leaky = write(
        dir.path(),
        "leaky.toml",
        &format!(
            "{base}allowed_origins = [\"*\", \"https://user:EXAMPLE-PASSWORD@app.example\\n\"]\n"
        ),
    );
    for format in ["human", "json"] {
        let output = run(&["check", "--config", &leaky, "--format", format]);
        assert_eq!(code(&output), 3, "{format}: {}", stdout(&output));
        assert!(
            !stdout(&output).contains("EXAMPLE-PASSWORD")
                && !stderr(&output).contains("EXAMPLE-PASSWORD"),
            "{format}: {}",
            stdout(&output)
        );
    }
}

/// `check` refuses the request id headers and log filters startup refuses,
/// with exit 3 and the key named (#392).
#[test]
fn check_refuses_request_id_headers_and_log_filters_startup_refuses() {
    let dir = tempfile::tempdir().unwrap();
    for (name, text, expect) in [
        (
            "reserved-header.toml",
            "[telemetry.request_id]\nheader = \"authorization\"\n",
            "telemetry.request_id.header: invalid request id header \"authorization\": reserved header name",
        ),
        (
            "invalid-header.toml",
            "[telemetry.request_id]\nheader = \"x request id\"\n",
            "telemetry.request_id.header: invalid request id header \"x request id\": not a valid header name",
        ),
        (
            "bad-filter.toml",
            "[logging]\nfilter = \"info,ferrum_alloy=loud\"\n",
            "logging.filter: invalid log filter \"info,ferrum_alloy=loud\"",
        ),
    ] {
        let path = write(dir.path(), name, text);
        let output = run(&["check", "--config", &path, "--no-env"]);
        assert_eq!(code(&output), 3, "{name}: {}", stdout(&output));
        assert!(
            stdout(&output).contains(expect)
                && stdout(&output).contains("configuration is invalid"),
            "{name}: {}",
            stdout(&output)
        );
    }
    let valid = write(
        dir.path(),
        "valid.toml",
        "[telemetry.request_id]\nheader = \"X-Correlation-Id\"\n[logging]\nfilter = \"debug,hyper=off\"\n",
    );
    let output = run(&["check", "--config", &valid, "--no-env"]);
    assert_eq!(code(&output), 0, "{}", stdout(&output));
    assert!(
        stdout(&output).contains("configuration is valid"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn check_never_prints_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        dir.path(),
        "secret.toml",
        "[management]\ntoken = \"0123456789abcdef0123456789abcdef-secret\"\n[database]\nurl = \"postgres://u:hunter2@db/x\"\n[otlp]\nendpoint = \"https://sentinel-user:sentinel-password@collector:4318/v1/traces?api_key=sentinel-query\"\n",
    );
    let output = run(&["check", "--config", &path, "--show-effective"]);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        !text.contains("hunter2")
            && !text.contains("-secret")
            && !text.contains("sentinel-user")
            && !text.contains("sentinel-password")
            && !text.contains("sentinel-query"),
        "{text}"
    );
    assert!(text.contains("<redacted>"));
    assert!(text.contains("collector:4318/v1/traces?<redacted>"));
    let output = run(&[
        "check",
        "--config",
        &path,
        "--show-effective",
        "--format",
        "json",
    ]);
    let text = stdout(&output);
    assert!(!text.contains("hunter2"));
    assert!(!text.contains("sentinel-user"));
    assert!(!text.contains("sentinel-password"));
    assert!(!text.contains("sentinel-query"));
    assert!(text.contains("collector:4318/v1/traces?<redacted>"));
}

#[test]
fn check_never_prints_secrets_from_malformed_files() {
    let dir = tempfile::tempdir().unwrap();
    for (name, text, secret) in [
        (
            "token.toml",
            "[management]\ntoken = \"SYNTHETIC-AUDIT-TOKEN-0123456789ABCDEF\" extra\n",
            "SYNTHETIC-AUDIT-TOKEN",
        ),
        (
            "database.toml",
            "[database]\nurl = \"postgres://u:SYNTHETIC-PASSWORD@db/x\" extra\n",
            "SYNTHETIC-PASSWORD",
        ),
        (
            "typed.toml",
            "[database]\nmax_connections = \"postgres://u:SYNTHETIC-TYPED@db/x\"\n",
            "SYNTHETIC-TYPED",
        ),
        (
            "wide.toml",
            "[management]\ntoken = 31415926535897932384626433832795\n",
            "31415926535897932384626433832795",
        ),
    ] {
        let path = write(dir.path(), name, text);
        for fmt in ["human", "json"] {
            let output = run(&["check", "--config", &path, "--format", fmt]);
            assert_eq!(code(&output), 3, "{name} {fmt}");
            let printed = format!("{}{}", stdout(&output), stderr(&output));
            assert!(!printed.contains(secret), "{name} {fmt}: {printed}");
        }
    }

    // Syntax errors keep the file and a useful location in both formats.
    let path = write(dir.path(), "bad.toml", "[server]\nbind = \"x\" extra\n");
    let message = stderr(&run(&["check", "--config", &path]));
    assert!(message.contains("bad.toml"), "{message}");
    assert!(message.contains("at line 2, column "), "{message}");
    let json = run(&["check", "--config", &path, "--format", "json"]);
    let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(value["valid"], false);
    assert!(value["errors"][0].as_str().unwrap().contains("bad.toml"));
    assert_eq!(value["location"]["line"], 2);
    let column = value["location"]["column"].as_u64().unwrap();
    assert!(column > 1, "{column}");

    // So do integers too wide for 64 bits, with the value redacted.
    let path = write(
        dir.path(),
        "wide-location.toml",
        "[server]\nport_hint = 271828182845904523536028747135266249775\n",
    );
    let json = run(&["check", "--config", &path, "--format", "json"]);
    assert_eq!(code(&json), 3);
    let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    let error = value["errors"][0].as_str().unwrap();
    assert!(
        error.contains("invalid type (value redacted), expected "),
        "{error}"
    );
    assert!(!error.contains("2718281828"), "{error}");
    assert_eq!(value["location"]["line"], 2);
    assert_eq!(value["location"]["column"], 13);
}

#[test]
fn effective_output_redacts_endpoints_that_are_not_urls() {
    let dir = tempfile::tempdir().unwrap();
    // Each endpoint fails validation; effective output is still printed,
    // with the whole endpoint hidden. TOML escapes: `\\` is one backslash,
    // `\t` a tab.
    for (name, endpoint) in [
        ("query", "collector?token=SYNTHETIC-SECRET&next=https://x"),
        (
            "backslash",
            "https:///\\\\/user:SYNTHETIC-SECRET@collector.test/v1/traces",
        ),
        (
            "tab",
            "https://\\t/user:SYNTHETIC-SECRET@collector.test/v1/traces",
        ),
    ] {
        let path = write(
            dir.path(),
            &format!("{name}.toml"),
            &format!("[otlp]\nenabled = true\nendpoint = \"{endpoint}\"\n"),
        );
        for (format, rendered) in [
            ("human", "endpoint = \"<redacted>\""),
            ("json", "\"endpoint\": \"<redacted>\""),
        ] {
            let output = run(&[
                "check",
                "--config",
                &path,
                "--show-effective",
                "--format",
                format,
            ]);
            let printed = format!("{}{}", stdout(&output), stderr(&output));
            assert_eq!(code(&output), 3, "{name}/{format}: {printed}");
            assert!(
                printed.contains("otlp.endpoint"),
                "{name}/{format}: {printed}"
            );
            assert!(printed.contains(rendered), "{name}/{format}: {printed}");
            assert!(
                !printed.contains("SYNTHETIC-SECRET"),
                "{name}/{format}: {printed}"
            );
        }
    }
}

#[test]
fn edge_export_writes_reviewable_artifacts_without_overwriting() {
    let manifest = fixture("manifests/orders-api.toml");
    let output = run(&["edge", "export", "--manifest", &manifest]);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        std::fs::read_to_string(fixture("manifests/orders-api.edge.yaml")).unwrap()
    );

    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("edge.yaml");
    let out_str = out.to_str().unwrap();
    assert_eq!(
        code(&run(&[
            "edge",
            "export",
            "--manifest",
            &manifest,
            "--output",
            out_str
        ])),
        0
    );
    assert_eq!(
        code(&run(&[
            "edge",
            "export",
            "--manifest",
            &manifest,
            "--output",
            out_str
        ])),
        3,
        "no silent overwrite"
    );
    assert_eq!(
        code(&run(&[
            "edge",
            "export",
            "--manifest",
            &manifest,
            "--output",
            out_str,
            "--force"
        ])),
        0
    );

    let tree = dir.path().join("gitops");
    let output = run(&[
        "edge",
        "export",
        "--manifest",
        &manifest,
        "--format",
        "gitforgeops",
        "--output",
        tree.to_str().unwrap(),
    ]);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    assert!(
        tree.join("resources/ferrum/proxies/orders-api.yaml")
            .is_file()
    );
    // The OTLP endpoint is brokered: the tree holds a placeholder, and the
    // command names the slot to seed and where its value comes from.
    let otel =
        std::fs::read_to_string(tree.join("resources/ferrum/plugins/orders-api-otel-tracing.yaml"))
            .unwrap();
    assert!(
        otel.contains("endpoint: \"${gh-env-secret:alloc=require}\""),
        "{otel}"
    );
    assert!(!otel.contains("otel-collector"), "{otel}");
    let seed = "seed GitForgeOps broker slot \
                ferrum/orders-api-otel-tracing/@plugin/otel_tracing/config/endpoint \
                with gateway.otel_endpoint from ";
    assert!(stderr(&output).contains(seed), "{}", stderr(&output));
    // The instruction names the slot, never the endpoint it must hold.
    assert!(
        !stderr(&output).contains("otel-collector"),
        "{}",
        stderr(&output)
    );
    assert!(
        !stdout(&output).contains("otel-collector"),
        "{}",
        stdout(&output)
    );
    let again = run(&[
        "edge",
        "export",
        "--manifest",
        &manifest,
        "--format",
        "gitforgeops",
        "--output",
        tree.to_str().unwrap(),
    ]);
    assert_eq!(code(&again), 3, "non-empty output directory");

    let bad = write(
        dir.path(),
        "bad.toml",
        "schema = \"ferrum.service_manifest\"\n",
    );
    assert_eq!(code(&run(&["edge", "export", "--manifest", &bad])), 3);
}

/// A 241-character proxy ID is valid (its `-otel-tracing` plugin ID is 254
/// characters, Edge's limit), but `<plugin id>.yaml` is 259 bytes, over
/// `NAME_MAX`. The tree must still be written whole, with and without an
/// exporter, as the Edge file-mode export is (#385).
#[test]
fn edge_export_gitforgeops_writes_a_241_character_proxy_id_tree() {
    let dir = tempfile::tempdir().unwrap();
    let original = std::fs::read_to_string(fixture("manifests/plain-http.toml")).unwrap();
    let proxy_id = "a".repeat(241);
    let plugin_id = format!("{proxy_id}-otel-tracing");
    for with_exporter in [true, false] {
        let mut text = original
            .replace(
                "proxy_id = \"catalog\"",
                &format!("proxy_id = \"{proxy_id}\""),
            )
            .replace("correlation_id = true", "correlation_id = false");
        if !with_exporter {
            text = text
                .lines()
                .filter(|line| !line.starts_with("otel_"))
                .collect::<Vec<_>>()
                .join("\n");
        }
        let manifest = write(dir.path(), &format!("{with_exporter}.toml"), &text);
        let tree = dir.path().join(format!("tree-{with_exporter}"));
        let output = run(&[
            "edge",
            "export",
            "--manifest",
            &manifest,
            "--format",
            "gitforgeops",
            "--output",
            tree.to_str().unwrap(),
        ]);
        assert_eq!(code(&output), 0, "{}", stderr(&output));

        let proxies = tree.join("resources/retail/proxies");
        let plugins = tree.join("resources/retail/plugins");
        let names = |dir: &Path| {
            let mut names: Vec<String> = std::fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(&proxies), vec![format!("{proxy_id}.yaml")]);
        let plugin_files = names(&plugins);
        assert_eq!(plugin_files.len(), 1, "{plugin_files:?}");
        let plugin_file = &plugin_files[0];
        assert!(plugin_file.len() <= 255, "{plugin_file}");
        assert!(plugin_file.ends_with(".yaml"), "{plugin_file}");
        // The file keeps the full ID the proxy's plugin reference names.
        let plugin = std::fs::read_to_string(plugins.join(plugin_file)).unwrap();
        assert!(
            plugin.contains(&format!("  id: \"{plugin_id}\"\n")),
            "{plugin}"
        );
        let proxy = std::fs::read_to_string(proxies.join(format!("{proxy_id}.yaml"))).unwrap();
        assert!(proxy.contains(&format!("\"{plugin_id}\"")), "{proxy}");
        let message = stderr(&output);
        assert!(
            message.contains(&format!("resources/retail/plugins/{plugin_file}")),
            "{message}"
        );
        // A slot names the file actually written.
        assert_eq!(
            message.contains(&format!("(resources/retail/plugins/{plugin_file} holds")),
            with_exporter,
            "{message}"
        );
    }
}

/// Export cannot generate Edge authentication yet, so `auth.mode =
/// "gateway"` is refused before anything is written: no stdout document, no
/// new or replaced file, and no GitForgeOps directory.
#[test]
fn edge_export_refuses_gateway_auth_without_writing_output() {
    let dir = tempfile::tempdir().unwrap();
    let original = std::fs::read_to_string(fixture("manifests/orders-api.toml")).unwrap();
    let text = original.replace("mode = \"service\"", "mode = \"gateway\"");
    assert_ne!(text, original);
    let manifest = write(dir.path(), "gateway.toml", &text);
    let refused = |output: &Output| {
        assert_eq!(code(output), 3, "{}", stderr(output));
        assert!(output.stdout.is_empty(), "{}", stdout(output));
        let message = stderr(output);
        assert!(message.contains("auth.mode is \"gateway\""), "{message}");
        assert!(!message.contains("wrote "), "{message}");
    };

    refused(&run(&["edge", "export", "--manifest", &manifest]));

    let out = dir.path().join("edge.yaml");
    refused(&run(&[
        "edge",
        "export",
        "--manifest",
        &manifest,
        "--output",
        out.to_str().unwrap(),
    ]));
    assert!(!out.exists());

    std::fs::write(&out, "previous\n").unwrap();
    refused(&run(&[
        "edge",
        "export",
        "--manifest",
        &manifest,
        "--output",
        out.to_str().unwrap(),
        "--force",
    ]));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "previous\n");

    let tree = dir.path().join("gitops");
    refused(&run(&[
        "edge",
        "export",
        "--manifest",
        &manifest,
        "--format",
        "gitforgeops",
        "--output",
        tree.to_str().unwrap(),
    ]));
    assert!(!tree.exists());

    let mut entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    entries.sort();
    assert_eq!(entries, ["edge.yaml", "gateway.toml"], "no temporary files");
}

#[cfg(unix)]
#[test]
fn output_writers_replace_or_refuse_symlinks_without_following_them() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let manifest = fixture("manifests/orders-api.toml");
    let edge_target = dir.path().join("edge-target.yaml");
    let edge_link = dir.path().join("edge-link.yaml");
    std::fs::write(&edge_target, "preserve edge target").unwrap();
    symlink(&edge_target, &edge_link).unwrap();
    let edge = run(&[
        "edge",
        "export",
        "--manifest",
        &manifest,
        "--output",
        edge_link.to_str().unwrap(),
        "--force",
    ]);
    assert_eq!(code(&edge), 0, "{}", stderr(&edge));
    assert!(
        std::fs::symlink_metadata(&edge_link)
            .unwrap()
            .file_type()
            .is_file()
    );
    assert_eq!(
        std::fs::read_to_string(&edge_target).unwrap(),
        "preserve edge target"
    );

    let input = write(
        dir.path(),
        "openapi-input.json",
        r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{}}"#,
    );
    let openapi_target = dir.path().join("openapi-target.json");
    let openapi_link = dir.path().join("openapi-link.json");
    std::fs::write(&openapi_target, "preserve OpenAPI target").unwrap();
    symlink(&openapi_target, &openapi_link).unwrap();
    let openapi = run(&[
        "openapi",
        "export",
        "--input",
        &input,
        "--output",
        openapi_link.to_str().unwrap(),
    ]);
    assert_eq!(code(&openapi), 0, "{}", stderr(&openapi));
    assert!(
        std::fs::symlink_metadata(&openapi_link)
            .unwrap()
            .file_type()
            .is_file()
    );
    assert_eq!(
        std::fs::read_to_string(&openapi_target).unwrap(),
        "preserve OpenAPI target"
    );
}

#[cfg(unix)]
#[test]
fn directory_output_writers_reject_symlinked_roots_but_follow_parent_context() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = tempfile::tempdir().unwrap();
    let manifest = fixture("manifests/orders-api.toml");
    let outside = dir.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    let symlink_target = dir.path().join("symlink-target");
    std::fs::create_dir(&symlink_target).unwrap();
    let tree = dir.path().join("tree");
    symlink(&outside, &tree).unwrap();
    let output = run(&[
        "edge",
        "export",
        "--manifest",
        &manifest,
        "--format",
        "gitforgeops",
        "--output",
        tree.to_str().unwrap(),
    ]);
    assert_eq!(code(&output), 3, "{}", stderr(&output));
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none());

    for root in [
        format!("{}/", tree.display()),
        format!("{}/.", tree.display()),
    ] {
        let output = run(&[
            "edge",
            "export",
            "--manifest",
            &manifest,
            "--format",
            "gitforgeops",
            "--output",
            &root,
        ]);
        assert_eq!(code(&output), 3, "{}", stderr(&output));
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
    }
    let parent_root = format!("{}/..", tree.display());
    let output = run(&[
        "edge",
        "export",
        "--manifest",
        &manifest,
        "--format",
        "gitforgeops",
        "--output",
        &parent_root,
    ]);
    assert_eq!(code(&output), 3, "{}", stderr(&output));

    let baseline = dir.path().join("umask-baseline");
    std::fs::File::create(&baseline).unwrap();
    let expected_mode = baseline.metadata().unwrap().permissions().mode() & 0o777;
    let umask_output = dir.path().join("edge-output.yaml");
    let edge = run(&[
        "edge",
        "export",
        "--manifest",
        &manifest,
        "--output",
        umask_output.to_str().unwrap(),
        "--force",
    ]);
    assert_eq!(code(&edge), 0, "{}", stderr(&edge));
    assert_eq!(
        umask_output.metadata().unwrap().permissions().mode() & 0o777,
        expected_mode
    );

    let linked_parent = dir.path().join("linked-parent");
    symlink(&outside, &linked_parent).unwrap();
    let target = linked_parent.join("new-target");
    let new_output = run(&[
        "new",
        "svc",
        "--path",
        target.to_str().unwrap(),
        "--alloy-path",
        repo().join("crates/ferrum-alloy").to_str().unwrap(),
    ]);
    assert_eq!(code(&new_output), 0, "{}", stderr(&new_output));
    assert!(target.join("Cargo.toml").is_file());

    for (index, suffix) in ["", "."].into_iter().enumerate() {
        let link = dir.path().join(format!("new-link-{index}"));
        symlink(&symlink_target, &link).unwrap();
        let path = format!("{}/{suffix}", link.display());
        let new_output = run(&[
            "new",
            "svc",
            "--path",
            &path,
            "--alloy-path",
            repo().join("crates/ferrum-alloy").to_str().unwrap(),
        ]);
        assert_eq!(code(&new_output), 3, "{}", stderr(&new_output));
        assert!(std::fs::read_dir(&symlink_target).unwrap().next().is_none());
    }

    let parent_root = format!("{}/..", tree.display());
    let new_output = run(&[
        "new",
        "svc",
        "--path",
        &parent_root,
        "--alloy-path",
        repo().join("crates/ferrum-alloy").to_str().unwrap(),
    ]);
    assert_eq!(code(&new_output), 3, "{}", stderr(&new_output));
}

#[cfg(any(unix, windows))]
fn output_directory_link(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(target, link).unwrap();
}

#[cfg(any(unix, windows))]
#[test]
fn file_writers_refuse_linked_selected_parents_and_accept_linked_ancestors() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    let linked = dir.path().join("selected-parent");
    output_directory_link(&outside, &linked);
    let manifest = fixture("manifests/orders-api.toml");
    let otlp = fixture("otlp/edge-alloy-trace.jsonl");
    let input = write(
        dir.path(),
        "openapi.json",
        r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{}}"#,
    );
    let config = write(
        dir.path(),
        "config.toml",
        "[server]\nbind = \"127.0.0.1:8080\"\n",
    );
    for (index, args) in [
        vec!["edge", "export", "--manifest", &manifest],
        vec!["edge", "export", "--manifest", &manifest, "--force"],
        vec!["openapi", "export", "--input", &input],
        vec![
            "diagnose",
            "--otlp",
            &otlp,
            "--trace-id",
            "4bf92f3577b34da6a3ce929d0e0e4736",
        ],
    ]
    .into_iter()
    .enumerate()
    {
        let output_option = if index == 3 {
            "--write-report"
        } else {
            "--output"
        };
        let denied = linked.join(format!("denied-{index}"));
        let mut denied_args = args.clone();
        denied_args.extend([output_option, denied.to_str().unwrap()]);
        let output = run(&denied_args);
        assert_eq!(code(&output), 3, "{}", stderr(&output));
        assert!(!outside.join(format!("denied-{index}")).exists());

        // The link is now above a real named parent selected for this file.
        let parent = linked.join(format!("real-parent-{index}"));
        std::fs::create_dir(&parent).unwrap();
        let accepted = parent.join("artifact");
        let mut accepted_args = args;
        accepted_args.extend([output_option, accepted.to_str().unwrap()]);
        let output = run(&accepted_args);
        assert_eq!(code(&output), 0, "{}", stderr(&output));
        assert!(accepted.is_file());
        assert_eq!(std::fs::read_dir(&parent).unwrap().count(), 1);
    }
    // Input paths keep their separate bounded regular-file policy. A linked
    // parent is valid for reading configuration, even when refused for output.
    std::fs::copy(&config, outside.join("config.toml")).unwrap();
    let linked_config = linked.join("config.toml");
    let checked = run(&["check", "--config", linked_config.to_str().unwrap()]);
    assert_eq!(code(&checked), 0, "{}", stderr(&checked));
}

#[cfg(any(unix, windows))]
#[test]
fn generated_tree_commands_keep_trusted_ancestors_and_refuse_duplicate_roots() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let ancestor = dir.path().join("ancestor");
    output_directory_link(&real, &ancestor);
    let manifest = fixture("manifests/orders-api.toml");
    for (name, mut args, leaf) in [
        ("project", vec!["new", "svc"], "src/main.rs"),
        (
            "gitops",
            vec![
                "edge",
                "export",
                "--format",
                "gitforgeops",
                "--manifest",
                &manifest,
            ],
            "resources/ferrum/proxies/orders-api.yaml",
        ),
    ] {
        let root = ancestor.join(name);
        let option = if name == "project" {
            "--path"
        } else {
            "--output"
        };
        args.extend([option, root.to_str().unwrap()]);
        let output = run(&args);
        assert_eq!(code(&output), 0, "{}", stderr(&output));
        let expected = std::fs::read(root.join(leaf)).unwrap();
        let duplicate = run(&args);
        assert_eq!(code(&duplicate), 3, "{}", stderr(&duplicate));
        assert_eq!(std::fs::read(real.join(name).join(leaf)).unwrap(), expected);
    }
}

#[test]
fn file_output_anchors_preserve_current_and_parent_directory_paths() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let manifest = fixture("manifests/orders-api.toml");
    for relative in ["local.yaml", "./explicit-local.yaml", "../parent.yaml"] {
        let output = bin()
            .current_dir(&project)
            .args([
                "edge",
                "export",
                "--manifest",
                &manifest,
                "--output",
                relative,
            ])
            .output()
            .unwrap();
        assert_eq!(code(&output), 0, "{}", stderr(&output));
        assert!(project.join(relative).is_file());
    }
}

#[test]
fn file_output_parent_errors_keep_io_and_validation_exit_codes() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = fixture("manifests/orders-api.toml");
    let otlp = fixture("otlp/edge-alloy-trace.jsonl");
    let input = write(
        dir.path(),
        "openapi.json",
        r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{}}"#,
    );
    std::fs::write(dir.path().join("file-parent"), b"untouched").unwrap();
    for (args, option) in [
        (vec!["edge", "export", "--manifest", &manifest], "--output"),
        (
            vec!["edge", "export", "--manifest", &manifest, "--force"],
            "--output",
        ),
        (vec!["openapi", "export", "--input", &input], "--output"),
        (
            vec![
                "diagnose",
                "--otlp",
                &otlp,
                "--trace-id",
                "4bf92f3577b34da6a3ce929d0e0e4736",
            ],
            "--write-report",
        ),
    ] {
        for (parent, expected) in [("missing", 1), ("missing/child", 1), ("file-parent", 3)] {
            let target = dir.path().join(parent).join("artifact");
            let mut args = args.clone();
            args.extend([option, target.to_str().unwrap()]);
            let output = run(&args);
            let error = stderr(&output);
            assert_eq!(code(&output), expected, "{error}");
            if expected == 1 {
                assert!(error.contains("write "), "{error}");
            } else {
                assert!(error.contains("must be a real directory"), "{error}");
            }
            assert!(!target.exists());
        }
    }
    assert!(!dir.path().join("missing").exists());
    assert_eq!(
        std::fs::read(dir.path().join("file-parent")).unwrap(),
        b"untouched"
    );
}

#[test]
fn manifest_errors_are_terminal_safe_for_both_manifest_consumers() {
    let dir = tempfile::tempdir().unwrap();
    let mut manifest = std::fs::read_to_string(fixture("manifests/orders-api.toml")).unwrap();
    manifest.push_str("\n\"\\u001b[2J\" = \"value\"\n");
    let manifest_path = write(dir.path(), "hostile-manifest.toml", &manifest);
    let edge = run(&["edge", "export", "--manifest", &manifest_path]);
    let openapi_input = write(
        dir.path(),
        "openapi.json",
        r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{}}"#,
    );
    let output_path = dir.path().join("out.json");
    let openapi = run(&[
        "openapi",
        "export",
        "--input",
        &openapi_input,
        "--manifest",
        &manifest_path,
        "--output",
        output_path.to_str().unwrap(),
    ]);

    for result in [edge, openapi] {
        assert_eq!(code(&result), 3);
        let output = stderr(&result);
        assert!(!output.contains('\u{1b}'));
        assert!(output.contains("?[2J"));
    }
}

#[test]
fn openapi_export_sets_the_gateway_path_and_detects_drift() {
    let dir = tempfile::tempdir().unwrap();
    let input = write(
        dir.path(),
        "raw.json",
        r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{"/items":{}}}"#,
    );
    let out = dir.path().join("openapi.json");
    let out_str = out.to_str().unwrap();
    let manifest = fixture("manifests/orders-api.toml");
    let output = run(&[
        "openapi",
        "export",
        "--input",
        &input,
        "--manifest",
        &manifest,
        "--output",
        out_str,
    ]);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(written["servers"][0]["url"], "/orders");

    let check = run(&[
        "openapi",
        "export",
        "--input",
        &input,
        "--manifest",
        &manifest,
        "--output",
        out_str,
        "--check",
    ]);
    assert_eq!(code(&check), 0, "{}", stderr(&check));
    let changed = write(
        dir.path(),
        "changed.json",
        r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{"/items":{},"/new":{}}}"#,
    );
    let drift = run(&[
        "openapi",
        "export",
        "--input",
        &changed,
        "--manifest",
        &manifest,
        "--output",
        out_str,
        "--check",
    ]);
    assert_eq!(code(&drift), 4);

    let swagger = write(
        dir.path(),
        "swagger.json",
        r#"{"swagger":"2.0","info":{},"paths":{}}"#,
    );
    assert_eq!(
        code(&run(&[
            "openapi", "export", "--input", &swagger, "--output", out_str
        ])),
        3
    );
}

/// The URL a client resolves for `method path` in an exported document:
/// operation `servers`, else Path Item `servers` (through a local `$ref`),
/// else the root `servers`, followed by the path.
fn effective_url(document: &serde_json::Value, path: &str, method: &str) -> String {
    let mut item = &document["paths"][path];
    let mut servers = item.get("servers");
    while let Some(reference) = item.get("$ref").and_then(|r| r.as_str()) {
        // The only percent-encoding the cases use (RFC 6901 §6).
        let pointer = reference.strip_prefix('#').unwrap().replace("%49", "I");
        item = document.pointer(&pointer).unwrap();
        servers = servers.or_else(|| item.get("servers"));
    }
    let servers = item[method]
        .get("servers")
        .or(servers)
        .unwrap_or(&document["servers"]);
    format!(
        "{}{path}",
        servers[0]["url"].as_str().unwrap().trim_end_matches('/')
    )
}

/// Path Item and operation `servers` replace the root `servers`, so an
/// override left in place sent clients outside the generated proxy: with
/// `listen_path: "/orders"`, an operation `servers: [{"url": "/"}]` gave
/// `/items` instead of `/orders/items` (#384). Overrides that restate the
/// document's root are removed; other overrides fail export and `--check`.
#[test]
fn openapi_export_server_overrides_stay_inside_the_generated_proxy() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = repo()
        .join("examples/edge-observability/ferrum-service.toml")
        .to_string_lossy()
        .into_owned();
    let edge = run(&["edge", "export", "--manifest", &manifest]);
    assert_eq!(code(&edge), 0, "{}", stderr(&edge));
    let listen_path = stdout(&edge)
        .lines()
        .find_map(|line| line.trim().strip_prefix("listen_path: "))
        .map(|value| serde_json::from_str::<String>(value).unwrap())
        .unwrap();
    assert_eq!(listen_path, "/orders");
    let expected = format!("{listen_path}/items");

    let operation = serde_json::json!({
        "operationId": "items",
        "responses": { "200": { "description": "OK" } },
    });
    let document = |root: Option<serde_json::Value>, item: serde_json::Value| {
        let mut document = serde_json::json!({
            "openapi": "3.1.0",
            "info": { "title": "Orders", "version": "1" },
            "paths": { "/items": item },
        });
        if let Some(root) = root {
            document["servers"] = root;
        }
        document
    };
    let with = |key: &str, value: serde_json::Value| {
        let mut object = serde_json::json!({ "get": operation.clone() });
        if key == "get" {
            object["get"]["servers"] = value;
        } else {
            object[key] = value;
        }
        object
    };
    let slash = serde_json::json!([{ "url": "/" }]);
    let mut referenced = document(
        Some(slash.clone()),
        serde_json::json!({ "$ref": "#/components/pathItems/Items" }),
    );
    referenced["components"] = serde_json::json!({
        "pathItems": { "Items": with("servers", slash.clone()) }
    });
    let mut referenced_operation = referenced.clone();
    referenced_operation["components"]["pathItems"]["Items"] = with("get", slash.clone());
    let cases = [
        (
            "root",
            document(
                Some(slash.clone()),
                with("parameters", serde_json::json!([])),
            ),
        ),
        (
            "path-item",
            document(Some(slash.clone()), with("servers", slash.clone())),
        ),
        (
            "operation",
            document(Some(slash.clone()), with("get", slash.clone())),
        ),
        ("referenced-path-item", referenced),
        ("referenced-operation", referenced_operation),
        // No root `servers` means `/`; descriptions and a trailing `/` do
        // not change the base, and an empty list overrides nothing.
        ("default-root", document(None, with("get", slash.clone()))),
        (
            "described",
            document(
                Some(
                    serde_json::json!([{ "url": "https://orders.internal/", "description": "a" }]),
                ),
                with(
                    "get",
                    serde_json::json!([{ "url": "https://orders.internal" }]),
                ),
            ),
        ),
        (
            "empty",
            document(Some(slash.clone()), with("get", serde_json::json!([]))),
        ),
        // A percent-encoded `$ref` fragment names the same Path Item.
        ("percent-encoded-ref", {
            let mut input = document(
                Some(slash.clone()),
                serde_json::json!({ "$ref": "#/components/pathItems/%49tems" }),
            );
            input["components"] = serde_json::json!({
                "pathItems": { "Items": with("get", slash.clone()) }
            });
            input
        }),
    ];
    for (name, input) in cases {
        let input_path = write(dir.path(), &format!("{name}.json"), &input.to_string());
        let output = dir.path().join(format!("{name}.out.json"));
        let output_str = output.to_str().unwrap();
        let args = [
            "openapi",
            "export",
            "--manifest",
            &manifest,
            "--input",
            &input_path,
            "--output",
            output_str,
        ];
        let exported = run(&args);
        assert_eq!(code(&exported), 0, "{name}: {}", stderr(&exported));
        let check = run(&[&args[..], &["--check"]].concat());
        assert_eq!(code(&check), 0, "{name}: {}", stderr(&check));
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&output).unwrap()).unwrap();
        assert!(
            !written
                .to_string()
                .contains("\"servers\":[{\"url\":\"/\"}]"),
            "{name}: {written}"
        );
        assert_eq!(effective_url(&written, "/items", "get"), expected, "{name}");
    }

    // An override that is not the document's root cannot be mapped onto the
    // proxy: export and --check fail and name it, and nothing is written.
    for (name, input) in [
        (
            "other-operation",
            document(
                Some(slash.clone()),
                with("get", serde_json::json!([{ "url": "/v2" }])),
            ),
        ),
        (
            "other-path-item",
            document(
                Some(slash.clone()),
                with(
                    "servers",
                    serde_json::json!([{ "url": "https://uploads.example" }]),
                ),
            ),
        ),
        // An empty URL resolves relative to the document, not to `/`.
        (
            "empty-url",
            document(
                Some(slash.clone()),
                with("get", serde_json::json!([{ "url": "" }])),
            ),
        ),
        // A Path Item `$ref` that is not a local pointer, to another
        // document or to this one by its `$self` URI, cannot be checked.
        (
            "external-ref",
            document(
                Some(slash.clone()),
                serde_json::json!({ "$ref": "./items.json" }),
            ),
        ),
        ("self-uri-ref", {
            let mut input = document(
                Some(slash.clone()),
                serde_json::json!({
                    "$ref": "https://example.com/api.json#/components/pathItems/Items"
                }),
            );
            input["openapi"] = serde_json::json!("3.2.0");
            input["$self"] = serde_json::json!("https://example.com/api.json");
            input["components"] = serde_json::json!({
                "pathItems": { "Items": with("get", slash.clone()) }
            });
            input
        }),
        // OpenAPI 3.2 `additionalOperations` in a Path Item reached through
        // a `$ref` outside `paths` and `components.pathItems`.
        ("other-additional-operation", {
            let mut input = document(
                Some(slash.clone()),
                serde_json::json!({ "$ref": "#/x-items" }),
            );
            input["openapi"] = serde_json::json!("3.2.0");
            input["x-items"] = serde_json::json!({
                "additionalOperations": {
                    "COPY": { "servers": [{ "url": "/v2" }], "responses": {} }
                }
            });
            input
        }),
        ("other-referenced", {
            let mut input = document(
                Some(slash.clone()),
                serde_json::json!({ "$ref": "#/components/pathItems/Items" }),
            );
            input["components"] = serde_json::json!({
                "pathItems": { "Items": with("get", serde_json::json!([{ "url": "/v2" }])) }
            });
            input
        }),
    ] {
        let input_path = write(dir.path(), &format!("{name}.json"), &input.to_string());
        let output = dir.path().join(format!("{name}.out.json"));
        let output_str = output.to_str().unwrap();
        let args = [
            "openapi",
            "export",
            "--manifest",
            &manifest,
            "--input",
            &input_path,
            "--output",
            output_str,
        ];
        for check in [false, true] {
            let result = if check {
                run(&[&args[..], &["--check"]].concat())
            } else {
                run(&args)
            };
            assert_eq!(code(&result), 3, "{name}: {}", stderr(&result));
            let message = stderr(&result);
            assert!(message.contains("\"/items\""), "{name}: {message}");
            assert!(message.contains("`servers`"), "{name}: {message}");
        }
        assert!(!output.exists(), "{name}");
    }
}

/// The path Edge forwards to the service for a document key, mirroring
/// Edge: the spec import composes listen path + key (the listen path as written
/// for `/`, `extractor.rs`), and the proxy forwards `backend_path` plus the
/// rest after the listen path when stripping, or plus the whole path when
/// not (`with_backend_path_parts`, `push_backend_path`).
fn edge_forwarded_path(public_path: &str, base: &str, strip: bool, key: &str) -> String {
    let public = edge_composed_path(public_path, key);
    let backend_path = base.trim_end_matches('/');
    // Edge strips the literal listen path's length (`matched_prefix_len`),
    // one byte for a root listen path `/`.
    let rest = if strip {
        public
            .get(public_path.len()..)
            .unwrap_or_default()
            .to_owned()
    } else {
        public
    };
    if backend_path.is_empty() && rest.is_empty() {
        return "/".to_owned();
    }
    let mut path = String::new();
    let leading = if backend_path.is_empty() {
        rest.starts_with('/')
    } else {
        backend_path.starts_with('/')
    };
    if !leading {
        path.push('/');
    }
    path.push_str(backend_path);
    if !backend_path.is_empty()
        && !rest.is_empty()
        && !backend_path.ends_with('/')
        && !rest.starts_with('/')
    {
        path.push('/');
    }
    path.push_str(&rest);
    path
}

fn base_path_manifest(dir: &Path, name: &str, base: &str, strip: bool) -> String {
    write(
        dir,
        &format!("{name}.toml"),
        &format!(
            "schema = \"ferrum.service_manifest\"\nschema_version = \"1.0\"\n[service]\nname = \"review-api\"\n[api]\npublic_path = \"/public\"\nservice_base_path = \"{base}\"\nstrip_public_path = {strip}\n[upstream]\nhost = \"127.0.0.1\"\nport = 8080\nscheme = \"http\"\n"
        ),
    )
}

/// For every combination of `strip_public_path` and a root or non-root
/// `service_base_path`, the exported keys are relative to the public path:
/// the public path plus each key, forwarded by the exported proxy, is the
/// path the service documented (#87, #306).
#[test]
fn openapi_export_keys_round_trip_through_the_exported_proxy() {
    let dir = tempfile::tempdir().unwrap();
    for (name, base, strip, input_paths, expected_paths) in [
        (
            "stripped",
            "/internal/",
            true,
            vec!["/internal/items", "/internal/items/{id}", "/internal"],
            vec!["/", "/items", "/items/{id}"],
        ),
        (
            "not-stripped",
            "/internal/",
            false,
            vec![
                "/internal/public/items",
                "/internal/public/items/{id}",
                "/internal/public",
            ],
            vec!["/", "/items", "/items/{id}"],
        ),
        (
            "root-stripped",
            "/",
            true,
            vec!["/internal/items", "/items"],
            vec!["/internal/items", "/items"],
        ),
        (
            "root-not-stripped",
            "/",
            false,
            vec!["/public/items", "/public/items/{id}", "/public"],
            vec!["/", "/items", "/items/{id}"],
        ),
    ] {
        let mut paths = serde_json::Map::new();
        for path in &input_paths {
            paths.insert((*path).to_owned(), serde_json::json!({}));
        }
        paths.insert("x-extension".into(), serde_json::json!({ "kept": true }));
        let document = serde_json::json!({
            "openapi": "3.1.0",
            "info": { "title": "t", "version": "1" },
            "paths": paths,
        });
        let input = write(dir.path(), &format!("{name}.json"), &document.to_string());
        let manifest = base_path_manifest(dir.path(), name, base, strip);
        let out = dir.path().join(format!("{name}.out.json"));
        let output = run(&[
            "openapi",
            "export",
            "--input",
            &input,
            "--manifest",
            &manifest,
            "--output",
            out.to_str().unwrap(),
        ]);
        assert_eq!(code(&output), 0, "{name}: {}", stderr(&output));
        let written = read_json(&out);
        assert_eq!(written["servers"][0]["url"], "/public", "{name}");
        assert_eq!(written["paths"]["x-extension"]["kept"], true, "{name}");
        let mut actual: Vec<&str> = written["paths"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .filter(|key| key.starts_with('/'))
            .collect();
        actual.sort_unstable();
        let mut expected = expected_paths;
        expected.sort_unstable();
        assert_eq!(actual, expected, "{name}");
        let mut forwarded: Vec<String> = actual
            .iter()
            .map(|key| edge_forwarded_path("/public", base, strip, key))
            .collect();
        forwarded.sort_unstable();
        let mut documented: Vec<String> = input_paths.iter().map(|p| (*p).to_owned()).collect();
        documented.sort_unstable();
        assert_eq!(forwarded, documented, "{name}: round trip through Edge");
    }
}

/// A path the exported proxy can never forward to is refused, with the
/// path named, instead of written as an operation that 404s through Edge
/// (#306).
#[test]
fn openapi_export_refuses_paths_edge_cannot_reach() {
    let dir = tempfile::tempdir().unwrap();
    for (name, base, strip, path) in [
        (
            "not-stripped-missing-public",
            "/internal/",
            false,
            "/internal/items",
        ),
        ("not-stripped-root-base", "/", false, "/items"),
        (
            "stripped-outside-base",
            "/internal/",
            true,
            "/items-already-public",
        ),
        (
            "stripped-not-a-segment",
            "/internal/",
            true,
            "/internalized",
        ),
        ("not-stripped-not-a-segment", "/", false, "/publicity"),
    ] {
        let document = serde_json::json!({
            "openapi": "3.1.0",
            "info": { "title": "t", "version": "1" },
            "paths": { (path): {} },
        });
        let input = write(dir.path(), &format!("{name}.json"), &document.to_string());
        let manifest = base_path_manifest(dir.path(), name, base, strip);
        let out = dir.path().join(format!("{name}.out.json"));
        let output = run(&[
            "openapi",
            "export",
            "--input",
            &input,
            "--manifest",
            &manifest,
            "--output",
            out.to_str().unwrap(),
        ]);
        assert_eq!(code(&output), 3, "{name}: {}", stderr(&output));
        assert!(
            stderr(&output).contains(&format!("{path:?}"))
                && stderr(&output).contains("can never reach them"),
            "{name}: {}",
            stderr(&output)
        );
        assert!(!out.exists(), "{name}: nothing is written");
    }
}

fn export_paths(
    dir: &Path,
    name: &str,
    public_path: &str,
    base: &str,
    strip: bool,
    paths: &[&str],
) -> (std::process::Output, PathBuf) {
    let mut map = serde_json::Map::new();
    for path in paths {
        map.insert((*path).to_owned(), serde_json::json!({}));
    }
    let document = serde_json::json!({
        "openapi": "3.1.0",
        "info": { "title": "t", "version": "1" },
        "paths": map,
    });
    let input = write(dir, &format!("{name}.json"), &document.to_string());
    let manifest = write(
        dir,
        &format!("{name}.toml"),
        &format!(
            "schema = \"ferrum.service_manifest\"\nschema_version = \"1.0\"\n[service]\nname = \"review-api\"\n[api]\npublic_path = \"{public_path}\"\nservice_base_path = \"{base}\"\nstrip_public_path = {strip}\n[upstream]\nhost = \"127.0.0.1\"\nport = 8080\nscheme = \"http\"\n"
        ),
    );
    let out = dir.join(format!("{name}.out.json"));
    let output = run(&[
        "openapi",
        "export",
        "--input",
        &input,
        "--manifest",
        &manifest,
        "--output",
        out.to_str().unwrap(),
    ]);
    (output, out)
}

/// Edge composes the key `/` as the listen path itself, so a slash-suffixed
/// root route has no key that reaches it and is refused instead of exported as
/// `/`, which Edge forwards to the bare prefix (sol F2). With a listen path
/// that ends in `/` and no stripping the roles swap.
#[test]
fn openapi_export_refuses_a_root_route_edge_cannot_compose() {
    let dir = tempfile::tempdir().unwrap();
    for (name, public_path, base, strip, path, target) in [
        (
            "stripped",
            "/public",
            "/internal/",
            true,
            "/internal/",
            "\"/internal\"",
        ),
        (
            "not-stripped",
            "/public",
            "/internal/",
            false,
            "/internal/public/",
            "\"/internal/public\"",
        ),
        (
            "root-base",
            "/public",
            "/",
            false,
            "/public/",
            "\"/public\"",
        ),
        (
            "slash-listen-stripped",
            "/api/",
            "/internal/",
            true,
            "/internal/",
            "\"/internal\"",
        ),
        (
            "root-listen",
            "/",
            "/internal/",
            false,
            "/internal",
            "\"/internal/\"",
        ),
        (
            "root-listen-stripped",
            "/",
            "/internal/",
            true,
            "/internal/",
            "\"/internal\"",
        ),
    ] {
        let (output, out) = export_paths(dir.path(), name, public_path, base, strip, &[path]);
        assert_eq!(code(&output), 3, "{name}: {}", stderr(&output));
        assert!(
            stderr(&output).contains(&format!("{path:?} cannot be exported"))
                && stderr(&output).contains(&format!(
                    "composes it as {public_path:?} and forwards it to {target}"
                )),
            "{name}: {}",
            stderr(&output)
        );
        assert!(!out.exists(), "{name}");
    }

    // With a root listen path and no stripping, `/` reaches the
    // slash-suffixed prefix, so that route exports as `/`.
    let (output, out) = export_paths(
        dir.path(),
        "root-listen-ok",
        "/",
        "/internal/",
        false,
        &["/internal/", "/internal/items"],
    );
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let written = read_json(&out);
    let mut keys: Vec<&str> = written["paths"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["/", "/items"]);
    for (key, documented) in [("/", "/internal/"), ("/items", "/internal/items")] {
        assert_eq!(
            edge_forwarded_path("/", "/internal/", false, key),
            documented
        );
    }

    // With a root listen path and stripping, Edge removes the one-byte
    // listen path, so `/` reaches the bare prefix: the service's own root
    // route exports as `/` (round 2 dsf F1).
    let (output, out) = export_paths(
        dir.path(),
        "root-listen-stripped-ok",
        "/",
        "/internal/",
        true,
        &["/internal", "/internal/items"],
    );
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let written = read_json(&out);
    let mut keys: Vec<&str> = written["paths"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["/", "/items"]);
    for (key, documented) in [("/", "/internal"), ("/items", "/internal/items")] {
        assert_eq!(
            edge_forwarded_path("/", "/internal/", true, key),
            documented
        );
    }
}

/// The public path the spec import of the supported Edge releases composes for
/// an exported key.
fn edge_composed_path(public_path: &str, key: &str) -> String {
    if key == "/" {
        public_path.to_owned()
    } else {
        format!("{}{key}", public_path.trim_end_matches('/'))
    }
}

/// Whether Edge's prefix router (`find_prefix_match_indexed`) routes a path to
/// the proxy: a listen path ending in `/` is a literal prefix, so `/api/`
/// routes `/api/` and below but never the bare `/api`.
fn edge_routes(public_path: &str, path: &str) -> bool {
    if public_path.ends_with('/') {
        path.starts_with(public_path)
    } else {
        path == public_path || path.starts_with(&format!("{public_path}/"))
    }
}

/// With a slash-suffixed `public_path` and stripping disabled, Edge
/// answers 404 for the bare public path and forwards the slash-suffixed one
/// whole. So the slash-suffixed root route exports as `/` and round-trips like
/// nested operations, for a root and a non-root service base path, and the
/// bare one is refused, with advice that does not point at the 404 route
/// (#389).
#[test]
fn openapi_export_maps_the_root_route_of_a_slash_suffixed_public_path() {
    let dir = tempfile::tempdir().unwrap();
    for (label, base, prefix) in [
        ("root-base", "/", "/api"),
        ("base", "/internal/", "/internal/api"),
    ] {
        let slash = format!("{prefix}/");
        let nested = format!("{prefix}/summary");
        let name = format!("slash-public-{label}");
        let (output, out) = export_paths(
            dir.path(),
            &name,
            "/api/",
            base,
            false,
            &[slash.as_str(), nested.as_str()],
        );
        assert_eq!(code(&output), 0, "{name}: {}", stderr(&output));
        let written = read_json(&out);
        assert_eq!(written["servers"][0]["url"], "/api/", "{name}");
        let mut keys: Vec<&str> = written["paths"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["/", "/summary"], "{name}");
        for (key, public, documented) in [
            ("/", "/api/", slash.as_str()),
            ("/summary", "/api/summary", nested.as_str()),
        ] {
            let composed = edge_composed_path("/api/", key);
            assert_eq!(composed, public, "{name}");
            assert!(edge_routes("/api/", &composed), "{name}");
            assert_eq!(
                edge_forwarded_path("/api/", base, false, key),
                documented,
                "{name}"
            );
        }

        // The bare root route is refused, alone and beside the other one.
        for (case, paths) in [
            ("bare", vec![prefix]),
            ("both", vec![slash.as_str(), prefix]),
        ] {
            let name = format!("slash-public-{label}-{case}");
            let (output, out) = export_paths(dir.path(), &name, "/api/", base, false, &paths);
            assert_eq!(code(&output), 3, "{name}: {}", stderr(&output));
            let message = stderr(&output);
            assert!(
                message.contains(&format!("{prefix:?} cannot be exported"))
                    && message.contains(&format!(
                        "forwards it to {slash:?}. Serve the operation at that path instead"
                    ))
                    && message.contains("remove the trailing '/' from api.public_path"),
                "{name}: {message}"
            );
            assert!(!out.exists(), "{name}: nothing is written");
        }

        // Without the trailing slash the bare root is routed and exports as
        // `/`, which is the manifest the refusal suggests.
        let name = format!("slashless-public-{label}-root");
        let (output, out) = export_paths(dir.path(), &name, "/api", base, false, &[prefix]);
        assert_eq!(code(&output), 0, "{name}: {}", stderr(&output));
        assert!(read_json(&out)["paths"].get("/").is_some(), "{name}");
        let composed = edge_composed_path("/api", "/");
        assert_eq!(composed, "/api", "{name}");
        assert!(edge_routes("/api", &composed), "{name}");
        assert_eq!(
            edge_forwarded_path("/api", base, false, "/"),
            prefix,
            "{name}"
        );
    }
    // The router model agrees with the reported proxy: `/api/` never
    // routes the bare `/api`.
    assert!(!edge_routes("/api/", "/api"));
}

/// The root route of a slash-suffixed `public_path` can be an agent tool and
/// the target of a Path Item `$ref`, and `--check` accepts the export.
#[test]
fn openapi_export_keeps_a_tool_and_an_alias_of_a_slash_suffixed_root_route() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = std::fs::read_to_string(fixture("openapi/orders-api.toml")).unwrap();
    let manifest = |agents: bool| -> String {
        let line = |line: &str| match line.split(" = ").next() {
            Some("public_path") => "public_path = \"/api/\"\n".to_owned(),
            Some("service_base_path") => "service_base_path = \"/internal/\"\n".to_owned(),
            Some("strip_public_path") => "strip_public_path = false\n".to_owned(),
            Some("endpoint_path") => "endpoint_path = \"/api/mcp\"\n".to_owned(),
            Some("enabled") => format!("enabled = {agents}\n"),
            _ => format!("{line}\n"),
        };
        fixture.lines().map(line).collect()
    };
    let input = serde_json::json!({
        "openapi": "3.1.0",
        "info": { "title": "Orders", "version": "1" },
        "paths": {
            "/internal/api/": { "get": {
                "operationId": "get_index",
                "summary": "Returns the index.",
                "x-ferrum-mcp": { "expose": true },
                "responses": { "200": { "description": "OK" } }
            } },
            "/internal/api/index": { "$ref": "#/paths/~1internal~1api~1" }
        }
    });
    // The alias would be a second tool of the same name, so it is exported
    // without agent tools.
    let mut tool = input.clone();
    let paths = tool["paths"].as_object_mut().unwrap();
    paths.remove("/internal/api/index");
    for (name, document, agents) in [("tool", tool, true), ("alias", input, false)] {
        let manifest = write(dir.path(), &format!("{name}.toml"), &manifest(agents));
        let input = write(dir.path(), &format!("{name}.json"), &document.to_string());
        let out = dir.path().join(format!("{name}.out.json"));
        let args = [
            "openapi",
            "export",
            "--input",
            &input,
            "--manifest",
            &manifest,
            "--output",
            out.to_str().unwrap(),
        ];
        let output = run(&args);
        assert_eq!(code(&output), 0, "{name}: {}", stderr(&output));
        let check = run(&[&args[..], &["--check"]].concat());
        assert_eq!(code(&check), 0, "{name}: {}", stderr(&check));
        let written = read_json(&out);
        assert_eq!(
            written["paths"]["/"]["get"]["operationId"], "get_index",
            "{name}"
        );
        if agents {
            assert_eq!(
                written["x-ferrum-mcp"]["include"]["operations"],
                serde_json::json!(["get_index"])
            );
        } else {
            assert_eq!(written["paths"]["/index"]["$ref"], "#/paths/~1");
        }
    }
}

#[test]
fn openapi_export_rewrites_path_item_refs_when_stripping_and_refuses_other_stripped_refs() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = write(
        dir.path(),
        "strip.toml",
        "schema = \"ferrum.service_manifest\"\nschema_version = \"1.0\"\n[service]\nname = \"review-api\"\n[api]\npublic_path = \"/public\"\nservice_base_path = \"/internal/\"\nstrip_public_path = true\n[upstream]\nhost = \"127.0.0.1\"\nport = 8080\nscheme = \"http\"\n",
    );
    let export = |name: &str, document: &str| {
        let input = write(dir.path(), &format!("{name}.json"), document);
        let out = dir.path().join(format!("{name}.out.json"));
        let output = run(&[
            "openapi",
            "export",
            "--input",
            &input,
            "--manifest",
            &manifest,
            "--output",
            out.to_str().unwrap(),
        ]);
        (output, out)
    };

    // The alias Path Item $ref follows its key to the stripped spelling,
    // with no agent metadata anywhere (#224).
    let (output, out) = export(
        "alias",
        r##"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{"/internal/items":{"get":{"responses":{"200":{"description":"OK"}}}},"/internal/alias":{"$ref":"#/paths/~1internal~1items"}}}"##,
    );
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let written = read_json(&out);
    assert_eq!(written["paths"]["/alias"]["$ref"], "#/paths/~1items");
    assert!(written["paths"].get("/items").is_some());

    // A stripped-key reference in any other position refuses the export
    // (exit 3) and names the reference, instead of writing a broken doc.
    let (output, out) = export(
        "other",
        r##"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{"/internal/items":{"get":{"responses":{"200":{"description":"OK","content":{"application/json":{"schema":{"$ref":"#/paths/~1internal~1items"}}}}}}}}}"##,
    );
    assert_eq!(code(&output), 3, "{}", stderr(&output));
    assert!(
        stderr(&output).contains("#/paths/~1internal~1items"),
        "{}",
        stderr(&output)
    );
    assert!(!out.exists(), "no document is written on refusal");

    // Percent-encoded spellings of the same reference refuse too: the
    // fragment decodes before segmenting (RFC 6901 section 6).
    for (name, reference) in [
        ("encoded-paths", "#/%70aths/~1internal~1items"),
        ("encoded-slash", "#/paths/~1internal~1items%2Fget"),
    ] {
        let document = format!(
            r##"{{"openapi":"3.1.0","info":{{"title":"t","version":"1"}},"paths":{{"/internal/items":{{"get":{{"responses":{{"200":{{"description":"OK","content":{{"application/json":{{"schema":{{"$ref":"{reference}"}}}}}}}}}}}}}}}}"##
        );
        let (output, out) = export(name, &document);
        assert_eq!(code(&output), 3, "{name}: {}", stderr(&output));
        assert!(!out.exists(), "{name}: no document is written on refusal");
    }
}

/// A rewritten Path Item `$ref` can name a new key that is spelled like
/// another original key (`/api/api/items` becomes `/api/items`). It is
/// exported and still selects the operation it selected in the input;
/// stale references elsewhere are still refused (#391).
#[test]
fn openapi_export_keeps_a_rewritten_alias_whose_new_key_matches_an_original_key() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = write(
        dir.path(),
        "nested.toml",
        "schema = \"ferrum.service_manifest\"\nschema_version = \"1.0\"\n[service]\nname = \"orders-api\"\nversion = \"0.1.0\"\n[api]\npublic_path = \"/orders-api\"\nservice_base_path = \"/api/\"\nstrip_public_path = true\n[upstream]\nhost = \"127.0.0.1\"\nport = 8080\nscheme = \"http\"\n[health]\npath = \"/readyz\"\n[gateway]\nnamespace = \"ferrum\"\ncorrelation_id = true\n",
    );
    let export = |name: &str, document: &str| {
        let input = write(dir.path(), &format!("{name}.json"), document);
        let out = dir.path().join(format!("{name}.out.json"));
        let output = run(&[
            "openapi",
            "export",
            "--input",
            &input,
            "--manifest",
            &manifest,
            "--output",
            out.to_str().unwrap(),
        ]);
        (output, out)
    };
    // The alias resolves to the "Nested OK" operation both when the plain
    // key is `/api/items` (whose new key `/items` frees `/api/items`) and in
    // the control, where it is `/api/normal`.
    for (name, plain, plain_key) in [
        ("issue", "/api/items", "/items"),
        ("control", "/api/normal", "/normal"),
    ] {
        let document = format!(
            r##"{{"openapi":"3.1.0","info":{{"title":"Orders","version":"1"}},"paths":{{"{plain}":{{"get":{{"responses":{{"200":{{"description":"OK"}}}}}}}},"/api/api/items":{{"get":{{"responses":{{"200":{{"description":"Nested OK"}}}}}}}},"/api/alias":{{"$ref":"#/paths/~1api~1api~1items"}}}}}}"##
        );
        let (output, out) = export(name, &document);
        assert_eq!(code(&output), 0, "{name}: {}", stderr(&output));
        let written = read_json(&out);
        assert_eq!(
            written["paths"]["/alias"]["$ref"], "#/paths/~1api~1items",
            "{name}"
        );
        let target = written
            .pointer("/paths/~1api~1items/get/responses/200/description")
            .unwrap();
        assert_eq!(target, "Nested OK", "{name}");
        assert_eq!(
            written["paths"][plain_key]["get"]["responses"]["200"]["description"], "OK",
            "{name}"
        );
    }

    // A reference elsewhere that names the original `/api/items` is stale,
    // even though the alias above was rewritten to the same spelling.
    let (output, out) = export(
        "stale",
        r##"{"openapi":"3.1.0","info":{"title":"Orders","version":"1"},"paths":{"/api/items":{"get":{"responses":{"200":{"description":"OK"}}}},"/api/api/items":{"get":{"responses":{"200":{"description":"Nested OK","content":{"application/json":{"schema":{"$ref":"#/paths/~1api~1items"}}}}}}},"/api/alias":{"$ref":"#/paths/~1api~1api~1items"}}}"##,
    );
    assert_eq!(code(&output), 3, "{}", stderr(&output));
    assert!(
        stderr(&output).contains("#/paths/~1api~1items"),
        "{}",
        stderr(&output)
    );
    assert!(!out.exists(), "no document is written on refusal");

    // A Path Item `$ref` the export does not rewrite (percent-encoded) and
    // that names a stripped key is still refused.
    let (output, out) = export(
        "encoded-alias",
        r##"{"openapi":"3.1.0","info":{"title":"Orders","version":"1"},"paths":{"/api/items":{"get":{"responses":{"200":{"description":"OK"}}}},"/api/api/items":{"get":{"responses":{"200":{"description":"Nested OK"}}}},"/api/alias":{"$ref":"#/%70aths/~1api~1api~1items"}}}"##,
    );
    assert_eq!(code(&output), 3, "{}", stderr(&output));
    assert!(
        stderr(&output).contains("#/%70aths/~1api~1api~1items"),
        "{}",
        stderr(&output)
    );
    assert!(!out.exists(), "no document is written on refusal");
}

/// A small valid artifact can contain many renamed paths and references to
/// one unchanged path. Checking each reference must not scan all renames.
#[test]
fn openapi_stripped_reference_checks_scale_to_many_unchanged_targets() {
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let manifest = write(
        dir.path(),
        "strip.toml",
        "schema = \"ferrum.service_manifest\"\nschema_version = \"1.0\"\n[service]\nname = \"review-api\"\n[api]\npublic_path = \"/public\"\nservice_base_path = \"/internal/\"\nstrip_public_path = true\n[upstream]\nhost = \"127.0.0.1\"\nport = 8080\nscheme = \"http\"\n",
    );
    // The unchanged target is a `paths` extension: every path key under a
    // non-root service base path is renamed or refused (#306).
    let mut paths = serde_json::Map::new();
    paths.insert("x-target".into(), serde_json::json!({}));
    for index in 0..100_000 {
        paths.insert(
            format!("/internal/p{index}"),
            serde_json::json!({ "$ref": "#/paths/x-target" }),
        );
    }
    let document = serde_json::json!({
        "openapi": "3.1.0",
        "info": { "title": "t", "version": "1" },
        "paths": paths,
        "x-references": [
            { "$dynamicRef": "#/%70aths/x-target" },
            { "operationRef": "#/paths/x-target/get" }
        ]
    })
    .to_string();
    assert!(document.len() < 16 * 1024 * 1024);
    let input = write(dir.path(), "input.json", &document);
    let out = dir.path().join("out.json");

    for check in [false, true] {
        let mut command = bin();
        command
            .args([
                "openapi",
                "export",
                "--input",
                &input,
                "--manifest",
                &manifest,
            ])
            .arg("--output")
            .arg(&out)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if check {
            command.arg("--check");
        }
        let mut child = command.spawn().unwrap();
        // A generous process deadline, rather than a microbenchmark: reap a
        // regressed export instead of leaving it consuming the CI runner.
        let deadline = Instant::now() + Duration::from_secs(60);
        let output = loop {
            if child.try_wait().unwrap().is_some() {
                break child.wait_with_output().unwrap();
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("stripped reference checking did not finish within 60 s (check={check})");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(code(&output), 0, "check={check}: {}", stderr(&output));
    }
    let written = read_json(&out);
    assert_eq!(written["paths"].as_object().unwrap().len(), 100_001);
    assert_eq!(written["paths"]["/p0"]["$ref"], "#/paths/x-target");
    assert!(written["paths"].get("/internal/p0").is_none());
}

#[test]
fn openapi_refusal_keeps_all_reference_kinds_and_pointer_decoding() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = write(
        dir.path(),
        "strip.toml",
        "schema = \"ferrum.service_manifest\"\nschema_version = \"1.0\"\n[service]\nname = \"review-api\"\n[api]\npublic_path = \"/public\"\nservice_base_path = \"/internal/\"\nstrip_public_path = true\n[upstream]\nhost = \"127.0.0.1\"\nport = 8080\nscheme = \"http\"\n",
    );
    for keyword in ["$ref", "$dynamicRef", "operationRef"] {
        for reference in [
            "#/paths/~1internal~1a~0b",
            "#/%70aths/~1internal~1a~0b%2Fget",
        ] {
            let document = serde_json::json!({
                "openapi": "3.1.0",
                "info": { "title": "t", "version": "1" },
                "paths": { "/internal/a~b": {} },
                "x-references": [{ (keyword): reference }]
            });
            let input = write(dir.path(), "input.json", &document.to_string());
            let out = dir.path().join("out.json");
            let output = bin()
                .args([
                    "openapi",
                    "export",
                    "--input",
                    &input,
                    "--manifest",
                    &manifest,
                ])
                .arg("--output")
                .arg(&out)
                .output()
                .unwrap();
            assert_eq!(code(&output), 3, "{keyword}: {}", stderr(&output));
            assert!(stderr(&output).contains(reference));
            assert!(!out.exists());
        }
    }
}

fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// `[agents]` becomes the document-level `x-ferrum-mcp`, and exposed
/// operations get their method's default annotations. The result is the
/// snapshot CI submits to Ferrum Edge `POST /api-specs`
/// (`UPDATE_SNAPSHOTS=1` regenerates it).
#[test]
fn openapi_export_stamps_agent_tool_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("openapi.json");
    let input = fixture("openapi/orders-api.input.json");
    let manifest = fixture("openapi/orders-api.toml");
    let snapshot = fixture("openapi/orders-api.openapi.json");
    let output = run(&[
        "openapi",
        "export",
        "--input",
        &input,
        "--manifest",
        &manifest,
        "--output",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::copy(&out, &snapshot).unwrap();
    }
    let document = read_json(&out);
    assert_eq!(document, read_json(Path::new(&snapshot)));

    let extension = &document["x-ferrum-mcp"];
    let operations = serde_json::json!(["create_order", "get_order", "list_orders"]);
    assert_eq!(extension["include"]["operations"], operations);
    assert_eq!(extension["namespace"], "orders");
    assert_eq!(extension["endpoint"]["path"], "/shop/mcp");
    let paths = &document["paths"];
    let list = &paths["/orders"]["get"]["x-ferrum-mcp"]["annotations"];
    assert_eq!(list, &serde_json::json!({ "readOnlyHint": true }));
    // The declared hint stays; the method's default is added.
    let create = &paths["/orders"]["post"]["x-ferrum-mcp"]["annotations"];
    let hints = serde_json::json!({ "destructiveHint": false, "readOnlyHint": false });
    assert_eq!(create, &hints);
    // Undeclared and hidden operations are not touched.
    for path in ["/orders/{id}", "/orders/{id}/status"] {
        let operation = paths[path].get("delete").unwrap_or(&paths[path]["get"]);
        assert!(operation.get("x-ferrum-mcp").is_none(), "{path}");
    }
    assert_eq!(
        paths["/orders/{id}/receipt"]["get"]["x-ferrum-mcp"],
        serde_json::json!({ "expose": false })
    );

    // The committed snapshot is current.
    let check = run(&[
        "openapi",
        "export",
        "--input",
        &input,
        "--manifest",
        &manifest,
        "--output",
        &snapshot,
        "--check",
    ]);
    assert_eq!(code(&check), 0, "{}", stderr(&check));
    assert!(!stderr(&check).contains("warning"), "{}", stderr(&check));

    // A hand-written `x-ferrum-mcp: true` without `include` is valid for
    // Edge but publishes the undeclared GET operations: a warning.
    let mut document = read_json(Path::new(&input));
    document["x-ferrum-mcp"] = true.into();
    let input = write(dir.path(), "hand-written.json", &document.to_string());
    let output = run(&[
        "openapi",
        "export",
        "--input",
        &input,
        "--output",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let warning = stderr(&output);
    assert!(
        warning.contains("warning: `x-ferrum-mcp` has no `include`"),
        "{warning}"
    );
    assert!(
        warning.contains("paths./orders/{id}/status.get"),
        "{warning}"
    );
}

/// Breaks the agent-tool fixture in one of the ways the export refuses and
/// returns the expected problem, or `None` past the last case.
fn break_agent_tools(case: usize, document: &mut serde_json::Value) -> Option<&'static str> {
    match case {
        0 => {
            let get = &mut document["paths"]["/orders/{id}"]["get"];
            get.as_object_mut().unwrap().remove("operationId");
            Some("paths./orders/{id}.get is exposed to agents but has no operationId")
        }
        1 => {
            let get = &mut document["paths"]["/orders"]["get"];
            let get = get.as_object_mut().unwrap();
            get.remove("summary");
            get.remove("description");
            get["x-ferrum-mcp"] = serde_json::json!({ "expose": true });
            Some("paths./orders.get is exposed to agents but has no description")
        }
        2 => {
            let body = &mut document["paths"]["/orders"]["post"]["requestBody"];
            body["content"] = serde_json::json!({ "application/xml": {} });
            Some("paths./orders.post takes a request body with no JSON media type")
        }
        3 => {
            document["paths"]["/orders/{id}"]["head"] = serde_json::json!({
                "operationId": "probe_order",
                "summary": "Probe an order.",
                "responses": { "200": { "description": "OK" } },
                "x-ferrum-mcp": { "expose": true }
            });
            Some("paths./orders/{id}.head cannot be exposed to agents")
        }
        4 => {
            let get = &mut document["paths"]["/orders/{id}"]["get"];
            get["x-ferrum-mcp"]["readOnly"] = true.into();
            Some("has the unknown key \"readOnly\"")
        }
        5 => {
            document["x-ferrum-mcp"] = true.into();
            Some("already sets a document-level `x-ferrum-mcp`")
        }
        6 => {
            document["x-ferrum-validate"] = true.into();
            Some("cannot be combined with `x-ferrum-validate`")
        }
        7 => {
            for index in 0..256 {
                document["paths"][format!("/r{index}")] = serde_json::json!({ "get": {
                    "operationId": format!("r{index}"),
                    "summary": "One of many.",
                    "x-ferrum-mcp": { "expose": true }
                }});
            }
            Some("selects 259 operations; Edge publishes at most 256")
        }
        8 => {
            let tool = &mut document["paths"]["/orders"]["post"]["x-ferrum-mcp"];
            tool["annotations"]["readOnlyHint"] = true.into();
            Some("paths./orders.post changes state but claims `readOnlyHint: true`")
        }
        9 => {
            let cancel = &mut document["paths"]["/orders/{id}"]["delete"];
            cancel["x-ferrum-mcp"] = serde_json::json!({
                "expose": true,
                "description": "Cancel one of the caller's orders",
                "annotations": { "destructiveHint": false }
            });
            Some("paths./orders/{id}.delete is a DELETE but claims `destructiveHint: false`")
        }
        _ => None,
    }
}

/// Metadata Ferrum Edge would reject, or that an agent could not use, fails
/// the export (and `--check`) with exit 3 and writes nothing.
#[test]
fn openapi_export_refuses_unsafe_agent_tool_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = fixture("openapi/orders-api.toml");
    let fixture_input = fixture("openapi/orders-api.input.json");
    let original = read_json(Path::new(&fixture_input));
    for case in 0.. {
        let mut document = original.clone();
        let Some(expected) = break_agent_tools(case, &mut document) else {
            break;
        };
        let input = write(dir.path(), "input.json", &document.to_string());
        let out = dir.path().join("openapi.json");
        let output = run(&[
            "openapi",
            "export",
            "--input",
            &input,
            "--manifest",
            &manifest,
            "--output",
            out.to_str().unwrap(),
        ]);
        assert_eq!(code(&output), 3, "{expected}: {}", stderr(&output));
        assert!(stderr(&output).contains(expected), "{}", stderr(&output));
        assert!(!out.exists(), "{expected}: nothing is written");
    }

    // `--check` reports the problem as invalid input, not as drift.
    let mut document = original.clone();
    document["paths"]["/orders"]["post"]["requestBody"]["content"] = serde_json::json!({});
    let input = write(dir.path(), "input.json", &document.to_string());
    let snapshot = fixture("openapi/orders-api.openapi.json");
    let check = run(&[
        "openapi",
        "export",
        "--input",
        &input,
        "--manifest",
        &manifest,
        "--output",
        &snapshot,
        "--check",
    ]);
    assert_eq!(code(&check), 3, "{}", stderr(&check));

    // Without a manifest, a hand-written document-level extension is checked
    // as Edge reads it: a state-changing operation selected only by a tag is
    // refused.
    let mut document = original;
    document["x-ferrum-mcp"] = serde_json::json!({ "include": { "tags": ["orders"] } });
    document["paths"]["/orders/{id}"]["delete"]["tags"] = serde_json::json!(["orders"]);
    let input = write(dir.path(), "input.json", &document.to_string());
    let out = dir.path().join("openapi.json");
    let output = run(&[
        "openapi",
        "export",
        "--input",
        &input,
        "--output",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code(&output), 3, "{}", stderr(&output));
    let expected = "paths./orders/{id}.delete changes state and is selected only by tag";
    assert!(stderr(&output).contains(expected), "{}", stderr(&output));
}

/// A key under `paths` that does not start with `/` is not a path. An
/// operation there is refused by name, in export and `--check`, and its
/// `servers` are not read as an operation's.
#[test]
fn openapi_export_refuses_operations_under_keys_that_are_not_paths() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = fixture("openapi/orders-api.toml");
    let mut document = read_json(Path::new(&fixture("openapi/orders-api.input.json")));
    let variables: serde_json::Map<String, serde_json::Value> = (0..12)
        .map(|level| {
            let default = format!("{{v{:02}}}", level + 1).repeat(10);
            (
                format!("v{level:02}"),
                serde_json::json!({ "default": default }),
            )
        })
        .collect();
    document["paths"]["x-note"] = serde_json::json!({ "get": {
        "operationId": "note",
        "summary": "Not a path.",
        "servers": [{ "url": "/{v00}", "variables": variables }],
        "responses": { "200": { "description": "OK" } }
    } });
    let input = write(dir.path(), "input.json", &document.to_string());
    let out = dir.path().join("openapi.json");
    let args = [
        "openapi",
        "export",
        "--input",
        &input,
        "--manifest",
        &manifest,
        "--output",
        out.to_str().unwrap(),
    ];
    for output in [run(&args), run(&[&args[..], &["--check"]].concat())] {
        assert_eq!(code(&output), 3, "{}", stderr(&output));
        assert!(
            stderr(&output).contains("paths.x-note holds an operation"),
            "{}",
            stderr(&output)
        );
    }
    assert!(!out.exists(), "nothing is written");
}

/// Ferrum Edge lays the fields beside a Path Item `$ref` over the referenced
/// Path Item, so the export reads an operation or `servers` there like any
/// other, also when it renames the paths and their references (#407).
#[test]
fn openapi_export_reads_fields_beside_a_path_item_reference() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = std::fs::read_to_string(fixture("openapi/orders-api.toml"))
        .unwrap()
        .replace(
            "service_base_path = \"/\"",
            "service_base_path = \"/internal/\"",
        );
    assert!(manifest.contains("/internal/"));
    let manifest = write(dir.path(), "manifest.toml", &manifest);
    let operation = |id: &str| {
        serde_json::json!({
            "operationId": id,
            "summary": format!("The {id} operation."),
            "x-ferrum-mcp": { "expose": true },
            "responses": { "200": { "description": "OK" } }
        })
    };
    let input = serde_json::json!({
        "openapi": "3.1.0",
        "info": { "title": "Orders", "version": "1" },
        "paths": {
            "/internal/orders": { "get": operation("list_orders") },
            "/internal/archive": {
                "$ref": "#/paths/~1internal~1orders",
                "servers": [{ "url": "/" }],
                "get": operation("list_archive"),
                "delete": operation("delete_archive")
            }
        }
    });
    let export = |name: &str, document: &serde_json::Value| {
        let input = write(dir.path(), &format!("{name}.json"), &document.to_string());
        let out = dir.path().join(format!("{name}.out.json"));
        let args = [
            "openapi",
            "export",
            "--input",
            &input,
            "--manifest",
            &manifest,
            "--output",
            out.to_str().unwrap(),
        ];
        let exported = run(&args);
        let check = run(&[&args[..], &["--check"]].concat());
        assert_eq!(code(&exported), code(&check), "{name}: {}", stderr(&check));
        (exported, out)
    };

    let (output, out) = export("overlay", &input);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let written = read_json(&out);
    assert_eq!(
        written["x-ferrum-mcp"]["include"]["operations"],
        serde_json::json!(["delete_archive", "list_archive", "list_orders"])
    );
    let archive = &written["paths"]["/archive"];
    assert_eq!(archive["$ref"], "#/paths/~1orders");
    assert!(archive.get("servers").is_none(), "{archive}");
    assert_eq!(
        archive["delete"]["x-ferrum-mcp"]["annotations"],
        serde_json::json!({ "readOnlyHint": false, "destructiveHint": true })
    );

    let mut understated = input.clone();
    understated["paths"]["/internal/archive"]["delete"]["x-ferrum-mcp"]["annotations"] =
        serde_json::json!({ "readOnlyHint": true });
    let mut duplicate = input.clone();
    duplicate["paths"]["/internal/archive"]["delete"]["operationId"] = "list_orders".into();
    let mut overlapping = input.clone();
    overlapping["paths"]["/internal/mcp/x"] = serde_json::json!({
        "$ref": "#/components/pathItems/Empty",
        "post": { "responses": { "200": { "description": "OK" } } }
    });
    overlapping["components"] = serde_json::json!({ "pathItems": { "Empty": {} } });
    let mut elsewhere = input.clone();
    elsewhere["paths"]["/internal/archive"]["servers"] = serde_json::json!([{ "url": "/v2" }]);
    for (name, document, expected) in [
        (
            "understated",
            understated,
            "paths./archive.delete changes state but claims `readOnlyHint: true`",
        ),
        ("duplicate", duplicate, "share operationId \"list_orders\""),
        ("overlapping", overlapping, "paths./mcp/x.post is served at"),
        ("servers", elsewhere, "declares `servers` that differ"),
    ] {
        let (output, out) = export(name, &document);
        assert_eq!(code(&output), 3, "{name}: {}", stderr(&output));
        assert!(
            stderr(&output).contains(expected),
            "{name}: {}",
            stderr(&output)
        );
        assert!(!out.exists(), "{name}: nothing is written");
    }
}

/// `openapi export --check` reads the existing output only up to the
/// output limit (64 MiB); a larger file is drift.
#[test]
fn openapi_check_refuses_oversized_outputs_with_exit_4() {
    let dir = tempfile::tempdir().unwrap();
    let input = write(
        dir.path(),
        "raw.json",
        r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{}}"#,
    );
    let oversized = dir.path().join("openapi.json");
    std::fs::write(&oversized, vec![b' '; 64 * 1024 * 1024 + 1]).unwrap();
    let output = run(&[
        "openapi",
        "export",
        "--input",
        &input,
        "--output",
        oversized.to_str().unwrap(),
        "--check",
    ]);
    assert_eq!(code(&output), 4, "{}", stderr(&output));
    assert!(stderr(&output).contains("is larger than 67108864 bytes"));
}

/// Devices and FIFOs report a length of `0`; reading one would never end.
#[cfg(unix)]
#[test]
fn openapi_check_refuses_special_outputs_with_exit_4() {
    let dir = tempfile::tempdir().unwrap();
    let input = write(
        dir.path(),
        "raw.json",
        r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{}}"#,
    );
    let fifo = dir.path().join("openapi.fifo");
    let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success());
    for output_path in [PathBuf::from("/dev/zero"), fifo] {
        let output = run(&[
            "openapi",
            "export",
            "--input",
            &input,
            "--output",
            output_path.to_str().unwrap(),
            "--check",
        ]);
        assert_eq!(code(&output), 4, "{}", stderr(&output));
        assert!(stderr(&output).contains("is not a regular file"));
    }
}

/// A stand-in for `cargo` that ignores its arguments and runs `body`.
#[cfg(unix)]
fn fake_cargo(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// The document printed by the project binary is bounded like `--input`
/// (#183): a binary that prints without end, or a finite document over
/// 16 MiB, is refused with exit 3 instead of being buffered.
#[cfg(unix)]
#[test]
fn openapi_export_bounds_the_binary_output() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "Cargo.toml", "[package]\nname = \"x\"\n");
    let out = dir.path().join("openapi.json");
    // Each export must finish within the deadline; a regression is killed
    // and fails the test instead of exhausting the runner.
    let export = |cargo: &Path| {
        let child = bin()
            .env("CARGO", cargo)
            .args(["openapi", "export", "--project"])
            .arg(dir.path())
            .arg("--output")
            .arg(&out)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(child.wait_with_output());
        });
        match rx.recv_timeout(std::time::Duration::from_secs(60)) {
            Ok(output) => output.unwrap(),
            Err(_) => {
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
                panic!("openapi export did not finish within 60 s");
            }
        }
    };

    // A valid, finite document just over the limit is refused too.
    let large = fake_cargo(
        dir.path(),
        "large",
        "printf '%s' '{\"openapi\":\"3.1.0\",\"info\":{\"title\":\"t\",\"version\":\"1\"},\"paths\":{},\"x-pad\":\"'\n\
         head -c 16777216 /dev/zero | tr '\\0' a\n\
         printf '\"}'",
    );
    let output = export(&large);
    assert_eq!(code(&output), 3, "{}", stderr(&output));
    assert!(stderr(&output).contains("printed more than 16777216 bytes"));
    assert!(!out.exists());

    // A producer far past the limit (64 MiB, finite, so a regression fails
    // the assertions instead of exhausting the runner) is cut off too.
    let flood = fake_cargo(dir.path(), "flood", "yes '{}' | head -c 67108864");
    let output = export(&flood);
    assert_eq!(code(&output), 3, "{}", stderr(&output));
    assert!(
        stderr(&output).contains("printed more than 16777216 bytes"),
        "{}",
        stderr(&output)
    );
    assert!(!out.exists());

    let document = r#"{"openapi":"3.1.0","info":{"title":"t","version":"1"},"paths":{}}"#;
    let small = fake_cargo(dir.path(), "small", &format!("printf '%s' '{document}'"));
    let output = export(&small);
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    let written: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!(written["openapi"], "3.1.0");

    let failing = fake_cargo(dir.path(), "failing", "exit 7");
    let output = export(&failing);
    assert_eq!(code(&output), 1, "{}", stderr(&output));
    assert!(stderr(&output).contains("failed"), "{}", stderr(&output));
}

#[test]
fn new_rejects_unsafe_names_and_targets() {
    for name in [
        "Bad",
        "1abc",
        "a--b",
        "trailing-",
        "fn",
        "std",
        "ferrum-alloy",
        "has space",
        "../escape",
        "",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let output = bin()
            .current_dir(dir.path())
            .args(["new", name])
            .output()
            .unwrap();
        assert_eq!(code(&output), 3, "name {name:?}: {}", stderr(&output));
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("keep.txt"), "user file").unwrap();
    let output = run(&["new", "svc", "--path", dir.path().to_str().unwrap()]);
    assert_eq!(code(&output), 3);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("keep.txt")).unwrap(),
        "user file"
    );

    #[cfg(unix)]
    {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let output = run(&["new", "svc", "--path", link.to_str().unwrap()]);
        assert_eq!(code(&output), 3, "symlink targets are refused");
        assert!(std::fs::read_dir(&real).unwrap().next().is_none());
    }
}

/// Names Cargo cannot load as the generated project's targets fail before
/// anything is written, and the accepted controls load with
/// `cargo metadata` (#390).
#[test]
fn new_refuses_names_cargo_cannot_load() {
    for (name, with) in [
        ("deps", None),
        ("examples", None),
        ("incremental", None),
        ("build", None),
        ("openapi", Some("openapi")),
        // Names of the generated project's dependencies and modules (#428).
        ("serde-json", None),
        ("http-body-util", None),
        ("url", Some("http-client")),
        ("auth", Some("jwt")),
        ("db", Some("postgres")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut args = vec!["new", name];
        if let Some(with) = with {
            args.extend(["--with", with]);
        }
        let output = bin().current_dir(dir.path()).args(&args).output().unwrap();
        assert_eq!(code(&output), 3, "{name} {with:?}: {}", stderr(&output));
        assert!(
            std::fs::read_dir(dir.path()).unwrap().next().is_none(),
            "{name} {with:?}: nothing is created"
        );
    }

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let dir = tempfile::tempdir().unwrap();
    for (name, with) in [("orders-api", &["openapi"][..]), ("openapi", &[][..])] {
        let target = generate(dir.path(), name, with);
        let loaded = Command::new(&cargo)
            .args([
                "metadata",
                "--offline",
                "--no-deps",
                "--format-version",
                "1",
                "--manifest-path",
                target.join("Cargo.toml").to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            loaded.status.success(),
            "{name} {with:?}: {}",
            String::from_utf8_lossy(&loaded.stderr)
        );
    }
}

fn generate(dir: &Path, name: &str, with: &[&str]) -> PathBuf {
    let target = dir.join(name);
    let alloy = repo().join("crates/ferrum-alloy");
    let mut args = vec![
        "new".to_owned(),
        name.to_owned(),
        "--path".to_owned(),
        target.to_string_lossy().into_owned(),
        "--alloy-path".to_owned(),
        alloy.to_string_lossy().into_owned(),
    ];
    if !with.is_empty() {
        args.push("--with".into());
        args.push(with.join(","));
    }
    let output = bin().args(&args).output().unwrap();
    assert_eq!(code(&output), 0, "{}", stderr(&output));
    target
}

#[test]
fn new_alloy_rev_resolves_branches_tags_and_commit_ids() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = dir.path().join("alloy-fixture");
    std::fs::create_dir_all(fixture.join("src")).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(&fixture)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let initialized = Command::new("git")
        .args(["init", "--quiet", "--initial-branch=main"])
        .arg(&fixture)
        .status()
        .unwrap();
    assert!(initialized.success());
    git(&["config", "user.name", "Alloy CLI test"]);
    git(&["config", "user.email", "alloy-cli-test@example.invalid"]);
    std::fs::write(
        fixture.join("Cargo.toml"),
        "[package]\nname = \"ferrum-alloy\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    std::fs::write(fixture.join("src/lib.rs"), "pub fn fixture() {}\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "fixture"]);
    git(&["tag", "v0.1.0"]);
    let commit = git(&["rev-parse", "HEAD"]);
    let abbreviated = &commit[..7];
    let selectors = [
        ("--alloy-branch", "main", "branch"),
        ("--alloy-tag", "v0.1.0", "tag"),
        ("--alloy-rev", commit.as_str(), "rev"),
        ("--alloy-rev", abbreviated, "rev"),
    ];
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    // A file URL with forward slashes: a Windows path's backslashes would be read as
    // TOML escapes inside the generated dependency string.
    let fixture_path = fixture.to_string_lossy().replace('\\', "/");
    let fixture_url = if fixture_path.starts_with('/') {
        format!("file://{fixture_path}")
    } else {
        format!("file:///{fixture_path}")
    };
    let default_target = dir.path().join("generated-default");
    let default_output = bin()
        .args([
            "new",
            "fixture-default",
            "--path",
            default_target.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(code(&default_output), 0, "{}", stderr(&default_output));
    let default_dependency = read(&default_target, "Cargo.toml");
    let default_dependency = default_dependency
        .lines()
        .find(|line| line.starts_with("ferrum-alloy = "))
        .unwrap();
    assert!(default_dependency.contains("branch = \"main\""));

    for (index, (option, value, selector)) in selectors.iter().enumerate() {
        let target = dir.path().join(format!("generated-{index}"));
        let output = bin()
            .args([
                "new",
                &format!("fixture-{index}"),
                "--path",
                target.to_str().unwrap(),
                option,
                value,
            ])
            .output()
            .unwrap();
        assert_eq!(code(&output), 0, "{}", stderr(&output));

        let generated = read(&target, "Cargo.toml");
        let dependency = generated
            .lines()
            .find(|line| line.starts_with("ferrum-alloy = "))
            .unwrap();
        assert!(
            dependency.contains(&format!("{selector} = ")),
            "{dependency}"
        );
        assert_eq!(
            ["branch", "tag", "rev"]
                .iter()
                .filter(|key| dependency.contains(&format!("{key} = ")))
                .count(),
            1,
            "{dependency}"
        );
        let dependency =
            dependency.replace("https://github.com/ferrum-edge/ferrum-alloy", &fixture_url);
        let manifest = format!(
            "[package]\nname = \"fixture-{index}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{dependency}\n"
        );
        std::fs::write(target.join("Cargo.toml"), manifest).unwrap();

        let resolved = Command::new(&cargo)
            .args([
                "metadata",
                "--format-version",
                "1",
                "--manifest-path",
                target.join("Cargo.toml").to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            resolved.status.success(),
            "{selector} {value:?} did not resolve: {}",
            String::from_utf8_lossy(&resolved.stderr)
        );
    }
}

#[test]
fn new_alloy_rev_rejects_named_refs_and_conflicting_selectors() {
    let named_ref = run(&["new", "fixture", "--alloy-rev", "main"]);
    assert_eq!(code(&named_ref), 3, "{}", stderr(&named_ref));
    assert!(stderr(&named_ref).contains("--alloy-branch or --alloy-tag"));

    let conflicting = run(&[
        "new",
        "fixture",
        "--alloy-branch",
        "main",
        "--alloy-tag",
        "v0.1.0",
    ]);
    assert_eq!(code(&conflicting), 2, "{}", stderr(&conflicting));
}

#[test]
fn new_generates_a_complete_project() {
    let dir = tempfile::tempdir().unwrap();
    let target = generate(dir.path(), "orders-api", &["openapi", "edge"]);
    for file in [
        "Cargo.toml",
        "src/main.rs",
        "src/lib.rs",
        "src/bin/openapi.rs",
        "tests/api.rs",
        "tests/openapi.rs",
        "alloy.toml",
        "ferrum-service.toml",
        "README.md",
        ".gitignore",
        ".github/workflows/ci.yml",
    ] {
        let text =
            std::fs::read_to_string(target.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(!text.contains("{{"), "{file} has an unreplaced placeholder");
    }
    let cargo = std::fs::read_to_string(target.join("Cargo.toml")).unwrap();
    assert!(
        cargo.contains(r#"features = ["openapi", "edge"]"#),
        "{cargo}"
    );
    assert!(
        std::fs::read_to_string(target.join("src/main.rs"))
            .unwrap()
            .contains(".openapi(&orders_api::openapi())")
    );
    // OpenAPI projects publish their declared agent tools.
    let manifest = std::fs::read_to_string(target.join("ferrum-service.toml")).unwrap();
    assert!(
        manifest.contains("\n[agents]\nenabled = true\n"),
        "{manifest}"
    );
    // The generated config and manifest pass the tool's own validation.
    let check = run(&[
        "check",
        "--config",
        target.join("alloy.toml").to_str().unwrap(),
        "--no-env",
    ]);
    assert_eq!(code(&check), 0, "{}", stdout(&check));
    let export = run(&[
        "edge",
        "export",
        "--manifest",
        target.join("ferrum-service.toml").to_str().unwrap(),
    ]);
    assert_eq!(code(&export), 0, "{}", stderr(&export));
}

fn read(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
}

#[test]
fn new_generates_database_auth_and_client_starters() {
    let dir = tempfile::tempdir().unwrap();
    let with = ["openapi", "postgres", "jwt", "http-client"];
    let target = generate(dir.path(), "notes-api", &with);
    for file in [
        "src/db.rs",
        "src/auth.rs",
        "src/upstream.rs",
        "tests/db.rs",
        "tests/auth.rs",
        "tests/upstream.rs",
        "tests/upstream_logs.rs",
        "migrations/0001_create_notes.sql",
    ] {
        assert!(!read(&target, file).contains("{{"), "{file}");
    }
    let cargo = read(&target, "Cargo.toml");
    let features = r#"features = ["openapi", "postgres", "jwt", "http-client"]"#;
    assert!(cargo.contains(features), "{cargo}");
    assert!(cargo.contains(r#"default-run = "notes-api""#), "{cargo}");
    // Starters that share a dev-dependency declare it once.
    assert_eq!(cargo.matches("tracing-subscriber").count(), 1, "{cargo}");
    // reqwest's error text can include the URL, so failed upstream calls
    // log only a fixed failure kind.
    let upstream = read(&target, "src/upstream.rs");
    assert!(
        upstream.contains("error.kind = failure_kind(error)"),
        "{upstream}"
    );
    assert!(!upstream.contains("%error"), "{upstream}");
    let lib = read(&target, "src/lib.rs");
    let modules = "pub mod auth;\npub mod db;\npub mod upstream;\n";
    assert!(lib.contains(modules), "{lib}");
    let main = read(&target, "src/main.rs");
    for expected in [
        "use notes_api::{auth, db, upstream};",
        "postgres::migrate(&pool, &db::MIGRATOR)",
        "Some(\"migrate\") => true,",
        "app = app.router(routes).openapi(&document);",
    ] {
        assert!(main.contains(expected), "{expected}: {main}");
    }
    let ci = read(&target, ".github/workflows/ci.yml");
    assert!(ci.contains("TEST_DATABASE_URL"), "{ci}");
    assert!(ci.contains("cargo test -- --include-ignored"), "{ci}");
    let readme = read(&target, "README.md");
    assert!(readme.contains("cargo run -- migrate"), "{readme}");
    let alloy = read(&target, "alloy.toml");
    // Commented out: the selected Alloy may predate the key and reject it.
    assert!(alloy.contains("\n# ping_after_idle_ms = 1000\n"), "{alloy}");
    // The generated configuration passes the tool's own validation.
    let config = target.join("alloy.toml").to_string_lossy().into_owned();
    let check = run(&["check", "--config", &config, "--no-env"]);
    assert_eq!(code(&check), 0, "{}", stdout(&check));

    // Each starter also stands alone.
    for (with, module) in [
        ("postgres", "db"),
        ("jwt", "auth"),
        ("http-client", "upstream"),
    ] {
        let target = generate(dir.path(), &format!("only-{module}"), &[with]);
        let main = read(&target, "src/main.rs");
        let import = format!("use only_{module}::{module};");
        assert!(main.contains(&import), "{main}");
        assert!(target.join(format!("src/{module}.rs")).is_file());
        // Without OpenAPI there is nothing to offer to agents.
        assert!(!read(&target, "ferrum-service.toml").contains("[agents]"));
    }
}

/// Compiles and tests generated projects. Slow; CI runs it with `--ignored`.
#[test]
#[ignore = "builds generated projects with cargo; run with --ignored"]
fn generated_projects_build_and_pass_their_tests() {
    let dir = tempfile::tempdir().unwrap();
    for (name, with) in [
        ("plain-api", vec![]),
        ("documented-api", vec!["openapi"]),
        ("postgres-api", vec!["postgres"]),
        ("jwt-api", vec!["jwt"]),
        ("client-api", vec!["http-client"]),
        (
            "starters-api",
            vec!["openapi", "postgres", "jwt", "http-client"],
        ),
        // Names that only collide with other integrations' code (#428).
        ("url", vec!["jwt"]),
        ("auth", vec!["http-client"]),
        ("postgres", vec![]),
        // Features without template code of their own.
        ("features-api", vec!["otel", "edge", "tls"]),
    ] {
        let target = generate(dir.path(), name, &with);
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status = Command::new(&cargo)
            .args(["test", "--quiet"])
            .current_dir(&target)
            .env("CARGO_TARGET_DIR", dir.path().join("target"))
            .status()
            .unwrap();
        assert!(status.success(), "{name}: cargo test failed");
        // The generated project's own CI runs clippy with -D warnings.
        let status = Command::new(&cargo)
            .args(["clippy", "--quiet", "--all-targets", "--", "-D", "warnings"])
            .current_dir(&target)
            .env("CARGO_TARGET_DIR", dir.path().join("target"))
            .status()
            .unwrap();
        assert!(status.success(), "{name}: cargo clippy -D warnings failed");
        let status = Command::new(&cargo)
            .args(["fmt", "--all", "--", "--check"])
            .current_dir(&target)
            .status()
            .unwrap();
        assert!(
            status.success(),
            "{name}: generated code is not rustfmt-clean"
        );
        // With a database (the CI `generator` job has its own service
        // container), also run the generated tests that need one.
        let database = std::env::var_os("FERRUM_ALLOY_TEST_DATABASE_URL");
        if let Some(url) = database.filter(|_| with.contains(&"postgres")) {
            let status = Command::new(&cargo)
                .args(["test", "--quiet", "--", "--include-ignored"])
                .current_dir(&target)
                .env("CARGO_TARGET_DIR", dir.path().join("target"))
                .env("TEST_DATABASE_URL", url)
                .status()
                .unwrap();
            assert!(status.success(), "{name}: database tests failed");
        }
        if with.contains(&"openapi") {
            let output = bin()
                .current_dir(&target)
                .env("CARGO_TARGET_DIR", dir.path().join("target"))
                .args(["openapi", "export", "--manifest", "ferrum-service.toml"])
                .output()
                .unwrap();
            assert_eq!(code(&output), 0, "{}", stderr(&output));
            let document: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(target.join("openapi.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(document["servers"][0]["url"], format!("/{name}"));
            assert!(document["paths"]["/items/{id}"].is_object());
            // `get_item` is the template's one agent tool, read-only.
            let extension = &document["x-ferrum-mcp"];
            assert_eq!(extension["include"]["operations"][0], "get_item");
            assert_eq!(extension["namespace"], name);
            let tool = &document["paths"]["/items/{id}"]["get"]["x-ferrum-mcp"];
            assert_eq!(tool["annotations"]["readOnlyHint"], true);
            let check = bin()
                .current_dir(&target)
                .env("CARGO_TARGET_DIR", dir.path().join("target"))
                .args([
                    "openapi",
                    "export",
                    "--manifest",
                    "ferrum-service.toml",
                    "--check",
                ])
                .output()
                .unwrap();
            assert_eq!(code(&check), 0, "{}", stderr(&check));
        }
        // The JWT tests pin the algorithm they sign with, so switching
        // alloy.toml to an issuer's algorithm does not break them.
        if with.contains(&"jwt") {
            let config = read(&target, "alloy.toml");
            let config = config.replace("\"ES256\"", "\"RS256\"");
            assert!(config.contains(r#"algorithms = ["RS256"]"#), "{config}");
            std::fs::write(target.join("alloy.toml"), config).unwrap();
            let status = Command::new(&cargo)
                .args(["test", "--quiet", "--test", "auth"])
                .current_dir(&target)
                .env("CARGO_TARGET_DIR", dir.path().join("target"))
                .status()
                .unwrap();
            assert!(status.success(), "{name}: tests broke on RS256");
        }
    }
}

#[test]
fn generated_code_is_rustfmt_clean_for_short_and_long_names() {
    let dir = tempfile::tempdir().unwrap();
    for (name, with) in [
        ("ab", vec![]),
        ("ab-documented", vec!["openapi"]),
        (
            "a-rather-long-service-name-that-changes-line-widths",
            vec![],
        ),
        (
            "a-rather-long-service-name-that-changes-line-widths-oa",
            vec!["openapi"],
        ),
        // The longest name `new` accepts (63 bytes).
        (
            "a-service-name-at-the-sixty-three-byte-limit-for-new-projects-x",
            vec!["openapi"],
        ),
        (
            "z-service-name-at-the-sixty-three-byte-limit-for-new-projects-x",
            vec![],
        ),
        ("ab-starters", vec!["postgres", "jwt", "http-client"]),
        ("ab-oa-db", vec!["openapi", "postgres"]),
        (
            "a-rather-long-service-name-that-changes-line-widths-st",
            vec!["openapi", "postgres", "jwt", "http-client"],
        ),
    ] {
        let target = generate(dir.path(), name, &with);
        let mut files = Vec::new();
        for sub in ["src", "src/bin", "tests"] {
            if let Ok(entries) = std::fs::read_dir(target.join(sub)) {
                for entry in entries {
                    let path = entry.unwrap().path();
                    if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                        files.push(path);
                    }
                }
            }
        }
        let output = Command::new("rustfmt")
            .args(["--edition", "2024", "--check"])
            .args(&files)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}
