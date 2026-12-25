//! What Alloy writes for its two shared v1 contracts validates against their
//! JSON Schemas: reports from `diagnose --write-report` (#436) and service
//! manifests serialized as JSON (#431).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ferrum_alloy_edge::manifest::ServiceManifest;
use serde_json::{Value, json};

const REPORT_SCHEMA: &str = "contracts/diagnostics/diagnostic-report.v1.schema.json";
const MANIFEST_SCHEMA: &str = "contracts/ferrum-contracts/schemas/service-manifest/v1.schema.json";

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// Whether `text` matches `pattern`, for every pattern the two schemas use.
/// Any other panics, so a schema change cannot pass unchecked.
fn matches_pattern(pattern: &str, text: &str) -> bool {
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let lower_hex = |len: usize| {
        text.len() == len
            && text
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    // One to `max` ASCII letters, digits, or `extra`.
    let word = |max: usize, extra: &str| {
        (1..=max).contains(&text.len())
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
    };
    match pattern {
        r"^1\.[0-9]{1,4}$" => text
            .strip_prefix("1.")
            .is_some_and(|minor| (1..=4).contains(&minor.len()) && digits(minor)),
        r"^0*1(\.|$)" => text.split('.').next().unwrap().trim_start_matches('0') == "1",
        "^[0-9a-f]{32}$" => lower_hex(32),
        "^[0-9a-f]{16}$" => lower_hex(16),
        "^[A-Za-z0-9._:-]{1,64}$" => word(64, "._:-"),
        "^[A-Za-z0-9_-]{1,64}$" => word(64, "_-"),
        "^[a-z0-9][a-z0-9-]{0,62}$" => {
            word(63, "-") && !text.starts_with('-') && !text.bytes().any(|b| b.is_ascii_uppercase())
        }
        "^[a-zA-Z0-9][a-zA-Z0-9._-]*$" => {
            word(usize::MAX, "._-") && !text.starts_with(['.', '_', '-'])
        }
        "^[^/ @]+$" => !text.is_empty() && !text.contains(['/', ' ', '@']),
        "/$" => text.ends_with('/'),
        // `.` stops at a line break, which the control-character pattern
        // beside this one refuses anyway.
        r"^(?!.*//)(?!.*(?:^|/)\.{1,2}(?:/|$))/[^{}*~ ?#;%\\]*$" => {
            text.starts_with('/')
                && !text.contains("//")
                && !text.split('/').any(|segment| matches!(segment, "." | ".."))
                && !text.contains(['{', '}', '*', '~', ' ', '?', '#', ';', '%', '\\'])
        }
        r"^(?![\s\S]*[\x00-\x1F\x7F])" => !text.chars().any(|c| c.is_ascii_control()),
        r"^(?![\s\S]*[\x00-\x08\x0B\x0C\x0E-\x1F])" => !text
            .chars()
            .any(|c| c < ' ' && !matches!(c, '\t' | '\n' | '\r')),
        "^https?://[^/@]+(/.*)?$" => text
            .strip_prefix("https://")
            .or_else(|| text.strip_prefix("http://"))
            .is_some_and(|rest| {
                let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
                !authority.is_empty()
                    && !authority.contains('@')
                    && !path.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
            }),
        CLEARTEXT_PATTERN => text.starts_with("https://") || is_loopback_cleartext(text),
        other => panic!("unsupported schema pattern {other}"),
    }
}

/// `gateway.otel_endpoint`: cleartext only to a loopback IP literal.
const CLEARTEXT_PATTERN: &str = concat!(
    r"^(?:https://|http://(?:127(?:\.[0-9]{1,3}){3}|\[::1\])(?::[0-9]*)?(?:[/?#]|[",
    r"\u0009-\u000D\u0020\u0085\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000",
    r"]*(?![\s\S])))"
);

/// The `http://` half of [`CLEARTEXT_PATTERN`].
fn is_loopback_cleartext(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("http://") else {
        return false;
    };
    // The authority ends at `/`, `?`, `#`, or whitespace up to the end.
    let authority = match rest.find(['/', '?', '#']) {
        Some(end) => &rest[..end],
        None => rest.trim_end(),
    };
    let port = if let Some(port) = authority.strip_prefix("[::1]") {
        port
    } else {
        let end = authority.find(':').unwrap_or(authority.len());
        let (host, port) = authority.split_at(end);
        let octets: Vec<&str> = host.split('.').collect();
        let octet = |o: &&str| (1..=3).contains(&o.len()) && o.bytes().all(|b| b.is_ascii_digit());
        if octets.len() != 4 || octets[0] != "127" || !octets.iter().all(octet) {
            return false;
        }
        port
    };
    port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|digits| digits.bytes().all(|b| b.is_ascii_digit()))
}

fn is_type(value: &Value, name: &str) -> bool {
    match name {
        "array" => value.is_array(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "null" => value.is_null(),
        "number" => value.is_number(),
        "object" => value.is_object(),
        "string" => value.is_string(),
        other => panic!("unsupported schema type {other}"),
    }
}

fn valid(value: &Value, schema: &Value, root: &Value) -> bool {
    let mut errors = Vec::new();
    check(value, schema, root, "", &mut errors);
    errors.is_empty()
}

/// Collects where `value` breaks `schema`. A keyword this does not implement
/// panics, so a schema change cannot pass unchecked.
fn check(value: &Value, schema: &Value, root: &Value, path: &str, errors: &mut Vec<String>) {
    let object = value.as_object();
    let requires = |fields: &Value| {
        let fields = fields.as_array().unwrap();
        object.is_none_or(|o| fields.iter().all(|f| o.contains_key(f.as_str().unwrap())))
    };
    for (keyword, argument) in schema.as_object().unwrap() {
        let number = argument.as_f64();
        let ok = match keyword.as_str() {
            "$schema" | "$id" | "$defs" | "title" | "description" | "default" | "x-contract"
            | "then" => true,
            "$ref" => {
                let target = argument.as_str().unwrap().strip_prefix('#').unwrap();
                check(value, root.pointer(target).unwrap(), root, path, errors);
                true
            }
            "type" => match argument {
                Value::Array(names) => names.iter().any(|n| is_type(value, n.as_str().unwrap())),
                name => is_type(value, name.as_str().unwrap()),
            },
            "const" => value == argument,
            "enum" => argument.as_array().unwrap().contains(value),
            "minimum" => value.as_f64().is_none_or(|v| v >= number.unwrap()),
            "maximum" => value.as_f64().is_none_or(|v| v <= number.unwrap()),
            "minItems" => value
                .as_array()
                .is_none_or(|v| v.len() as f64 >= number.unwrap()),
            "maxItems" => value
                .as_array()
                .is_none_or(|v| v.len() as f64 <= number.unwrap()),
            "maxProperties" => object.is_none_or(|v| v.len() as f64 <= number.unwrap()),
            "maxLength" => value
                .as_str()
                .is_none_or(|v| v.chars().count() as f64 <= number.unwrap()),
            "pattern" => value
                .as_str()
                .is_none_or(|v| matches_pattern(argument.as_str().unwrap(), v)),
            "required" => requires(argument),
            "dependentRequired" => argument
                .as_object()
                .unwrap()
                .iter()
                .all(|(field, fields)| value.get(field).is_none() || requires(fields)),
            "allOf" => {
                for part in argument.as_array().unwrap() {
                    check(value, part, root, path, errors);
                }
                true
            }
            "anyOf" => argument
                .as_array()
                .unwrap()
                .iter()
                .any(|part| valid(value, part, root)),
            "if" => {
                if valid(value, argument, root) {
                    check(value, &schema["then"], root, path, errors);
                }
                true
            }
            "items" => {
                for (index, item) in value.as_array().into_iter().flatten().enumerate() {
                    check(item, argument, root, &format!("{path}/{index}"), errors);
                }
                true
            }
            "properties" => {
                for (name, member) in argument.as_object().unwrap() {
                    if let Some(found) = value.get(name) {
                        check(found, member, root, &format!("{path}/{name}"), errors);
                    }
                }
                true
            }
            "additionalProperties" => {
                let known = schema.get("properties").and_then(Value::as_object);
                for (name, member) in object.into_iter().flatten() {
                    if known.is_some_and(|known| known.contains_key(name)) {
                        continue;
                    }
                    let path = format!("{path}/{name}");
                    match argument {
                        Value::Bool(allowed) => {
                            if !allowed {
                                errors.push(format!("{path}: not declared"));
                            }
                        }
                        schema => check(member, schema, root, &path, errors),
                    }
                }
                true
            }
            other => panic!("unsupported schema keyword {other} at {path}"),
        };
        if !ok {
            errors.push(format!("{path}: {value} breaks {keyword} {argument}"));
        }
    }
}

fn schema_errors(value: &Value, schema: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    check(value, schema, schema, "", &mut errors);
    errors
}

/// The checker knows every pattern in both schemas, including those of
/// members no fixture has.
#[test]
fn the_checker_supports_every_schema_pattern() {
    fn visit(value: &Value, count: &mut usize) {
        match value {
            Value::Object(map) => {
                if let Some(Value::String(pattern)) = map.get("pattern") {
                    matches_pattern(pattern, "");
                    *count += 1;
                }
                map.values().for_each(|value| visit(value, count));
            }
            Value::Array(values) => values.iter().for_each(|value| visit(value, count)),
            _ => {}
        }
    }
    for schema in [REPORT_SCHEMA, MANIFEST_SCHEMA] {
        let mut count = 0;
        visit(&read_json(&repo(schema)), &mut count);
        assert!(count > 0, "{schema}");
    }
}

/// The checker refuses and admits what the manifest's patterns do.
#[test]
fn the_checker_enforces_the_manifest_patterns() {
    let schema = read_json(&repo(MANIFEST_SCHEMA));
    let base = read_json(&repo(
        "contracts/ferrum-contracts/fixtures/service-manifest/valid/agents-enabled.json",
    ));
    assert_eq!(schema_errors(&base, &schema), Vec::<String>::new());
    let long = "a".repeat(64);
    for (table, field, admitted, refused) in [
        (
            "service",
            "name",
            &["a", "0-a", &long[..63]][..],
            &["", "Orders", "-a", "a_b", &long][..],
        ),
        (
            "api",
            "public_path",
            &["/", "/a/b.c", "/a|b"],
            &[
                "a", "/a?b", "/a#b", "/a//b", "/a/../b", "/a/.", "/~a", "/a\n",
            ],
        ),
        (
            "api",
            "service_base_path",
            &["/", "/a/"],
            &["/a", "a/", "/{a}/"],
        ),
        (
            "upstream",
            "host",
            &["orders", "[::1]", "a\tb"],
            &["", "a/b", "a@b", "a b", "a\u{1}b"],
        ),
        (
            "gateway",
            "namespace",
            &["a", "A.b_c-d"],
            &["", ".a", "a/b"],
        ),
        (
            "gateway",
            "otel_endpoint",
            &[
                "https://otel",
                "https://otel:4318/v1/traces?a=b",
                "http://127.0.0.1:4318/v1",
                "http://[::1]",
                "http://127.0.0.1 ",
            ],
            &[
                "otel",
                "https://",
                "https://a@b/",
                "http://otel/",
                "http://127.0.0/",
                "http://127.0.0.1x/",
                "http://[::1]:a/",
                "https://a/\n",
            ],
        ),
        ("agents", "namespace", &["a_B-1"], &["", "a.b"]),
    ] {
        for (values, expected) in [(admitted, true), (refused, false)] {
            for value in values {
                let mut manifest = base.clone();
                manifest[table][field] = json!(value);
                let errors = schema_errors(&manifest, &schema);
                assert_eq!(errors.is_empty(), expected, "{table}.{field} {value:?}");
            }
        }
    }
}

fn diagnose(input: &Path, output: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ferrum-alloy"))
        .env_remove("FERRUM_ALLOY_DIAGNOSTICS_TOKEN")
        .env_remove("FERRUM_ALLOY_EDGE_DIAGNOSTICS_TOKEN")
        .arg("diagnose")
        .arg("--input")
        .arg(input)
        .arg("--write-report")
        .arg(output)
        .args(["--format", "json"])
        .output()
        .unwrap()
}

#[test]
fn written_reports_validate_against_the_v1_schema() {
    let schema = read_json(&repo(REPORT_SCHEMA));
    let dir = tempfile::tempdir().unwrap();
    let written = dir.path().join("out.json");
    let mut accepted = 0;
    for entry in std::fs::read_dir(repo("contracts/fixtures/reports")).unwrap() {
        let input = entry.unwrap().path();
        if input.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let _ = std::fs::remove_file(&written);
        let output = diagnose(&input, &written);
        assert_eq!(output.status.success(), written.exists(), "{input:?}");
        if written.exists() {
            accepted += 1;
            let errors = schema_errors(&read_json(&written), &schema);
            assert!(errors.is_empty(), "{input:?}: {errors:#?}");
        }
    }
    assert!(accepted >= 5, "{accepted}");
}

/// A version is accepted exactly when the schema's pattern admits it, and is
/// written back as it was read: a newer minor version is never relabeled.
#[test]
fn report_versions_follow_the_v1_schema() {
    let schema = read_json(&repo(REPORT_SCHEMA));
    let mut report = read_json(&repo(
        "contracts/fixtures/reports/unattributed-interval.json",
    ));
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.json");
    for (index, (version, admitted)) in [
        ("1.0", true),
        ("1.1234", true),
        ("01.0", false),
        ("001.1", false),
        ("0001.0", false),
        ("+1.0", false),
        ("1.12345", false),
        ("2.0", false),
    ]
    .into_iter()
    .enumerate()
    {
        report["schema_version"] = json!(version);
        // An unknown member of a newer minor version is kept, with its label.
        report["x-newer"] = json!({ "kept": true });
        assert_eq!(schema_errors(&report, &schema).is_empty(), admitted);
        std::fs::write(&input, report.to_string()).unwrap();
        let written = dir.path().join(format!("out-{index}.json"));
        let output = diagnose(&input, &written);
        assert_eq!(written.exists(), admitted, "{version}");
        if !admitted {
            assert_eq!(output.status.code(), Some(3), "{version}");
            continue;
        }
        assert_eq!(output.status.code(), Some(0), "{version}");
        let written = read_json(&written);
        assert_eq!(written["schema_version"], version);
        assert_eq!(written["x-newer"]["kept"], true);
        let errors = schema_errors(&written, &schema);
        assert!(errors.is_empty(), "{version}: {errors:#?}");
        let warned = String::from_utf8_lossy(&output.stdout).contains("newer than");
        assert_eq!(warned, version != "1.0", "{version}");
    }
}

fn manifests() -> Vec<(String, ServiceManifest)> {
    let mut manifests = Vec::new();
    for entry in std::fs::read_dir(repo("contracts/fixtures/manifests")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "toml") {
            let text = std::fs::read_to_string(&path).unwrap();
            let manifest = ServiceManifest::from_toml(&text).unwrap();
            manifests.push((path.display().to_string(), manifest));
        }
    }
    let agents = repo("contracts/fixtures/openapi/orders-api.toml");
    let text = std::fs::read_to_string(&agents).unwrap();
    let manifest = ServiceManifest::from_toml(&text).unwrap();
    manifests.push((agents.display().to_string(), manifest));
    assert!(manifests.len() >= 4);
    manifests
}

#[test]
fn serialized_manifests_validate_against_the_v1_schema() {
    let schema = read_json(&repo(MANIFEST_SCHEMA));
    for (name, manifest) in manifests() {
        let value = serde_json::to_value(&manifest).unwrap();
        let errors = schema_errors(&value, &schema);
        assert!(errors.is_empty(), "{name}: {errors:#?}");
        let reread: ServiceManifest = serde_json::from_value(value).unwrap();
        assert_eq!(reread, manifest, "{name}");
    }
}

/// Alloy 1.3.0 and older wrote every absent option as `null`.
#[test]
fn manifests_with_null_options_are_still_read() {
    let options: [(&str, &[&str]); 7] = [
        ("", &["health", "agents"]),
        ("/service", &["version", "description"]),
        ("/api", &["openapi"]),
        (
            "/upstream",
            &[
                "gateway_client_cert_path",
                "gateway_client_key_path",
                "server_ca_path",
            ],
        ),
        (
            "/gateway",
            &["proxy_id", "otel_endpoint", "otel_root_sampling_ratio"],
        ),
        ("/auth", &["mode"]),
        ("/agents", &["endpoint_path", "namespace"]),
    ];
    for (name, manifest) in manifests() {
        let mut value = serde_json::to_value(&manifest).unwrap();
        for (table, fields) in options {
            let Some(Value::Object(table)) = value.pointer_mut(table) else {
                continue;
            };
            for field in fields {
                table.entry(*field).or_insert(Value::Null);
            }
        }
        assert!(value.to_string().contains("null"), "{name}");
        let read: ServiceManifest = serde_json::from_value(value).unwrap();
        read.validate().unwrap();
        assert_eq!(read, manifest, "{name}");
    }
}

#[test]
fn manifest_versions_follow_the_v1_schema() {
    let schema = read_json(&repo(MANIFEST_SCHEMA));
    let (_, manifest) = manifests().remove(0);
    let mut value = serde_json::to_value(&manifest).unwrap();
    for (version, admitted) in [
        ("1.0", true),
        ("1", true),
        ("1.7", true),
        ("01.0", true),
        ("+1.0", false),
        ("-1.0", false),
        (" 1.0", false),
        ("2.0", false),
        ("11.0", false),
        ("", false),
    ] {
        value["schema_version"] = json!(version);
        assert_eq!(schema_errors(&value, &schema).is_empty(), admitted);
        let manifest: ServiceManifest = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(manifest.validate().is_ok(), admitted, "{version:?}");
    }
}
