#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

use ferrum_alloy_diagnostics::model::Finding;
use ferrum_alloy_diagnostics::parse::{Limits, ReportError, parse_offline};
use ferrum_alloy_diagnostics::rules::{
    MAX_DEGRADED_CITATIONS_PER_FINDING, MAX_DEGRADED_CITATIONS_PER_RUN, Thresholds, analyze,
};
use serde_json::{Value, json};

fn base() -> Value {
    json!({
        "schema": "ferrum.diagnostic_report",
        "schema_version": "1.0",
        "collection": {
            "collector": { "kind": "collector", "name": "test" },
            "method": "fixture",
            "verification": "unverified"
        },
        "observations": []
    })
}

fn observation(id: &str) -> Value {
    json!({
        "id": id,
        "producer": { "kind": "alloy", "name": "t" },
        "kind": "measurement",
        "name": "alloy.server.time_to_headers",
        "availability": "measured",
        "value": 1.0,
        "unit": "ms",
        "scope": { "leg": "service" },
        "trust": "unverified"
    })
}

fn parse(value: &Value) -> Result<ferrum_alloy_diagnostics::ParsedReport, ReportError> {
    parse_offline(&serde_json::to_vec(value).unwrap(), &Limits::default())
}

fn validation_messages(error: ReportError) -> Vec<String> {
    match error {
        ReportError::Invalid(issues) => issues
            .into_iter()
            .map(|i| format!("{} {}", i.path, i.message))
            .collect(),
        other => panic!("expected validation errors, got {other:?}"),
    }
}

#[test]
fn oversized_input_is_rejected_before_parsing() {
    let mut limits = Limits::default();
    limits.max_bytes = 64;
    let input = vec![b' '; 65];
    assert!(matches!(
        parse_offline(&input, &limits),
        Err(ReportError::TooLarge(_))
    ));
}

#[test]
fn deep_nesting_is_rejected_without_recursion() {
    let mut input = String::from("{\"schema\":");
    input.push_str(&"[".repeat(10_000));
    input.push_str(&"]".repeat(10_000));
    input.push('}');
    assert!(matches!(
        parse_offline(input.as_bytes(), &Limits::default()),
        Err(ReportError::TooLarge(message)) if message.contains("nesting")
    ));
}

#[test]
fn brackets_inside_strings_do_not_count_as_nesting() {
    let mut report = base();
    report["report_id"] = json!("[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[\\\"");
    assert!(parse(&report).is_ok());
}

#[test]
fn long_strings_are_rejected() {
    let mut report = base();
    report["report_id"] = json!("x".repeat(4_096));
    assert!(matches!(parse(&report), Err(ReportError::TooLarge(_))));
}

/// A report whose `x-bulk` field nests `levels` objects, each under one
/// `key_bytes`-byte key, around an array of `elements` zeros and then `tail`.
/// Also returns the location of `tail`.
fn nested_array(levels: usize, key_bytes: usize, elements: usize, tail: &str) -> (String, String) {
    let key = "k".repeat(key_bytes);
    let mut input = String::from(r#"{"schema":"ferrum.diagnostic_report","#);
    input.push_str(r#""schema_version":"1.0","x-bulk":"#);
    let mut location = String::from("/x-bulk");
    for _ in 0..levels {
        input.push_str(&format!(r#"{{"{key}":"#));
        location.push('/');
        location.push_str(&key);
    }
    input.push('[');
    input.push_str(&"0,".repeat(elements));
    input.push_str(tail);
    input.push(']');
    input.push_str(&"}".repeat(levels + 1));
    location.push_str(&format!("/{elements}"));
    (input, location)
}

#[test]
fn long_key_paths_are_not_copied_for_every_element() {
    // Thirty maximum-length keys above a million-element array, within the
    // default byte and depth limits: copying the ~60 KiB ancestor path for
    // every element would cost tens of gigabytes of work before the walk
    // reached the oversized string at the end.
    let limits = Limits::default();
    let levels = limits.max_depth - 2;
    let tail = format!("\"{}\"", "s".repeat(limits.max_string_bytes + 1));
    let elements = 1_000_000;
    let (input, location) = nested_array(levels, limits.max_string_bytes, elements, &tail);
    assert!(input.len() <= limits.max_bytes, "{} bytes", input.len());

    let error = parse_offline(input.as_bytes(), &limits).unwrap_err();
    let expected = format!(
        "string at {location} is {} bytes (limit {})",
        limits.max_string_bytes + 1,
        limits.max_string_bytes
    );
    assert_eq!(error, ReportError::TooLarge(expected));
}

#[test]
fn long_key_locations_are_reported_exactly() {
    let limits = Limits::default();
    let long_key = format!(r#""{}":1"#, "k".repeat(limits.max_string_bytes + 1));
    let tail = format!("{{{long_key}}}");
    let (input, location) = nested_array(3, 16, 2, &tail);
    let error = parse_offline(input.as_bytes(), &limits).unwrap_err();
    let expected = format!(
        "object key at {location} exceeds {} bytes",
        limits.max_string_bytes
    );
    assert_eq!(error, ReportError::TooLarge(expected));
}

#[test]
fn supplied_findings_are_discarded_and_still_bounded() {
    let negative = negative_findings(&[("value", json!(-1.0))]);
    let mut forged = serde_json::to_value(&negative[0]).unwrap();
    forged["confidence"] = json!("confirmed");
    forged["title"] = json!("Forged conclusion");
    let mut report = base();
    report["observations"] = json!([observation("o1")]);
    report["findings"] = json!([forged.clone(), forged.clone(), forged]);

    let parsed = parse(&report).unwrap();
    assert!(parsed.report.findings.is_empty());
    let messages: Vec<String> = parsed
        .warnings
        .iter()
        .filter(|w| w.path == "/findings")
        .map(|w| w.message.clone())
        .collect();
    assert_eq!(
        messages,
        ["3 supplied finding(s) discarded; findings are recomputed from observations"]
    );
    let findings = analyze(&parsed.report, &Thresholds::default());
    assert!(findings.iter().all(|f| f.title != "Forged conclusion"));

    let mut limits = Limits::default();
    limits.max_findings = 2;
    let error = parse_offline(&serde_json::to_vec(&report).unwrap(), &limits).unwrap_err();
    assert!(
        validation_messages(error)
            .iter()
            .any(|m| m == "/findings 3 findings exceed the limit of 2")
    );
}

#[test]
fn too_many_observations_are_rejected() {
    let mut report = base();
    let mut limits = Limits::default();
    limits.max_observations = 3;
    report["observations"] = json!(
        (0..4)
            .map(|i| observation(&format!("o{i}")))
            .collect::<Vec<_>>()
    );
    let error = parse_offline(&serde_json::to_vec(&report).unwrap(), &limits).unwrap_err();
    assert!(
        validation_messages(error)
            .iter()
            .any(|m| m.contains("exceed the limit"))
    );
}

#[test]
fn duplicate_and_malformed_ids_are_rejected() {
    let mut report = base();
    report["observations"] = json!([
        observation("a"),
        observation("a"),
        observation("bad id with spaces")
    ]);
    let messages = validation_messages(parse(&report).unwrap_err());
    assert!(messages.iter().any(|m| m.contains("duplicate id")));
    assert!(messages.iter().any(|m| m.contains("must match")));
}

#[test]
fn span_ids_must_be_lowercase_hex_and_nonzero() {
    let mut report = base();
    let mut o = observation("o1");
    o["span"] =
        json!({ "trace_id": "00000000000000000000000000000000", "span_id": "ABCDEF0123456789" });
    report["observations"] = json!([o]);
    let messages = validation_messages(parse(&report).unwrap_err());
    assert!(messages.iter().any(|m| m.contains("/span/trace_id")));
    assert!(messages.iter().any(|m| m.contains("/span/span_id")));
}

#[test]
fn measured_values_need_value_and_unit() {
    let mut report = base();
    let mut missing_value = observation("o1");
    missing_value.as_object_mut().unwrap().remove("value");
    let mut missing_unit = observation("o2");
    missing_unit.as_object_mut().unwrap().remove("unit");
    report["observations"] = json!([missing_value, missing_unit]);
    let messages = validation_messages(parse(&report).unwrap_err());
    assert!(messages.iter().any(|m| m.contains("needs a value")));
    assert!(messages.iter().any(|m| m.contains("needs a unit")));
}

#[test]
fn inverted_intervals_and_huge_time_ranges_are_rejected() {
    let mut report = base();
    let mut inverted = observation("o1");
    inverted["interval"] = json!({ "start_unix_nano": 10, "end_unix_nano": 5 });
    let mut far = observation("o2");
    far["interval"] = json!({ "start_unix_nano": 1, "end_unix_nano": 900_000_000_000_000_000u64 });
    report["observations"] = json!([inverted, far]);
    let messages = validation_messages(parse(&report).unwrap_err());
    assert!(messages.iter().any(|m| m.contains("end precedes start")));
    assert!(messages.iter().any(|m| m.contains("time range")));
}

#[test]
fn wrong_schema_and_bad_versions_are_rejected() {
    let mut report = base();
    report["schema"] = json!("something.else");
    assert!(matches!(
        parse(&report),
        Err(ReportError::WrongSchema { .. })
    ));
    for version in [
        "1", "1.x", "01.0.0", "", "99999.0", "2.0", "+1.0", " 1.0", "1.", "1.00000",
        // The schema's major is the literal `1` (#436).
        "01.0", "001.1", "0001.0",
    ] {
        let mut report = base();
        report["schema_version"] = json!(version);
        assert!(
            matches!(parse(&report), Err(ReportError::UnsupportedVersion { .. })),
            "version {version:?}"
        );
    }
}

/// Versions the v1 schema admits are kept as written, never relabeled, and a
/// newer minor version is reported (#436).
#[test]
fn accepted_versions_are_kept_as_written() {
    for (version, newer) in [("1.0", false), ("1.00", false), ("1.1234", true)] {
        let mut report = base();
        report["schema_version"] = json!(version);
        let parsed = parse(&report).unwrap();
        assert_eq!(parsed.report.schema_version, version);
        let warned = parsed.warnings.iter().any(|w| w.path == "/schema_version");
        assert_eq!(warned, newer, "{version}");
    }
}

/// The v1 schema counts attempts from 1; a report that says 0 would be
/// written back with it.
#[test]
fn a_zero_attempt_is_rejected() {
    for (attempt, accepted) in [(0, false), (1, true)] {
        let mut report = base();
        let mut observation = observation("o1");
        observation["scope"]["attempt"] = json!(attempt);
        report["observations"] = json!([observation]);
        match parse(&report) {
            Ok(_) => assert!(accepted),
            Err(error) => {
                assert!(!accepted);
                let messages = validation_messages(error);
                assert!(messages[0].contains("at least 1"), "{messages:?}");
            }
        }
    }
}

#[test]
fn unavailable_values_are_not_treated_as_zero() {
    let mut report = base();
    let mut unavailable = observation("o1");
    unavailable["availability"] = json!("unavailable");
    report["observations"] = json!([unavailable]);
    let parsed = parse(&report).unwrap();
    assert_eq!(parsed.report.observations[0].duration_ms(), None);
    assert!(
        parsed
            .warnings
            .iter()
            .any(|w| w.message.contains("value ignored"))
    );
}

/// A report holding one observation, `observation("o1")` with `fields` replaced.
fn parsed_with(fields: &[(&str, Value)]) -> ferrum_alloy_diagnostics::ParsedReport {
    let mut observation = observation("o1");
    for (field, value) in fields {
        observation[*field] = value.clone();
    }
    let mut report = base();
    report["observations"] = json!([observation]);
    parse(&report).unwrap()
}

/// The duration that observation yields.
fn parsed_duration(fields: &[(&str, Value)]) -> Option<f64> {
    parsed_with(fields).report.observations[0].duration_ms()
}

/// The negative-measurement findings for that observation.
fn negative_findings(fields: &[(&str, Value)]) -> Vec<Finding> {
    analyze(&parsed_with(fields).report, &Thresholds::default())
        .into_iter()
        .filter(|finding| finding.code == "alloy.evidence.negative_measurement")
        .collect()
}

#[test]
fn only_valid_duration_measurements_are_timing_evidence() {
    assert_eq!(parsed_duration(&[]), Some(1.0));
    assert_eq!(parsed_duration(&[("unit", json!("s"))]), Some(1_000.0));
    for (field, value) in [
        ("kind", json!("event")),
        ("kind", json!("future-kind")),
        ("value", json!(-1.0)),
        ("unit", json!("bytes")),
        ("unit", json!("future-unit")),
    ] {
        let duration = parsed_duration(&[(field, value.clone())]);
        assert_eq!(duration, None, "{field} = {value}");
    }
    let overflow = parsed_duration(&[("value", json!(f64::MAX)), ("unit", json!("s"))]);
    assert_eq!(
        overflow, None,
        "a value that overflows when converted is not a duration"
    );
    let zero = parsed_duration(&[("value", json!(-0.0))]);
    assert_eq!(zero, Some(0.0));
    assert!(zero.is_some_and(f64::is_sign_positive));
}

#[test]
fn negative_measurements_are_reported_in_terms_of_their_unit() {
    let duration = negative_findings(&[("value", json!(-1.0))]);
    assert_eq!(duration.len(), 1);
    assert!(duration[0].explanation.contains("duration cannot"));
    let count = negative_findings(&[("value", json!(-1.0)), ("unit", json!("count"))]);
    assert_eq!(count.len(), 1);
    assert!(count[0].explanation.contains("count cannot"));
    assert!(!count[0].explanation.contains("duration"));
    for (field, value) in [("kind", json!("event")), ("unit", json!("future-unit"))] {
        let findings = negative_findings(&[("value", json!(-1.0)), (field, value)]);
        assert!(findings.is_empty(), "{findings:?}");
    }
    assert!(negative_findings(&[("value", json!(-0.0))]).is_empty());
}

const TRACE: &str = "6c9f0a1b2c3d4e5f60718293a4b5c6d7";

/// Span id number `index` in the id range `range`, one hex digit.
fn span_id(range: char, index: usize) -> String {
    format!("{range}{index:015x}")
}

/// A measured gateway backend exchange on span `index` of range `1`.
fn gateway_ttfb(index: usize) -> Value {
    json!({
        "id": format!("edge-{index}"),
        "producer": { "kind": "edge", "name": "ferrum-edge" },
        "kind": "measurement",
        "name": "edge.backend.time_to_headers",
        "availability": "measured",
        "value": 100.0,
        "unit": "ms",
        "scope": { "leg": "gateway_to_service" },
        "span": { "trace_id": TRACE, "span_id": span_id('1', index) },
        "trust": "unverified"
    })
}

/// An Alloy operation with the given availability and no span.
fn alloy_spanless(id: &str, availability: &str) -> Value {
    json!({
        "id": id,
        "producer": { "kind": "alloy", "name": "t" },
        "kind": "measurement",
        "name": "alloy.operation.duration",
        "availability": availability,
        "scope": { "leg": "service" },
        "trust": "unverified"
    })
}

/// An Alloy operation with the given availability on `span` under `parent`.
fn alloy_span(id: &str, availability: &str, span: &str, parent: &str) -> Value {
    let mut observation = alloy_spanless(id, availability);
    observation["span"] = json!({ "trace_id": TRACE, "span_id": span, "parent_span_id": parent });
    observation
}

/// Evidence rows that cite a not-sampled observation.
fn degraded_citations(finding: &Finding) -> usize {
    finding
        .evidence
        .iter()
        .filter(|evidence| evidence.value == "not_sampled")
        .count()
}

/// The count in a finding's "N more degraded observations are not cited" note.
fn omitted_citations(finding: &Finding) -> usize {
    let words: Vec<&str> = finding.explanation.split_whitespace().collect();
    words
        .windows(2)
        .find(|pair| pair[1] == "more")
        .map_or(0, |pair| pair[0].parse().unwrap())
}

fn cites(finding: &Finding, id: &str) -> bool {
    finding
        .supporting_observations
        .iter()
        .any(|cited| cited == id)
}

#[test]
fn degraded_citations_stay_within_explicit_caps_at_hostile_scale() {
    const GATEWAYS: usize = 1_500;
    const CHAIN: usize = 200;
    const EXTRA: usize = 100;
    const SPANLESS: usize = 200;
    let first_gateway = span_id('1', 0);
    let mut observations: Vec<Value> = (0..GATEWAYS).map(gateway_ttfb).collect();

    // A parent chain far deeper than the lineage walk, rooted at gateway 0.
    for index in 0..CHAIN {
        let parent = if index == 0 {
            first_gateway.clone()
        } else {
            span_id('2', index - 1)
        };
        let id = format!("chain-{index}");
        let node = alloy_span(&id, "unavailable", &span_id('2', index), &parent);
        observations.push(node);
    }
    // Two spans that are each other's parent.
    let (cycle_a, cycle_b) = (span_id('3', 1), span_id('3', 2));
    observations.push(alloy_span("cycle-a", "unavailable", &cycle_a, &cycle_b));
    observations.push(alloy_span("cycle-b", "unavailable", &cycle_b, &cycle_a));

    // Degraded evidence reaching gateway 0 through the chain, beyond the
    // walk's reach, inside the cycle, without a span, piled on gateway 0,
    // and one under every gateway.
    let near = alloy_span("near", "not_sampled", &span_id('4', 0), &span_id('2', 9));
    observations.push(near);
    let deepest = span_id('2', CHAIN - 1);
    let far = alloy_span("far", "not_sampled", &span_id('4', 1), &deepest);
    observations.push(far);
    let looping = alloy_span("looping", "not_sampled", &span_id('4', 2), &cycle_a);
    observations.push(looping);
    for index in 0..SPANLESS {
        let id = format!("spanless-{index}");
        observations.push(alloy_spanless(&id, "not_sampled"));
    }
    for index in 0..EXTRA {
        let id = format!("extra-{index}");
        let node = alloy_span(&id, "not_sampled", &span_id('5', index), &first_gateway);
        observations.push(node);
    }
    for index in 0..GATEWAYS {
        let id = format!("degraded-{index}");
        let gateway = span_id('1', index);
        let node = alloy_span(&id, "not_sampled", &span_id('6', index), &gateway);
        observations.push(node);
    }
    let degraded = 3 + SPANLESS + EXTRA + GATEWAYS;

    let mut report = base();
    report["observations"] = Value::Array(observations);
    let parsed = parse(&report).unwrap();
    let findings = analyze(&parsed.report, &Thresholds::default());
    let r004: Vec<&Finding> = findings
        .iter()
        .filter(|finding| finding.rule_id == "alloy.r004")
        .collect();

    assert_eq!(r004.len(), GATEWAYS + 1);
    for finding in &r004 {
        assert!(degraded_citations(finding) <= MAX_DEGRADED_CITATIONS_PER_FINDING);
        assert!(finding.evidence.len() <= MAX_DEGRADED_CITATIONS_PER_FINDING + 1);
    }
    let cited: usize = r004.iter().copied().map(degraded_citations).sum();
    let omitted: usize = r004.iter().copied().map(omitted_citations).sum();
    assert_eq!(cited, MAX_DEGRADED_CITATIONS_PER_RUN);
    assert_eq!(
        cited + omitted,
        degraded,
        "no gateway here is served or untimed, so every degraded observation is cited or counted"
    );

    let first = r004.iter().find(|f| cites(f, "edge-0")).unwrap();
    assert!(
        cites(first, "near"),
        "the bounded walk still follows the chain"
    );
    assert_eq!(
        degraded_citations(first),
        MAX_DEGRADED_CITATIONS_PER_FINDING
    );
    assert!(
        first
            .explanation
            .contains("more degraded observations are not cited"),
        "{}",
        first.explanation
    );

    let unlinked = r004
        .iter()
        .find(|finding| finding.code == "alloy.telemetry.degraded_evidence_unlinked")
        .unwrap();
    assert_eq!(
        degraded_citations(unlinked) + omitted_citations(unlinked),
        SPANLESS + 2,
        "span-less, too-deep, and cyclic evidence is reported, not dropped"
    );
}

#[test]
fn insufficient_telemetry_cites_degraded_evidence_within_the_cap() {
    let extra = 5;
    let observations: Vec<Value> = (0..MAX_DEGRADED_CITATIONS_PER_FINDING + extra)
        .map(|index| alloy_spanless(&format!("d{index}"), "not_sampled"))
        .collect();
    let mut report = base();
    report["observations"] = Value::Array(observations);
    let parsed = parse(&report).unwrap();
    let findings = analyze(&parsed.report, &Thresholds::default());
    let finding = findings
        .iter()
        .find(|finding| finding.code == "alloy.telemetry.insufficient")
        .unwrap();

    assert_eq!(finding.rule_version, 4);
    assert_eq!(
        degraded_citations(finding),
        MAX_DEGRADED_CITATIONS_PER_FINDING
    );
    assert_eq!(omitted_citations(finding), extra);
    assert!(
        finding
            .explanation
            .contains("5 more degraded observations are not cited;"),
        "{}",
        finding.explanation
    );
}

/// Small deterministic PRNG so the mutation test needs no extra dependency.
struct XorShift(u64);
impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn mutated_fixtures_never_panic() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/fixtures/reports");
    let mut rng = XorShift(0x5eed_1234_abcd_ef01);
    let interesting = b"{}[]\":,0-9.eE\\ntfu";
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let original = std::fs::read(&path).unwrap();
        for _ in 0..400 {
            let mut input = original.clone();
            for _ in 0..(1 + rng.next() % 4) {
                let index = (rng.next() as usize) % input.len();
                match rng.next() % 3 {
                    0 => input[index] = interesting[(rng.next() as usize) % interesting.len()],
                    1 => {
                        input.remove(index);
                    }
                    _ => input.insert(
                        index,
                        interesting[(rng.next() as usize) % interesting.len()],
                    ),
                }
            }
            if let Ok(parsed) = parse_offline(&input, &Limits::default()) {
                // Analysis of any accepted report must also be panic-free.
                let _ = analyze(&parsed.report, &Thresholds::default());
            }
        }
    }
}

#[test]
fn an_oversized_schema_value_is_truncated_in_the_error() {
    let mut report = base();
    report["schema"] = json!("x".repeat(100_000));
    let error = parse(&report).unwrap_err().to_string();
    assert!(
        error.len() < 400,
        "error must not echo the whole value ({} bytes)",
        error.len()
    );
    assert!(error.contains("100000 bytes"), "{error}");
    assert!(
        !error.contains(&"x".repeat(64)),
        "no prefix of the oversized value is echoed: {error}"
    );
}

/// Warnings are bounded in bytes, not only in count: hundreds of long
/// unrecognized keys produce a short preview, not a message sized by
/// the input.
#[test]
fn warnings_bound_bytes_as_well_as_count() {
    let mut report = base();
    for i in 0..300 {
        report[format!("x-key-{i:03}-{}", "k".repeat(1_000))] = json!(0);
    }
    let parsed = parse(&report).unwrap();
    let total: usize = parsed
        .warnings
        .iter()
        .map(|issue| issue.path.len() + issue.message.len())
        .sum();
    assert!(
        total < 4_096,
        "warnings must not scale with key count/length ({total} bytes)"
    );
    assert!(
        parsed
            .warnings
            .iter()
            .any(|issue| issue.message.contains("and 292 more")),
        "{:?}",
        parsed.warnings
    );
}

#[test]
fn warning_bounds_omit_long_text_without_retaining_secret_prefixes() {
    let secret = "Q7w8E9r0T1y2U3i4O5p6A7s8D9f0G1h2";
    for prefix in ["x", "😀"] {
        let key = format!("{prefix}{secret}{}", "z".repeat(32));
        let mut report = base();
        report[&key] = json!(0);
        report["x-safe"] = json!(1);
        let parsed = parse(&report).unwrap();
        let messages = format!("{:?}", parsed.warnings);
        assert!(!messages.contains(&secret[..8]), "{messages}");
        assert!(messages.contains("key omitted"), "{messages}");
        assert!(messages.contains("x-safe"), "{messages}");
        assert!(parsed.report.unrecognized.contains_key(&key));
    }

    // Each key fits the short-key bound, but their combined warning does
    // not. The outer issue bound must also omit rather than cut a key.
    let mut report = base();
    for index in 0..8 {
        report[format!("{index}{}{secret}", "x".repeat(31))] = json!(0);
    }
    let parsed = parse(&report).unwrap();
    let messages = format!("{:?}", parsed.warnings);
    assert!(!messages.contains(&secret[..8]), "{messages}");
    assert!(messages.contains("bytes omitted"), "{messages}");
    assert_eq!(parsed.report.unrecognized.len(), 8);

    // Other validation messages pass through the same byte limiter.
    let name = format!("{}{secret}{}", "n".repeat(450), "z".repeat(100));
    let mut report = base();
    let mut item = observation("o1");
    item["name"] = json!(name);
    report["observations"] = json!([item]);
    let parsed = parse(&report).unwrap();
    let messages = format!("{:?}", parsed.warnings);
    assert!(!messages.contains(&secret[..8]), "{messages}");
    assert!(messages.contains("bytes omitted"), "{messages}");
    assert_eq!(parsed.report.observations[0].name, name);
}

#[test]
fn max_depth_above_the_parser_limit_is_clamped() {
    let mut limits = Limits::default();
    limits.max_depth = 10_000;
    let mut input = String::from("{\"schema\":");
    input.push_str(&"[".repeat(200));
    input.push_str(&"]".repeat(200));
    input.push('}');
    let error = parse_offline(input.as_bytes(), &limits).unwrap_err();
    assert!(
        error.to_string().contains("nesting depth exceeds 127"),
        "{error}"
    );
}

/// The clamp is the deepest nesting the JSON parser itself accepts:
/// a report nested exactly to it parses, and one level more is the
/// parser's own nesting error, not a raw parser failure.
#[test]
fn nesting_at_the_parser_boundary_is_accepted_and_beyond_it_rejected_cleanly() {
    let mut limits = Limits::default();
    limits.max_depth = 10_000;
    let nested = |arrays: usize| -> Vec<u8> {
        let mut report = base();
        let mut value = json!(0);
        for _ in 0..arrays {
            value = json!([value]);
        }
        report["x-nested"] = value;
        serde_json::to_vec(&report).unwrap()
    };
    // Root object (1) + 126 arrays = depth 127: accepted.
    assert!(parse_offline(&nested(126), &limits).is_ok());
    // Depth 128 and 129: the nesting error, never InvalidJson.
    for arrays in [127, 128] {
        let error = parse_offline(&nested(arrays), &limits).unwrap_err();
        assert!(
            matches!(error, ReportError::TooLarge(_)),
            "{arrays} arrays: {error:?}"
        );
    }
}

#[test]
fn validation_errors_are_capped_with_a_suppression_marker() {
    let mut report = base();
    // 200 observations that each fail validation (measured, no unit).
    let observations: Vec<Value> = (0..200)
        .map(|i| {
            let mut obs = observation(&format!("obs-{i}"));
            obs.as_object_mut().unwrap().remove("unit");
            obs
        })
        .collect();
    report["observations"] = json!(observations);
    let messages = validation_messages(parse(&report).unwrap_err());
    assert_eq!(messages.len(), 101, "100 errors plus the marker");
    assert!(
        messages.last().unwrap().contains("suppressed"),
        "{messages:?}"
    );
}

#[test]
fn warnings_are_capped_with_a_suppression_marker() {
    let mut report = base();
    // 200 observations with unknown names: valid, but each warns.
    let observations: Vec<Value> = (0..200)
        .map(|i| {
            let mut obs = observation(&format!("obs-{i}"));
            obs["name"] = json!("custom.unknown_thing");
            obs
        })
        .collect();
    report["observations"] = json!(observations);
    let parsed = parse(&report).unwrap();
    assert_eq!(parsed.warnings.len(), 101, "100 warnings plus the marker");
    assert!(
        parsed
            .warnings
            .last()
            .unwrap()
            .message
            .contains("suppressed"),
        "{:?}",
        parsed.warnings.last()
    );
}
