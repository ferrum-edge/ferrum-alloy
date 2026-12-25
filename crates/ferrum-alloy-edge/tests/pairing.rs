//! The pinned Edge release must be the same everywhere it appears, and CI must
//! test every release in the support window.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ferrum_alloy_diagnostics::Finding;

fn repo(path: &str) -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path),
    )
    .unwrap()
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every regular file under `current`, relative to `root`. A symbolic link,
/// or any entry that is neither a regular file nor a directory, fails.
fn collect_files(root: &Path, current: &Path, files: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(current).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
        assert!(
            kind.is_dir() || kind.is_file(),
            "{} is neither a regular file nor a directory",
            path.display()
        );
        if kind.is_dir() {
            collect_files(root, &path, files);
        } else {
            // Joined one native component at a time: a `\` inside a Unix
            // file name stays part of that name instead of turning into a
            // separator that could alias a pinned path.
            let relative: Vec<String> = path
                .strip_prefix(root)
                .unwrap()
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect();
            files.insert(relative.join("/"));
        }
    }
}

fn differences(
    expected: &BTreeSet<String>,
    actual: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let missing = expected.difference(actual).cloned().collect();
    let extra = actual.difference(expected).cloned().collect();
    (missing, extra)
}

fn compatibility() -> serde_json::Value {
    serde_json::from_str(&repo("docs/compatibility.json")).unwrap()
}

fn image_digest(image: &str) -> &str {
    image.split_once('@').unwrap().1
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `vMAJOR.MINOR.PATCH`, the only Edge release tag shape CI accepts.
fn is_release_tag(text: &str) -> bool {
    let Some(version) = text.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<&str> = version.split('.').collect();
    let numeric = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    parts.len() == 3 && parts.into_iter().all(numeric)
}

/// Mirrors the shape check in ci.yml's `edge-support` job.
fn assert_entry_shape(edge: &serde_json::Value) {
    let release = edge["release"].as_str().unwrap();
    assert!(is_release_tag(release), "release {release}");
    let commit = edge["source_commit"].as_str().unwrap();
    assert!(is_lower_hex(commit, 40), "source_commit {commit}");
    let image = edge["image"].as_str().unwrap();
    let digest = image
        .strip_prefix("ferrumedge/ferrum-edge@sha256:")
        .unwrap_or_else(|| panic!("image {image} is not a ferrumedge/ferrum-edge digest"));
    assert!(is_lower_hex(digest, 64), "image {image}");
}

/// Every Edge image pin in `text` (the digest prefix followed by exactly 64
/// lowercase hex digits, so not a regex that describes one) names one of
/// `digests`.
fn assert_pins_only(file: &str, text: &str, digests: &[&str]) {
    const PIN: &str = "ferrumedge/ferrum-edge@sha256:";
    for (at, _) in text.match_indices(PIN) {
        let rest = &text[at + PIN.len()..];
        let hex_len = rest
            .bytes()
            .take_while(|&b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            .count();
        if hex_len != 64 {
            continue;
        }
        let pin = &rest[..64];
        assert!(
            digests
                .iter()
                .any(|digest| digest.strip_prefix("sha256:") == Some(pin)),
            "{file} pins an Edge image outside the support window: sha256:{pin}"
        );
    }
}

/// One row of the supported-release table in `docs/compatibility.md`.
fn docs_row(edge: &serde_json::Value) -> String {
    let release = edge["release"].as_str().unwrap();
    let commit = edge["source_commit"].as_str().unwrap();
    let image = edge["image"].as_str().unwrap();
    format!("| {release} | `{commit}` | `{image}` |")
}

#[test]
fn edge_pin_is_consistent() {
    let pairing = compatibility();
    let image = pairing["edge"]["image"].as_str().unwrap();
    let digest = image_digest(image);
    assert_eq!(
        pairing["edge"]["release"],
        ferrum_alloy_edge::contract::EDGE_RELEASE
    );
    assert_eq!(
        pairing["edge"]["source_commit"],
        ferrum_alloy_edge::contract::EDGE_SOURCE_COMMIT
    );
    for file in [
        "examples/edge-observability/Dockerfile",
        "docs/compatibility.md",
    ] {
        let text = repo(file);
        assert!(text.contains(digest), "{file} does not pin {digest}");
    }
    // The demo defaults to the contract baseline; CI overrides it per release.
    let dockerfile = repo("examples/edge-observability/Dockerfile");
    assert_pins_only("Dockerfile", &dockerfile, &[digest]);
    let collector = pairing["collector"]["image"].as_str().unwrap();
    assert!(dockerfile.contains(collector));
    // Hosted benchmark qualification and the regression gate run the same
    // pinned Collector.
    for file in [
        ".github/workflows/newbenchmark-only.yml",
        ".github/workflows/bench-gate.yml",
    ] {
        let bench = repo(file);
        assert!(
            bench.contains(&format!("COLLECTOR_IMAGE: {collector}\n")),
            "{file} does not pin {collector}"
        );
        assert_eq!(
            bench.matches("opentelemetry-collector").count(),
            1,
            "{file} references a second Collector image"
        );
    }
}

#[test]
fn ci_tests_every_supported_edge_release() {
    let pairing = compatibility();
    let tested = pairing["edge_support"]["tested"].as_array().unwrap();
    assert!(
        matches!(tested.len(), 1 | 2),
        "latest release, plus the previous one when within the support floor"
    );
    for edge in tested {
        assert_entry_shape(edge);
    }
    for key in ["release", "source_commit", "image"] {
        assert_eq!(tested[0][key], pairing["edge"][key], "{key}");
    }
    if tested.len() == 2 {
        assert_ne!(tested[0]["release"], tested[1]["release"]);
    }

    // CI reads its Edge matrix from compatibility.json, so the scheduled bump
    // (`.github/workflows/edge-bump.yml`) never has to edit a workflow.
    let ci = repo(".github/workflows/ci.yml");
    assert!(ci.contains("jq -ce '.edge_support.tested"));
    for pattern in [
        r#"test("^ferrumedge/ferrum-edge@sha256:[0-9a-f]{64}\\z")"#,
        r#"test("^v[0-9]+\\.[0-9]+\\.[0-9]+\\z")"#,
        r#"test("^[0-9a-f]{40}\\z")"#,
    ] {
        assert!(ci.contains(pattern), "ci.yml edge-support lacks {pattern}");
    }
    let matrix = "edge: ${{ fromJSON(needs.edge-support.outputs.tested) }}";
    assert_eq!(ci.matches(matrix).count(), 2, "edge-e2e and edge-config");
    assert_pins_only("ci.yml", &ci, &[]);

    let digests: Vec<&str> = tested
        .iter()
        .map(|edge| image_digest(edge["image"].as_str().unwrap()))
        .collect();

    let docs = repo("docs/compatibility.md");
    for edge in tested {
        let row = docs_row(edge);
        assert!(docs.contains(&row), "compatibility.md lacks {row}");
    }
    assert_pins_only("compatibility.md", &docs, &digests);
}

#[test]
fn gateway_error_tokens_match_the_diagnostics_catalog() {
    let catalog: Vec<&str> = ferrum_alloy_diagnostics::catalog::EDGE_GATEWAY_ERROR_TOKENS
        .iter()
        .map(|(token, _)| *token)
        .collect();
    assert_eq!(catalog, ferrum_alloy_edge::contract::GATEWAY_ERROR_TOKENS);
}

const PIN: &str = "contracts/ferrum-contracts/PIN";
/// The vendored directory; `PIN` rows are relative to it.
const VENDORED: &str = "contracts/ferrum-contracts/";
const LOCAL_SCHEMA: &str = "contracts/diagnostics/diagnostic-report.v1.schema.json";
const FINDING_FIXTURES: &str = "contracts/ferrum-contracts/fixtures/diagnostic-finding/valid/";

/// The release-specific `X-Gateway-Error` meanings pinned in
/// `contracts-edge-1.4.0`. They are
/// recorded here only to detect drift and are never rendered: rule
/// `alloy.r007` renders the version-neutral explanations in
/// `catalog::EDGE_GATEWAY_ERROR_TOKENS`, which must never narrow a token's
/// meaning because a header names no Edge version. A pin bump that changes a
/// meaning fails `gateway_error_tokens_match_the_pinned_vocabulary` until the
/// explanations are re-reviewed and this table is updated.
const PINNED_GATEWAY_ERROR_MEANINGS: &[(&str, &str)] = &[
    (
        "connection_failure",
        "Pre-wire connect-refused, DNS, TLS or pool failure (502), connect timeout (504; Edge #6770), or a pooled-transport (direct H2, native H3, HBONE, sidecar mTLS) DestinationRule maxConnections refusal before dialing (503; Edge #6771). From v1.2.0 also a dispatch-policy refusal recorded before any backend dial (502; Edge #7732). Also the token for every ErrorClass whose request_reached_wire is false.",
    ),
    (
        "backend_timeout",
        "Backend dispatch did not answer before its deadline (504). A route-total deadline is a backend timeout once send() begins, including TCP/TLS connection establishment; remote acceptance or receipt of request bytes is not implied. This clarifies existing behavior.",
    ),
    (
        "backend_error",
        "The backend returned a 5xx, or a post-wire 5xx had no more specific token. Also the metric label for an unclassified backend 5xx. Never used for a response that did not reach a backend.",
    ),
    (
        "circuit_breaker_open",
        "The circuit breaker for the backend was open; the request never reached a backend.",
    ),
    (
        "overload",
        "Gateway resource refusal: overload or drain reject_new_requests (503), or response-transformer output above the configured response ceiling (502).",
    ),
    ("config_stale", "Data-plane stale-config fence."),
    (
        "concurrency_limit",
        "adaptive_concurrency admission refused the request.",
    ),
    (
        "request_timeout",
        "A matched route rule's total request deadline (mesh_route_dispatch request_timeout_ms, Gateway API timeouts.request) expired before backend dispatch began: client upload, a gateway-local phase, admission, or retry backoff (504). The route timeout phase is before_dispatch or retry_backoff. Introduced in v0.9.8; v0.9.17 clarifies existing behavior.",
    ),
    (
        "loop_detected",
        "The received X-Ferrum-Hops count reached FERRUM_MAX_PROXY_HOPS; the gateway refuses before routing and contacts no backend. Only the refusing hop writes this token; an outer gateway relaying 508 uses backend_error. HTTP 508 is never retried, regardless of retryable_status_codes. Native gRPC returns trailers-only FAILED_PRECONDITION with no HTTP 5xx token; malformed hop fields return 400 or native gRPC INVALID_ARGUMENT with no token. The metrics label is reserved: this fence currently emits no transaction summary/error-class metric row.",
    ),
];

/// JSON Schema keywords `schema_errors` implements. `assert_supported_schema`
/// fails on any other keyword, so no constraint is silently ignored.
const SUPPORTED_SCHEMA_KEYWORDS: &[&str] = &[
    "$ref",
    "anyOf",
    "enum",
    "items",
    "minimum",
    "pattern",
    "properties",
    "required",
    "type",
];

/// Annotation keywords, which never affect validation.
const ANNOTATION_SCHEMA_KEYWORDS: &[&str] = &["$comment", "description", "title"];

/// JSON Schema types `has_type` implements.
const SCHEMA_TYPES: &[&str] = &[
    "array", "boolean", "integer", "null", "number", "object", "string",
];

/// The only `pattern` the Finding schema uses; `matches_pattern` implements it.
const OBSERVATION_ID_PATTERN: &str = "^[A-Za-z0-9._:-]{1,64}$";

fn repo_json(path: &str) -> serde_json::Value {
    serde_json::from_str(&repo(path)).unwrap()
}

fn pinned_json(path: &str) -> serde_json::Value {
    repo_json(&format!("contracts/ferrum-contracts/{path}"))
}

/// A parsed `contracts/ferrum-contracts/PIN` in the canonical consumer
/// format (ferrum-contracts `docs/consumer-pins.md`).
#[derive(Debug)]
struct Pin {
    tag: String,
    commit: String,
    edge_version: Option<String>,
    /// `(sha256, path relative to the vendored directory)`, sorted by path.
    rows: Vec<(String, String)>,
}

impl Pin {
    /// Every pinned file's path in this repository.
    fn repo_paths(&self) -> Vec<String> {
        self.rows
            .iter()
            .map(|(_, path)| format!("{VENDORED}{path}"))
            .collect()
    }
}

/// `contracts-edge-X.Y.Z`, optionally `-rN` with N from 2.
fn is_contracts_tag(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("contracts-edge-") else {
        return false;
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let (version, revision) = match rest.split_once("-r") {
        Some((version, revision)) => (version, Some(revision)),
        None => (rest, None),
    };
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts.into_iter().all(digits)
        && revision.is_none_or(|r| digits(r) && !r.starts_with('0') && r != "1")
}

/// A row path: `/`-separated segments of `[A-Za-z0-9._-]`, none empty, `.`
/// or `..`, and never `PIN` itself.
fn is_pin_path(path: &str) -> bool {
    path != "PIN"
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

/// Why `parse_pin` refused a `PIN`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PinError {
    /// A byte order mark or another non-ASCII byte.
    NotAscii,
    CarriageReturn,
    NoFinalNewline,
    /// Line 1 is not `tag contracts-edge-X.Y.Z[-rN]`.
    Tag,
    /// Line 2 is not `commit <40 lowercase hex>`.
    Commit,
    /// The optional `edge_version` line is not `vX.Y.Z`.
    EdgeVersion,
    /// A file row does not start with 64 lowercase hex digits.
    RowHash,
    /// The hash is not followed by exactly two spaces.
    RowSeparator,
    /// The path breaks the path rules (or names `PIN`).
    RowPath,
    /// A path is not strictly after the previous one (unsorted or duplicate).
    Order,
    NoRows,
}

/// Parses `PIN` strictly by line position: every line must match its
/// position in the format, and nothing is skipped.
fn parse_pin(bytes: &[u8]) -> Result<Pin, PinError> {
    if !bytes.is_ascii() {
        return Err(PinError::NotAscii);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| PinError::NotAscii)?;
    if text.contains('\r') {
        return Err(PinError::CarriageReturn);
    }
    let body = text.strip_suffix('\n').ok_or(PinError::NoFinalNewline)?;
    let mut lines = body.split('\n').peekable();
    let tag = lines
        .next()
        .and_then(|line| line.strip_prefix("tag "))
        .filter(|tag| is_contracts_tag(tag))
        .ok_or(PinError::Tag)?
        .to_owned();
    let commit = lines
        .next()
        .and_then(|line| line.strip_prefix("commit "))
        .filter(|commit| is_lower_hex(commit, 40))
        .ok_or(PinError::Commit)?
        .to_owned();
    let mut edge_version = None;
    if let Some(version) = lines
        .peek()
        .and_then(|line| line.strip_prefix("edge_version "))
    {
        if !is_release_tag(version) {
            return Err(PinError::EdgeVersion);
        }
        edge_version = Some(version.to_owned());
        lines.next();
    }
    let mut rows: Vec<(String, String)> = Vec::new();
    for line in lines {
        let hash = line
            .get(..64)
            .filter(|hash| is_lower_hex(hash, 64))
            .ok_or(PinError::RowHash)?;
        if line.get(64..66) != Some("  ") {
            return Err(PinError::RowSeparator);
        }
        let path = line
            .get(66..)
            .filter(|path| is_pin_path(path))
            .ok_or(PinError::RowPath)?;
        if let Some((_, previous)) = rows.last()
            && previous.as_str() >= path
        {
            return Err(PinError::Order);
        }
        rows.push((hash.to_owned(), path.to_owned()));
    }
    if rows.is_empty() {
        return Err(PinError::NoRows);
    }
    Ok(Pin {
        tag,
        commit,
        edge_version,
        rows,
    })
}

fn pin() -> Pin {
    let path = repo_root().join(PIN);
    let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
    assert!(kind.is_file(), "{PIN} is not a regular file");
    let bytes = std::fs::read(&path).unwrap();
    parse_pin(&bytes).unwrap_or_else(|error| panic!("{PIN}: {error:?}"))
}

/// The pinned valid Finding fixtures, by repository path.
fn finding_fixtures() -> Vec<String> {
    let fixtures: Vec<String> = pin()
        .repo_paths()
        .into_iter()
        .filter(|path| path.starts_with(FINDING_FIXTURES))
        .collect();
    assert!(!fixtures.is_empty(), "PIN has no valid Finding fixtures");
    fixtures
}

#[test]
fn ferrum_contracts_pin_matches_the_vendored_files() {
    let root = repo_root();
    let pin = pin();
    assert_eq!(pin.tag, "contracts-edge-1.4.0");
    assert_eq!(pin.commit, "8f10c57c3293cae0a578bc73a908a60deaeea2f6");
    // The Edge release this pin targets is the contract baseline.
    assert_eq!(
        pin.edge_version.as_deref(),
        Some(ferrum_alloy_edge::contract::EDGE_RELEASE)
    );

    // The tree first: the vendored root itself must be a real directory
    // (checked without following a link), and every entry under it a
    // regular file or directory, before any pinned file is opened.
    let vendored_root = root.join(VENDORED.trim_end_matches('/'));
    let root_kind = std::fs::symlink_metadata(&vendored_root)
        .unwrap()
        .file_type();
    assert!(
        root_kind.is_dir(),
        "{VENDORED} is not a real directory (a symbolic link is refused)"
    );
    let mut vendored_files = BTreeSet::new();
    collect_files(&vendored_root, &vendored_root, &mut vendored_files);
    vendored_files.remove("PIN");
    let pinned_paths: BTreeSet<String> = pin.rows.iter().map(|(_, path)| path.clone()).collect();
    let (missing, extra) = differences(&pinned_paths, &vendored_files);
    assert!(
        missing.is_empty(),
        "vendored files missing from PIN: {missing:?}"
    );
    assert!(
        extra.is_empty(),
        "vendored files absent from PIN: {extra:?}"
    );

    for (expected_hash, path) in &pin.rows {
        let bytes = std::fs::read(vendored_root.join(path)).unwrap();
        let actual_hash = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let actual_hash = actual_hash
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(
            expected_hash, &actual_hash,
            "pinned contract file changed: {path}"
        );
    }
}

/// The strict parse refuses every malformed `PIN` the canonical format
/// forbids, each for the reason its case names, and accepts the optional
/// `edge_version` header.
#[test]
fn pin_parser_refuses_every_malformed_line() {
    const A: &str = "a5c04514fa38df6b27182c142fcd7abcf9f0c8829a9f0a0b49e5cab80240e410";
    const B: &str = "05dfe77ea86095ac2478eae53a8c7d06b0c0b15d63d964fc4dfa206a6983b310";
    const COMMIT: &str = "d773575ae688a5c66f5a0b36949c52700d8a871c";
    const TAG: &str = "tag contracts-edge-1.1.0\n";
    let header = format!("{TAG}commit {COMMIT}\nedge_version v1.1.0\n");
    let valid = format!("{header}{A}  a-b/x.json\n{B}  a/x.json\n");
    let parsed = parse_pin(valid.as_bytes()).unwrap();
    assert_eq!(parsed.edge_version.as_deref(), Some("v1.1.0"));
    assert_eq!(parsed.rows.len(), 2);
    let without_edge = format!("tag contracts-edge-1.1.0-r2\ncommit {COMMIT}\n{A}  x.json\n");
    assert_eq!(
        parse_pin(without_edge.as_bytes()).unwrap().edge_version,
        None
    );
    // One row after the headers: the row alone decides.
    let one_row = |row: &str| format!("{header}{row}\n");
    assert!(parse_pin(one_row(&format!("{A}  x.json")).as_bytes()).is_ok());

    let upper = A.to_ascii_uppercase();
    for (case, text, expected) in [
        (
            "carriage returns",
            valid.replace('\n', "\r\n"),
            PinError::CarriageReturn,
        ),
        (
            "byte order mark",
            format!("\u{feff}{valid}"),
            PinError::NotAscii,
        ),
        (
            "no final newline",
            valid.trim_end().to_owned(),
            PinError::NoFinalNewline,
        ),
        (
            "blank line",
            valid.replace("v1.1.0\n", "v1.1.0\n\n"),
            PinError::RowHash,
        ),
        ("comment", format!("{valid}# note\n"), PinError::RowHash),
        (
            "unknown key",
            valid.replace("edge_version", "edge_release"),
            PinError::RowHash,
        ),
        ("repeated tag", format!("{valid}{TAG}"), PinError::RowHash),
        (
            "headers out of order",
            format!("commit {COMMIT}\n{TAG}{A}  x.json\n"),
            PinError::Tag,
        ),
        (
            "edge_version after a row",
            format!("{valid}edge_version v1.1.0\n"),
            PinError::RowHash,
        ),
        (
            "revision 1",
            valid.replacen(TAG, "tag contracts-edge-1.1.0-r1\n", 1),
            PinError::Tag,
        ),
        (
            "short commit",
            valid.replace(COMMIT, &COMMIT[..39]),
            PinError::Commit,
        ),
        (
            "bad edge_version",
            valid.replace("v1.1.0", "v1.1.0-rc.1"),
            PinError::EdgeVersion,
        ),
        (
            "uppercase hash",
            one_row(&format!("{upper}  x.json")),
            PinError::RowHash,
        ),
        (
            "short hash",
            one_row(&format!("{}  x.json", &A[..63])),
            PinError::RowHash,
        ),
        (
            "one space",
            one_row(&format!("{A} x.json")),
            PinError::RowSeparator,
        ),
        (
            "tab separator",
            one_row(&format!("{A}\t\tx.json")),
            PinError::RowSeparator,
        ),
        (
            "three spaces",
            one_row(&format!("{A}   x.json")),
            PinError::RowPath,
        ),
        (
            "trailing space",
            one_row(&format!("{A}  x.json ")),
            PinError::RowPath,
        ),
        ("PIN row", one_row(&format!("{A}  PIN")), PinError::RowPath),
        (
            "dot segment",
            one_row(&format!("{A}  a/../x.json")),
            PinError::RowPath,
        ),
        (
            "leading slash",
            one_row(&format!("{A}  /x.json")),
            PinError::RowPath,
        ),
        (
            "trailing slash",
            one_row(&format!("{A}  a/")),
            PinError::RowPath,
        ),
        (
            "empty segment",
            one_row(&format!("{A}  a//x.json")),
            PinError::RowPath,
        ),
        (
            "backslash",
            one_row(&format!("{A}  a\\x.json")),
            PinError::RowPath,
        ),
        (
            "unsorted",
            valid.replace("a-b/x.json", "b/x.json"),
            PinError::Order,
        ),
        (
            "duplicate",
            valid.replace("a-b/x.json", "a/x.json"),
            PinError::Order,
        ),
        ("no rows", header.clone(), PinError::NoRows),
    ] {
        assert_eq!(
            parse_pin(text.as_bytes()).err(),
            Some(expected),
            "{case}: {text:?}"
        );
    }
}

#[test]
fn rejection_phases_match_the_pinned_schema() {
    let schema = pinned_json("schemas/diagnostic-ref/v1.schema.json");
    let canonical: BTreeSet<String> =
        schema["$defs"]["Detail"]["properties"]["rejection_phase"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect();
    let local: BTreeSet<String> = ferrum_alloy_diagnostics::edge_record::REJECTION_PHASES
        .iter()
        .map(|phase| (*phase).to_owned())
        .collect();
    assert_eq!(canonical, local, "REJECTION_PHASES drifted from the pin");
}

#[test]
fn edge_diagnostic_ref_pattern_matches_the_pinned_schema() {
    let schema = pinned_json("schemas/diagnostic-ref/v1.schema.json");
    assert_eq!(
        ferrum_alloy_diagnostics::catalog::EDGE_DIAGNOSTIC_REF_PATTERN,
        schema["properties"]["ref"]["pattern"].as_str().unwrap()
    );
}

#[test]
fn gateway_error_tokens_match_the_pinned_vocabulary() {
    let errors = pinned_json("vocabularies/gateway-errors.json");
    assert_eq!(
        errors["edge_release"],
        ferrum_alloy_edge::contract::EDGE_RELEASE
    );
    let entries = errors["x_gateway_error_tokens"].as_array().unwrap();
    let canonical_tokens: BTreeSet<String> = entries
        .iter()
        .map(|entry| entry["token"].as_str().unwrap().to_owned())
        .collect();
    let edge_tokens: BTreeSet<String> = ferrum_alloy_edge::contract::GATEWAY_ERROR_TOKENS
        .iter()
        .map(|token| (*token).to_owned())
        .collect();
    let catalog_tokens: BTreeSet<String> =
        ferrum_alloy_diagnostics::catalog::EDGE_GATEWAY_ERROR_TOKENS
            .iter()
            .map(|(token, _)| (*token).to_owned())
            .collect();
    let (missing, extra) = differences(&canonical_tokens, &edge_tokens);
    assert!(
        missing.is_empty(),
        "Edge contract tokens missing: {missing:?}"
    );
    assert!(extra.is_empty(), "Edge contract tokens extra: {extra:?}");
    let (missing, extra) = differences(&canonical_tokens, &catalog_tokens);
    assert!(
        missing.is_empty(),
        "diagnostics catalog tokens missing: {missing:?}"
    );
    assert!(
        extra.is_empty(),
        "diagnostics catalog tokens extra: {extra:?}"
    );

    // Compared with the recorded pinned meanings, never with the rendered
    // catalog explanations, which stay version-neutral.
    let canonical_meanings: BTreeMap<&str, &str> = entries
        .iter()
        .map(|entry| {
            (
                entry["token"].as_str().unwrap(),
                entry["meaning"].as_str().unwrap(),
            )
        })
        .collect();
    let recorded_meanings: BTreeMap<&str, &str> =
        PINNED_GATEWAY_ERROR_MEANINGS.iter().copied().collect();
    assert!(
        canonical_meanings == recorded_meanings,
        "pinned X-Gateway-Error meanings changed: re-review catalog::EDGE_GATEWAY_ERROR_TOKENS (never narrow a meaning), then update PINNED_GATEWAY_ERROR_MEANINGS to {canonical_meanings:#?}"
    );
}

#[test]
fn released_gateway_diagnostic_headers_match_the_pinned_vocabulary() {
    let headers = pinned_json("vocabularies/gateway-headers.json");
    assert_eq!(
        headers["edge_release"],
        ferrum_alloy_edge::contract::EDGE_RELEASE
    );
    let canonical_headers: BTreeSet<String> = headers["headers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| {
            entry["role"] == "gateway_diagnostic" && entry["availability"] != "unreleased"
        })
        .map(|entry| entry["name"].as_str().unwrap().to_ascii_lowercase())
        .collect();
    let local_headers = BTreeSet::from([
        ferrum_alloy_edge::contract::GATEWAY_ERROR.to_owned(),
        ferrum_alloy_edge::contract::GATEWAY_UPSTREAM_STATUS.to_owned(),
        ferrum_alloy_edge::contract::DIAGNOSTIC_REF.to_owned(),
    ]);
    let (missing, extra) = differences(&canonical_headers, &local_headers);
    assert!(
        missing.is_empty(),
        "released gateway diagnostic headers missing locally: {missing:?}"
    );
    assert!(
        extra.is_empty(),
        "local gateway diagnostic headers not released in the pin: {extra:?}"
    );
}

/// #388: `docs/security.md` must not present a verified gateway's copy of
/// every assertion header as Edge's. Each `gateway_to_recipient` name (sent
/// only on ext-authz check requests) and `x-ferrum-peer-spiffe-id` (owned only
/// with `forward_identity`) is named in the paragraph that says so.
#[test]
fn security_doc_names_the_conditionally_owned_assertion_headers() {
    let doc = repo("docs/security.md");
    let caveat = doc
        .lines()
        .find(|line| line.contains("does not make a value trustworthy from a verified gateway"))
        .expect("docs/security.md explains which assertion headers Edge owns");
    let headers = pinned_json("vocabularies/gateway-headers.json");
    let recipient_only: Vec<&str> = headers["headers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| {
            entry["role"] == "gateway_assertion" && entry["direction"] == "gateway_to_recipient"
        })
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert!(!recipient_only.is_empty());
    for name in recipient_only {
        let short = name
            .strip_prefix("x-ferrum-source-")
            .map_or(name, |_| "x-ferrum-source-*");
        assert!(
            caveat.contains(short),
            "{name} is not described as recipient-only"
        );
    }
    assert!(caveat.contains("`x-ferrum-peer-spiffe-id` only on routes"));
    assert!(caveat.contains("forward_identity: true"));
    assert!(!doc.contains("forward_identity=true`; client copies stripped)"));
}

/// Every request header the pinned vocabulary marks `gateway_assertion`
/// (whatever its direction, so ext-authz recipient headers too) is one the
/// Edge policy strips from unverified peers, and nothing else is: a
/// re-vendored vocabulary that adds, drops, or renames one fails here until
/// `contract::GATEWAY_ASSERTION_HEADERS` (or its prefixes) is updated.
#[test]
fn gateway_assertion_headers_match_the_pinned_vocabulary() {
    use ferrum_alloy_edge::contract::{
        GATEWAY_ASSERTION_HEADER_PREFIXES, GATEWAY_ASSERTION_HEADERS, is_gateway_assertion_header,
    };
    let headers = pinned_json("vocabularies/gateway-headers.json");
    let assertions: Vec<&serde_json::Value> = headers["headers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["role"] == "gateway_assertion")
        .collect();
    let names = |kind: &str| -> BTreeSet<String> {
        assertions
            .iter()
            .filter(|entry| entry["match"] == kind)
            .map(|entry| entry["name"].as_str().unwrap().to_ascii_lowercase())
            .collect()
    };
    let canonical_exact = names("exact");
    let canonical_prefixes = names("prefix");
    assert_eq!(
        canonical_exact.len() + canonical_prefixes.len(),
        assertions.len(),
        "every gateway_assertion entry is an exact name or a prefix"
    );
    let local_exact: BTreeSet<String> = GATEWAY_ASSERTION_HEADERS
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let local_prefixes: BTreeSet<String> = GATEWAY_ASSERTION_HEADER_PREFIXES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let (missing, extra) = differences(&canonical_exact, &local_exact);
    assert!(
        missing.is_empty(),
        "gateway_assertion headers Alloy does not strip: {missing:?}"
    );
    assert!(
        extra.is_empty(),
        "stripped headers the pin does not assert: {extra:?}"
    );
    let (missing, extra) = differences(&canonical_prefixes, &local_prefixes);
    assert!(
        missing.is_empty(),
        "gateway_assertion prefixes Alloy does not strip: {missing:?}"
    );
    assert!(
        extra.is_empty(),
        "stripped prefixes the pin does not assert: {extra:?}"
    );
    // Matched as Edge matches them: any letter case, `_` read as `-`.
    for entry in &assertions {
        let name = entry["name"].as_str().unwrap();
        let name = if entry["match"] == "prefix" {
            format!("{name}role")
        } else {
            name.to_owned()
        };
        for spelling in [
            name.clone(),
            name.to_ascii_uppercase(),
            name.replace('-', "_"),
        ] {
            assert!(is_gateway_assertion_header(&spelling), "{spelling}");
        }
    }
    for name in [
        "x-request-id",
        "x-consumer",
        "x-geo-country-code",
        "x-ferrum-diagnostic-ref",
    ] {
        assert!(!is_gateway_assertion_header(name), "{name}");
    }
}

/// The `ferrum_owned` request namespaces Edge writes to backends (role
/// `ferrum_owned`, direction `gateway_to_backend`, today `x-path-param-`)
/// are stripped with the assertions (round 2 dsf F2).
#[test]
fn gateway_written_headers_match_the_pinned_vocabulary() {
    use ferrum_alloy_edge::contract::{GATEWAY_WRITTEN_HEADER_PREFIXES, is_gateway_written_header};
    let headers = pinned_json("vocabularies/gateway-headers.json");
    let canonical: BTreeSet<String> = headers["headers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| {
            entry["role"] == "ferrum_owned" && entry["direction"] == "gateway_to_backend"
        })
        .map(|entry| {
            assert_eq!(entry["match"], "prefix", "{entry}");
            entry["name"].as_str().unwrap().to_ascii_lowercase()
        })
        .collect();
    let local: BTreeSet<String> = GATEWAY_WRITTEN_HEADER_PREFIXES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let (missing, extra) = differences(&canonical, &local);
    assert!(
        missing.is_empty(),
        "gateway-written prefixes Alloy does not strip: {missing:?}"
    );
    assert!(
        extra.is_empty(),
        "stripped prefixes the pin does not list: {extra:?}"
    );
    for spelling in ["x-path-param-id", "X_Path_Param_Id", "X-PATH-PARAM-ORDER"] {
        assert!(is_gateway_written_header(spelling), "{spelling}");
    }
    assert!(!is_gateway_written_header("x-path-param"));
    assert!(
        is_gateway_written_header("x-geo-country"),
        "assertions are included"
    );
}

#[test]
fn external_authenticated_identity_is_not_a_consumer_identity_header() {
    let headers = pinned_json("vocabularies/gateway-headers.json");
    let external_identity = headers["headers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "X-Authenticated-Identity")
        .expect("Edge v0.9.15 publishes X-Authenticated-Identity");
    assert_eq!(external_identity["role"], "gateway_assertion");
    assert_eq!(external_identity["availability"], "v0.9.15");
    assert!(
        !ferrum_alloy_edge::contract::IDENTITY_HEADERS.contains(&"x-authenticated-identity"),
        "external authentication identity is not a mapped Consumer assertion"
    );
}

#[test]
fn forwarded_peer_spiffe_id_is_not_a_consumer_identity_header() {
    let headers = pinned_json("vocabularies/gateway-headers.json");
    let peer = headers["headers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "x-ferrum-peer-spiffe-id")
        .expect("Edge v0.9.19 publishes x-ferrum-peer-spiffe-id");
    assert_eq!(peer["availability"], "v0.9.19");
    assert_eq!(peer["direction"], "gateway_to_backend");
    assert!(
        !ferrum_alloy_edge::contract::IDENTITY_HEADERS.contains(&"x-ferrum-peer-spiffe-id"),
        "a forwarded mesh peer identity is not a mapped Consumer assertion"
    );
}

#[test]
fn diagnostic_reference_grammar_matches_the_pinned_vocabulary() {
    use ferrum_alloy_diagnostics::catalog;
    let headers = pinned_json("vocabularies/gateway-headers.json");
    let entry = headers["headers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "X-Ferrum-Diagnostic-Ref")
        .unwrap();
    assert_eq!(
        entry["values"]["pattern"].as_str().unwrap(),
        catalog::EDGE_DIAGNOSTIC_REF_PATTERN,
        "the pinned reference grammar changed: update catalog::is_edge_diagnostic_ref"
    );
    assert_eq!(
        catalog::EDGE_DIAGNOSTIC_REF_HEADER,
        ferrum_alloy_edge::contract::DIAGNOSTIC_REF
    );
}

#[test]
fn pinned_diagnostic_schema_and_finding_fixtures_match_alloy() {
    let root = repo_root();
    let local_schema = repo_json(LOCAL_SCHEMA);
    let pinned_schema = pinned_json("schemas/diagnostic-report/v1.schema.json");
    let pin = pin();
    let local_contract = &local_schema["x-contract"];
    let pinned_contract = &pinned_schema["x-contract"];
    for contract in [local_contract, pinned_contract] {
        assert_eq!(contract["status"], "implemented");
        assert_eq!(contract["owner"], "ferrum-edge/ferrum-alloy");
        assert!(
            contract["shared_status"]
                .as_str()
                .unwrap()
                .starts_with("EXISTING shared v1")
        );
    }
    // Both local and canonical provenance record Alloy's first release of the
    // unchanged v1 wire contract (`v0.1.0`), while `coordinated_release`
    // retains the original qualified owner commit.
    assert_eq!(local_contract["availability"], "released");
    assert_eq!(local_contract["released_in"], "v0.1.0");
    assert_eq!(
        local_contract["released_commit"],
        "c949978d7e90be33bac6a16e23744bcdd4ee3924"
    );
    assert_eq!(local_contract["contracts_tag"], pin.tag.as_str());
    assert_eq!(local_contract["contracts_commit"], pin.commit.as_str());
    let release = &pinned_contract["coordinated_release"];
    // The unchanged canonical report records the original shared v1 freeze,
    // separately from the later tag whose bytes this consumer adopts.
    assert_eq!(release["contracts_tag"], "contracts-edge-0.9.11");
    assert_eq!(
        local_contract["qualified_owner_commit"],
        release["qualified_owner_commit"]
    );
    assert_eq!(
        release["qualified_owner_commit"],
        "81cbb410d34ff5fba1f3d54cfd2e7ebccaed397e"
    );
    assert_eq!(
        pinned_contract["provenance"][0]["commit"],
        local_contract["released_commit"]
    );
    assert_eq!(pinned_contract["provenance"][0]["availability"], "released");
    // Keep every description in parity, including historical PROPOSED text.
    // The tag's x-contract metadata records the accepted shared v1 freeze;
    // its pending-publication wording is historical released source text.
    let without_contract_metadata = |mut schema: serde_json::Value| {
        schema.as_object_mut().unwrap().remove("$id");
        schema.as_object_mut().unwrap().remove("x-contract");
        schema
    };
    assert_eq!(
        without_contract_metadata(local_schema.clone()),
        without_contract_metadata(pinned_schema),
        "Alloy diagnostic-report schema differs from the pinned contract outside $id and x-contract"
    );

    let finding_schema = &local_schema["$defs"]["Finding"];
    assert_supported_schema(
        finding_schema,
        &local_schema,
        "#/$defs/Finding",
        &mut BTreeSet::new(),
    );
    for fixture in finding_fixtures() {
        let bytes = std::fs::read(root.join(&fixture)).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        if let Err(error) = schema_errors(&value, finding_schema, &local_schema, &fixture) {
            panic!("{fixture} does not match Alloy's Finding schema: {error}");
        }
        let finding: Finding = serde_json::from_value(value)
            .unwrap_or_else(|error| panic!("{fixture} is not a Finding: {error}"));
        let unrecognized = unrecognized_finding_values(&finding);
        assert!(
            unrecognized.is_empty(),
            "{fixture} uses values Alloy does not recognize: {unrecognized:?}"
        );
        assert!(
            !finding.does_not_prove.is_empty(),
            "{fixture} lists nothing under does_not_prove"
        );
    }
}

#[test]
fn fixture_schema_validator_rejects_invalid_values_and_unknown_keywords() {
    let root_schema = repo_json(LOCAL_SCHEMA);
    let finding_schema = &root_schema["$defs"]["Finding"];
    let fixture = finding_fixtures()
        .into_iter()
        .find(|path| path.ends_with("ferrum-token-connection-failure.json"))
        .unwrap();
    let mut valid = repo_json(&fixture);
    valid["supporting_observations"] = serde_json::json!(["obs-1"]);
    let result = schema_errors(&valid, finding_schema, &root_schema, "valid");
    assert!(result.is_ok(), "{result:?}");

    for (pointer, replacement) in [
        ("/scope", serde_json::json!(7)),
        ("/rule_version", serde_json::json!("1")),
        ("/does_not_prove/0", serde_json::json!(7)),
        ("/evidence/0/source", serde_json::json!(false)),
        ("/evidence/0/attempt", serde_json::json!(-1)),
        ("/remediation/0/owner", serde_json::json!(null)),
        ("/supporting_observations/0", serde_json::json!("bad id")),
    ] {
        let invalid = replaced(&valid, pointer, replacement);
        let result = schema_errors(&invalid, finding_schema, &root_schema, pointer);
        assert!(result.is_err(), "an invalid {pointer} was accepted");
    }
    let mut missing = valid.clone();
    missing.as_object_mut().unwrap().remove("does_not_prove");
    let result = schema_errors(&missing, finding_schema, &root_schema, "missing");
    assert!(result.is_err(), "a missing required field was accepted");

    for keyword in [
        "additionalProperties",
        "allOf",
        "const",
        "format",
        "minLength",
        "oneOf",
    ] {
        let mut schema = finding_schema.clone();
        schema["properties"]["code"][keyword] = serde_json::json!(true);
        let result = std::panic::catch_unwind(|| {
            assert_supported_schema(&schema, &root_schema, "probe", &mut BTreeSet::new());
        });
        assert!(result.is_err(), "keyword {keyword} was ignored");
    }
}

fn replaced(
    value: &serde_json::Value,
    pointer: &str,
    replacement: serde_json::Value,
) -> serde_json::Value {
    let mut value = value.clone();
    *value.pointer_mut(pointer).unwrap() = replacement;
    value
}

/// Values the shared fixture uses that this Alloy version would preserve as
/// unrecognized instead of treating as the known value they name.
fn unrecognized_finding_values(finding: &Finding) -> Vec<String> {
    let mut values = Vec::new();
    if finding.scope.is_unrecognized() {
        values.push(format!("scope {}", finding.scope));
    }
    if finding.confidence.is_unrecognized() {
        values.push(format!("confidence {}", finding.confidence));
    }
    if finding.severity.is_unrecognized() {
        values.push(format!("severity {}", finding.severity));
    }
    if finding.owner.is_unrecognized() {
        values.push(format!("owner {}", finding.owner));
    }
    for evidence in &finding.evidence {
        if evidence.source.is_unrecognized() {
            values.push(format!("evidence source {}", evidence.source));
        }
    }
    for remediation in &finding.remediation {
        if remediation.owner.is_unrecognized() {
            values.push(format!("remediation owner {}", remediation.owner));
        }
    }
    values
}

/// Fails the test when `schema`, or any schema it reaches through `$ref`,
/// `anyOf`, `properties`, or `items`, uses a keyword, type, or pattern that
/// `schema_errors` does not implement.
fn assert_supported_schema(
    schema: &serde_json::Value,
    root: &serde_json::Value,
    path: &str,
    visited: &mut BTreeSet<String>,
) {
    let keywords = schema
        .as_object()
        .unwrap_or_else(|| panic!("schema at {path} is not an object"));
    for (keyword, argument) in keywords {
        let keyword = keyword.as_str();
        assert!(
            SUPPORTED_SCHEMA_KEYWORDS.contains(&keyword)
                || ANNOTATION_SCHEMA_KEYWORDS.contains(&keyword),
            "unsupported schema keyword {keyword} at {path}"
        );
        match keyword {
            "$ref" => {
                let reference = argument.as_str().unwrap();
                if visited.insert(reference.to_owned()) {
                    let target = resolve_ref(reference, root);
                    assert_supported_schema(target, root, reference, visited);
                }
            }
            "anyOf" => {
                for (index, variant) in argument.as_array().unwrap().iter().enumerate() {
                    let variant_path = format!("{path}/anyOf/{index}");
                    assert_supported_schema(variant, root, &variant_path, visited);
                }
            }
            "items" => {
                let items_path = format!("{path}/items");
                assert_supported_schema(argument, root, &items_path, visited);
            }
            "properties" => {
                for (field, property) in argument.as_object().unwrap() {
                    let property_path = format!("{path}/properties/{field}");
                    assert_supported_schema(property, root, &property_path, visited);
                }
            }
            "type" => {
                for name in schema_types(argument) {
                    assert!(
                        SCHEMA_TYPES.contains(&name),
                        "unsupported schema type {name} at {path}"
                    );
                }
            }
            "pattern" => {
                let pattern = argument.as_str().unwrap();
                assert!(
                    pattern == OBSERVATION_ID_PATTERN,
                    "unsupported schema pattern {pattern} at {path}"
                );
            }
            "enum" => assert!(argument.is_array(), "enum at {path} is not an array"),
            "minimum" => assert!(argument.is_number(), "minimum at {path} is not a number"),
            "required" => assert!(argument.is_array(), "required at {path} is not an array"),
            _ => {}
        }
    }
}

fn resolve_ref<'a>(reference: &str, root: &'a serde_json::Value) -> &'a serde_json::Value {
    let pointer = reference
        .strip_prefix('#')
        .unwrap_or_else(|| panic!("unsupported non-local $ref {reference}"));
    root.pointer(pointer)
        .unwrap_or_else(|| panic!("unresolved $ref {reference}"))
}

fn schema_types(argument: &serde_json::Value) -> Vec<&str> {
    if let Some(name) = argument.as_str() {
        return vec![name];
    }
    argument
        .as_array()
        .unwrap_or_else(|| panic!("invalid schema type {argument}"))
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect()
}

fn has_type(value: &serde_json::Value, name: &str) -> bool {
    match name {
        "array" => value.is_array(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "null" => value.is_null(),
        "number" => value.is_number(),
        "object" => value.is_object(),
        "string" => value.is_string(),
        unsupported => panic!("unsupported schema type {unsupported}"),
    }
}

fn matches_pattern(pattern: &str, text: &str) -> bool {
    assert!(
        pattern == OBSERVATION_ID_PATTERN,
        "unsupported schema pattern {pattern}"
    );
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
}

/// Validates `value` against the JSON Schema subset `assert_supported_schema`
/// admits. `$ref` targets and every `anyOf` alternative are validated with
/// this full validator, including their nested keywords.
fn schema_errors(
    value: &serde_json::Value,
    schema: &serde_json::Value,
    root: &serde_json::Value,
    path: &str,
) -> Result<(), String> {
    if let Some(reference) = schema["$ref"].as_str() {
        schema_errors(value, resolve_ref(reference, root), root, path)?;
    }
    if let Some(argument) = schema.get("type") {
        let types = schema_types(argument);
        if !types.iter().any(|name| has_type(value, name)) {
            return Err(format!("{path}: {value} is not of type {types:?}"));
        }
    }
    if let Some(variants) = schema["anyOf"].as_array() {
        let failures: Vec<String> = variants
            .iter()
            .filter_map(|variant| schema_errors(value, variant, root, path).err())
            .collect();
        if failures.len() == variants.len() {
            return Err(format!("{path}: no anyOf match: {failures:?}"));
        }
    }
    let allowed = schema["enum"].as_array();
    if allowed.is_some_and(|values| !values.contains(value)) {
        return Err(format!("{path}: {value} is not an allowed value"));
    }
    let below_minimum = match (schema["minimum"].as_f64(), value.as_f64()) {
        (Some(minimum), Some(actual)) => actual < minimum,
        _ => false,
    };
    if below_minimum {
        return Err(format!("{path}: {value} is below the minimum"));
    }
    let pattern_mismatch = match (schema["pattern"].as_str(), value.as_str()) {
        (Some(pattern), Some(text)) => !matches_pattern(pattern, text),
        _ => false,
    };
    if pattern_mismatch {
        return Err(format!("{path}: {value} does not match its pattern"));
    }
    if let Some(object) = value.as_object() {
        for field in schema["required"].as_array().into_iter().flatten() {
            let field = field.as_str().unwrap();
            if !object.contains_key(field) {
                return Err(format!("{path}: missing required field {field}"));
            }
        }
        for (field, property) in schema["properties"].as_object().into_iter().flatten() {
            if let Some(member) = object.get(field) {
                schema_errors(member, property, root, &format!("{path}/{field}"))?;
            }
        }
    }
    if let (Some(values), Some(item_schema)) = (value.as_array(), schema.get("items")) {
        for (index, item) in values.iter().enumerate() {
            schema_errors(item, item_schema, root, &format!("{path}/{index}"))?;
        }
    }
    Ok(())
}

const SERVICE_MANIFEST_FIXTURES: &str = "contracts/ferrum-contracts/fixtures/service-manifest/";

/// Pinned `valid/` fixtures that Alloy refuses because Ferrum Edge would
/// drop the configuration they produce, with the one error each must
/// produce. Remove an entry once the pin carries the corrected fixture.
/// None remain: `contracts-edge-0.9.21` moved `orders-api.json` from a
/// cleartext `http://otel-collector` OTLP endpoint, which Edge v0.9.19 and
/// later drop without `allow_plaintext`, to `https://` (ferrum-contracts#82).
const KNOWN_REFUSED_VALID_MANIFESTS: &[(&str, &str)] = &[];

/// Why each pinned `invalid/` service-manifest fixture is refused: a part
/// of the parse or validation error it must produce.
const INVALID_MANIFEST_REASONS: &[(&str, &str)] = &[
    ("agents-bad-namespace.json", "agents.namespace"),
    ("agents-enabled-not-boolean.json", "invalid type"),
    ("agents-unknown-key.json", "unknown field"),
    (
        "base-path-without-trailing-slash.json",
        "api.service_base_path",
    ),
    ("client-cert-without-key.json", "set together"),
    ("http3-protocol.json", "HTTP/3"),
    ("tls-path-with-http-scheme.json", "TLS paths require"),
    ("unknown-field.json", "unknown field"),
    ("unsupported-major.json", "unsupported schema_version"),
];

/// Every pinned `ferrum.service_manifest` fixture is judged by
/// `ServiceManifest` as the shared contract does: each `invalid/` fixture is
/// refused when parsed or validated, and each `valid/` fixture is accepted,
/// except the recorded Edge divergences, which must fail for exactly that
/// reason and pass once it is corrected (#319).
#[test]
fn pinned_service_manifest_fixtures_match_validate() {
    use ferrum_alloy_edge::manifest::ServiceManifest;

    let pinned = pin().repo_paths();
    let mut valid = 0;
    let mut invalid = 0;
    for path in &pinned {
        let Some(fixture) = path.strip_prefix(SERVICE_MANIFEST_FIXTURES) else {
            continue;
        };
        let text = repo(path);
        let parsed = serde_json::from_str::<ServiceManifest>(&text);
        if let Some(name) = fixture.strip_prefix("valid/") {
            valid += 1;
            let mut manifest = parsed.unwrap_or_else(|error| panic!("{fixture}: {error}"));
            match KNOWN_REFUSED_VALID_MANIFESTS
                .iter()
                .find(|(known, _)| *known == name)
            {
                None => manifest
                    .validate()
                    .unwrap_or_else(|error| panic!("{fixture}: {error}")),
                Some((_, reason)) => {
                    let error = manifest.validate().unwrap_err();
                    assert_eq!(error.0.len(), 1, "{fixture}: {error}");
                    assert!(error.0[0].starts_with(reason), "{fixture}: {error}");
                    let endpoint = manifest.gateway.otel_endpoint.as_mut().unwrap();
                    *endpoint = endpoint.replacen("http://", "https://", 1);
                    manifest
                        .validate()
                        .unwrap_or_else(|error| panic!("{fixture} with https: {error}"));
                }
            }
        } else if let Some(name) = fixture.strip_prefix("invalid/") {
            invalid += 1;
            let reason = INVALID_MANIFEST_REASONS
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, reason)| *reason)
                .unwrap_or_else(|| {
                    panic!("{fixture}: add its expected error to INVALID_MANIFEST_REASONS")
                });
            match parsed {
                Err(error) => {
                    let error = error.to_string();
                    assert!(
                        error.contains(reason),
                        "{fixture}: expected {reason:?} in {error}"
                    );
                }
                Ok(mut manifest) => {
                    // The fixture as shipped must be refused for its own
                    // violation.
                    let error = manifest
                        .validate()
                        .err()
                        .unwrap_or_else(|| panic!("{fixture} was accepted"));
                    assert!(
                        error.0.iter().any(|message| message.contains(reason)),
                        "{fixture}: expected {reason:?} in {error}"
                    );
                    // One also refused for a cleartext OTLP endpoint must
                    // still be refused for its own violation once only the
                    // endpoint's scheme is corrected.
                    let cleartext = error
                        .0
                        .iter()
                        .any(|message| message.contains("gateway.otel_endpoint must use https://"));
                    if error.0.len() > 1 && cleartext {
                        if let Some(endpoint) = manifest.gateway.otel_endpoint.as_mut() {
                            *endpoint = endpoint.replacen("http://", "https://", 1);
                        }
                        let error = manifest
                            .validate()
                            .err()
                            .unwrap_or_else(|| panic!("{fixture} with https was accepted"));
                        assert!(
                            error.0.iter().any(|message| message.contains(reason)),
                            "{fixture} with https: expected {reason:?} in {error}"
                        );
                    }
                }
            }
        } else {
            panic!("unexpected service-manifest fixture {fixture}");
        }
    }
    assert!(valid > 0 && invalid > 0, "{valid} valid, {invalid} invalid");
    for (known, _) in KNOWN_REFUSED_VALID_MANIFESTS {
        assert!(
            pinned.contains(&format!("{SERVICE_MANIFEST_FIXTURES}valid/{known}")),
            "{known} is no longer pinned"
        );
    }
}

/// Every `x-ferrum-mcp` admission constant copied in
/// `crates/ferrum-alloy-edge/src/agents.rs` matches the pinned
/// `contracts/ferrum-contracts/vocabularies/mcp-openapi-bridge.json`
/// vocabulary (ferrum-contracts#96). Lives in this repository-only
/// integration test so packaged crate unit tests never read outside the crate.
#[test]
fn mcp_openapi_bridge_constants_match_the_pinned_vocabulary() {
    use ferrum_alloy_edge::agents::{
        self, __mcp_bridge_contract as contract, MAX_BODY_LIMIT_BYTES,
        MAX_ERROR_EXCERPT_LIMIT_BYTES, MAX_FORWARDED_REQUEST_HEADERS, MAX_NAMESPACE_BYTES,
        MAX_TEXT_BYTES, MAX_TOOL_NAME_BYTES, MAX_TOOLS, X_FERRUM_MCP,
    };

    let vocab = pinned_json("vocabularies/mcp-openapi-bridge.json");
    assert_eq!(
        vocab["edge_release"].as_str(),
        Some(ferrum_alloy_edge::contract::EDGE_RELEASE)
    );
    assert_eq!(vocab["extension_key"].as_str(), Some(X_FERRUM_MCP));

    let bounds = &vocab["bounds"];
    assert_eq!(bounds["max_operations"].as_u64(), Some(MAX_TOOLS as u64));
    assert_eq!(
        bounds["max_namespace_bytes"].as_u64(),
        Some(MAX_NAMESPACE_BYTES as u64)
    );
    assert_eq!(
        bounds["max_tool_name_bytes"].as_u64(),
        Some(MAX_TOOL_NAME_BYTES as u64)
    );
    assert_eq!(
        bounds["max_text_bytes"].as_u64(),
        Some(MAX_TEXT_BYTES as u64)
    );
    assert_eq!(
        bounds["max_body_limit_bytes"].as_u64(),
        Some(MAX_BODY_LIMIT_BYTES)
    );
    assert_eq!(
        bounds["max_error_excerpt_limit_bytes"].as_u64(),
        Some(MAX_ERROR_EXCERPT_LIMIT_BYTES)
    );
    assert_eq!(
        bounds["max_forwarded_request_headers"].as_u64(),
        Some(MAX_FORWARDED_REQUEST_HEADERS as u64)
    );
    assert_eq!(
        contract::limit_ceiling("max_structured_content_bytes"),
        Some(MAX_BODY_LIMIT_BYTES)
    );
    assert_eq!(
        contract::limit_ceiling("max_request_body_bytes"),
        Some(MAX_BODY_LIMIT_BYTES)
    );
    assert_eq!(
        contract::limit_ceiling("max_response_body_bytes"),
        Some(MAX_BODY_LIMIT_BYTES)
    );
    assert_eq!(
        contract::limit_ceiling("max_error_excerpt_bytes"),
        Some(MAX_ERROR_EXCERPT_LIMIT_BYTES)
    );

    let str_set = |value: &serde_json::Value| -> BTreeSet<String> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry.as_str().unwrap().to_owned())
            .collect()
    };
    let slice_set = |slice: &[&str]| -> BTreeSet<String> {
        slice.iter().map(|entry| (*entry).to_owned()).collect()
    };

    let keys = &vocab["keys"];
    assert_eq!(
        str_set(&keys["document"]),
        slice_set(contract::DOCUMENT_KEYS)
    );
    assert_eq!(
        str_set(&keys["endpoint"]),
        slice_set(contract::ENDPOINT_KEYS)
    );
    assert_eq!(
        str_set(&keys["selector"]),
        slice_set(contract::SELECTOR_KEYS)
    );
    assert_eq!(str_set(&keys["limits"]), slice_set(contract::LIMIT_KEYS));
    assert_eq!(
        str_set(&keys["operation"]),
        slice_set(contract::OPERATION_KEYS)
    );
    assert_eq!(
        str_set(&keys["annotation"]),
        slice_set(contract::ANNOTATION_KEYS)
    );

    let bridged: BTreeSet<String> = vocab["bridged_methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry.as_str().unwrap().to_ascii_lowercase())
        .collect();
    let unbridged = slice_set(contract::UNBRIDGED_METHODS);
    let all_methods = slice_set(contract::HTTP_METHODS);
    assert!(bridged.is_disjoint(&unbridged));
    assert_eq!(&bridged | &unbridged, all_methods);
    for method in &bridged {
        assert!(
            agents::default_annotations(method).is_some(),
            "bridged method {method:?} lacks default annotations"
        );
    }

    let reserved = &vocab["reserved_request_headers"];
    let canonical_prefixes = str_set(&reserved["prefixes"]);
    assert_eq!(
        canonical_prefixes,
        slice_set(contract::RESERVED_BRIDGE_HEADER_PREFIXES)
    );

    let mut canonical_names = str_set(&reserved["names"]);
    for predicate in reserved["other_predicates"].as_array().unwrap() {
        for name in str_set(&predicate["names"]) {
            assert!(
                contract::is_reserved_bridge_header(&name),
                "reserved predicate header {name:?} is not refused"
            );
            canonical_names.insert(name);
        }
        for prefix in str_set(&predicate["prefixes"]) {
            let sample = format!("{prefix}sample");
            assert!(
                contract::is_reserved_bridge_header(&sample),
                "reserved predicate prefix {prefix:?} is not refused"
            );
        }
    }
    for name in str_set(&reserved["names"]) {
        assert!(
            contract::is_reserved_bridge_header(&name),
            "reserved header {name:?} is not refused"
        );
        assert!(
            contract::is_reserved_bridge_header(&name.replace('-', "_").to_ascii_uppercase()),
            "folded reserved header {name:?} is not refused"
        );
    }
    for name in contract::RESERVED_BRIDGE_HEADER_NAMES {
        assert!(
            canonical_names.contains(*name),
            "local RESERVED_BRIDGE_HEADER_NAMES entry {name:?} absent from pinned vocabulary"
        );
    }
}
