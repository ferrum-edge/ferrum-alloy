#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use ferrum_alloy_diagnostics::catalog;
use ferrum_alloy_diagnostics::model::{
    Availability, CollectionMethod, Confidence, DiagnosticReport, Finding, Interval, Observation,
    Producer, ProducerKind, Severity, Trust, Verification,
};
use ferrum_alloy_diagnostics::otlp::{ImportError, ImportLimits, import, trace_ids};
use ferrum_alloy_diagnostics::parse::{Limits, parse_offline};
use ferrum_alloy_diagnostics::rules::{Thresholds, analyze};
use proptest::prelude::*;
use serde_json::{Value, json};

const OK_TRACE: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
const REJECTED_TRACE: &str = "0af7651916cd43dd8448eb211c80319c";
const PHASE_TRACE: &str = "3c4d5e6f708192a3b4c5d6e7f8091a2b";
const T0: u64 = 1_790_000_000_000_000_000;
const MS: u64 = 1_000_000;

fn otlp_fixture(name: &str) -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/fixtures/otlp")
            .join(name),
    )
    .unwrap()
}

fn input() -> String {
    otlp_fixture("edge-alloy-trace.jsonl")
}

fn collector() -> Producer {
    Producer::new(ProducerKind::Collector, "ferrum-alloy-cli")
}

#[test]
fn file_with_several_traces_requires_a_selection() {
    let error = import(&input(), None, collector(), &ImportLimits::default()).unwrap_err();
    assert_eq!(error, ImportError::AmbiguousTrace(2));
    let ids = trace_ids(&input(), &ImportLimits::default()).unwrap();
    assert_eq!(ids, vec![REJECTED_TRACE.to_owned(), OK_TRACE.to_owned()]);
}

#[test]
fn imported_evidence_is_unverified_and_linked_by_parent_ids() {
    let report = import(
        &input(),
        Some(OK_TRACE),
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    assert_eq!(report.collection.method, CollectionMethod::OtlpFileImport);
    assert_eq!(report.collection.verification, Verification::Unverified);
    assert!(
        report
            .observations
            .iter()
            .all(|o| o.trust == Trust::Unverified)
    );
    assert_eq!(report.subject.request_id.as_deref(), Some("req-42"));
    assert_eq!(report.subject.route.as_deref(), Some("/orders/{id}"));

    let ttfb = report
        .observation("edge:00f067aa0ba902b7:backend_ttfb")
        .unwrap();
    assert_eq!(ttfb.duration_ms(), Some(910.0));
    assert_eq!(ttfb.attr("edge.response.streamed"), Some("true"));
    let server = report
        .observation("alloy:b7ad6b7169203331:time_to_headers")
        .unwrap();
    assert_eq!(
        server.span.as_ref().unwrap().parent_span_id.as_deref(),
        Some("00f067aa0ba902b7"),
        "the Alloy server span must be parented by the Edge SERVER span"
    );
    assert_eq!(
        server.interval,
        Some(Interval::new(
            1_790_000_000_700_000_000,
            1_790_000_000_830_000_000
        )),
        "the header phase ends at span start plus time to headers, not at the span end"
    );
    let op = report
        .observation("alloy:c1d2e3f405060708:operation")
        .unwrap();
    assert_eq!(op.attr("operation.kind"), Some("db"));

    let findings = analyze(&report, &Thresholds::default());
    let codes: Vec<&str> = findings.iter().map(|f| f.code.as_str()).collect();
    assert!(
        codes.contains(&"alloy.gateway.unattributed_interval"),
        "{codes:?}"
    );
    let dominance = by_code(&findings, "alloy.service.operation_dominates");
    assert_eq!(dominance.confidence, Confidence::Likely);
    assert!(dominance.missing_evidence.is_empty(), "{dominance:?}");
    for finding in &findings {
        assert_ne!(
            finding.confidence,
            Confidence::Confirmed,
            "file imports can never produce confirmed findings ({})",
            finding.code
        );
    }
}

#[test]
fn overlong_instance_identities_are_not_truncated_into_collisions() {
    // Two resources whose instance ids share their first 600 bytes must
    // stay distinct producers (truncation at 512 bytes would merge them
    // into one fake same-clock instance); the same long id twice stays equal.
    let prefix = "i".repeat(600);
    let with_instance = |instance: &str| -> String {
        let mut lines: Vec<String> = Vec::new();
        for line in input().lines() {
            let mut doc: Value = serde_json::from_str(line).unwrap();
            for rs in doc["resourceSpans"].as_array_mut().unwrap() {
                let attrs = rs["resource"]["attributes"].as_array_mut().unwrap();
                attrs.retain(|a| a["key"] != "service.instance.id");
                attrs.push(
                    json!({"key": "service.instance.id", "value": {"stringValue": instance}}),
                );
            }
            lines.push(doc.to_string());
        }
        lines.join("\n")
    };
    let instances = |text: &str| -> BTreeSet<Option<String>> {
        let report = import(text, Some(OK_TRACE), collector(), &ImportLimits::default()).unwrap();
        report
            .observations
            .iter()
            .map(|o| o.producer.instance.clone())
            .collect()
    };
    let a = with_instance(&format!("{prefix}-aaaa"));
    let b = with_instance(&format!("{prefix}-bbbb"));
    assert_ne!(
        instances(&a),
        instances(&b),
        "distinct long identities stay distinct"
    );
    // (No combined import: the same span ids under two different resources
    // are conflicting spans by design, which is its own error.)
    for text in [&a, &b] {
        let set = instances(text);
        assert!(
            set.iter().flatten().all(|s| s.starts_with("digest:")),
            "{set:?}"
        );
    }
    assert_eq!(instances(&a).len(), 1, "one identity stays one instance");
}

#[test]
fn bounded_otlp_text_keeps_short_values_whole_and_never_retains_long_prefixes() {
    let token = "Q7w8E9r0T1y2U3i4O5p6A7s8D9f0G1h2";
    let with_text = |value: &str| {
        let mut span = server_span(ORDERS_SPAN, None, 0);
        span["attributes"].as_array_mut().unwrap().extend([
            str_attr("alloy.request_id", value),
            str_attr("http.route", value),
        ]);
        import(
            &otlp(vec![alloy_resource(value, vec![span])]),
            None,
            collector(),
            &ImportLimits::default(),
        )
        .unwrap()
    };
    for value in ["s".repeat(512), "digest:ordinary-text".to_owned()] {
        let report = with_text(&value);
        assert_eq!(report.subject.request_id.as_deref(), Some(value.as_str()));
        assert_eq!(report.subject.service.as_deref(), Some(value.as_str()));
        assert_eq!(report.subject.route.as_deref(), Some(value.as_str()));
    }
    for prefix in ["x".repeat(500), "界".repeat(166)] {
        let report = with_text(&format!("{prefix}{token}tail"));
        let encoded = serde_json::to_string(&report).unwrap();
        assert!(!encoded.contains(&token[..8]), "{encoded}");
        let id = report.subject.request_id.as_deref().unwrap();
        assert!(id.starts_with("digest:"));
        assert!(id.len() <= 512);
    }
    let prefix = "x".repeat(600);
    assert_ne!(
        with_text(&format!("{prefix}-a")).subject.request_id,
        with_text(&format!("{prefix}-b")).subject.request_id,
        "distinct long values must not collapse to a common prefix or omission marker"
    );
}

#[test]
fn a_literal_identity_never_equals_another_identity_digest() {
    // For each identity key: a long identity becomes a digest; a resource
    // whose literal identity is that digest text must not become the same
    // producer instance (it would fake a shared clock).
    for key in ["service.instance.id", "host.name"] {
        let with_identity = |identity: &str| -> String {
            let mut lines: Vec<String> = Vec::new();
            for line in input().lines() {
                let mut doc: Value = serde_json::from_str(line).unwrap();
                for rs in doc["resourceSpans"].as_array_mut().unwrap() {
                    let attrs = rs["resource"]["attributes"].as_array_mut().unwrap();
                    attrs.retain(|a| a["key"] != "service.instance.id" && a["key"] != "host.name");
                    attrs.push(json!({"key": key, "value": {"stringValue": identity}}));
                }
                lines.push(doc.to_string());
            }
            lines.join("\n")
        };
        let instances = |text: &str| -> BTreeSet<String> {
            let report =
                import(text, Some(OK_TRACE), collector(), &ImportLimits::default()).unwrap();
            report
                .observations
                .iter()
                .filter_map(|o| o.producer.instance.clone())
                .collect()
        };
        let long = instances(&with_identity(&"l".repeat(600)));
        assert_eq!(long.len(), 1, "{key}: {long:?}");
        let digest = long.iter().next().unwrap().clone();
        assert!(digest.starts_with("digest:"), "{key}: {digest}");

        let literal = instances(&with_identity(&digest));
        assert_eq!(literal.len(), 1, "{key}: {literal:?}");
        assert_ne!(
            literal.iter().next().unwrap(),
            &digest,
            "{key}: a literal copy of a digest must not collide with it"
        );
        // Equal literal identities stay equal, and ordinary ones are kept.
        assert_eq!(literal, instances(&with_identity(&digest)), "{key}");
        assert_eq!(
            instances(&with_identity("orders-1")),
            BTreeSet::from(["orders-1".to_owned()]),
            "{key}"
        );
    }
}

#[test]
fn finalized_server_span_without_headers_keeps_its_total_duration() {
    // Remove the header-phase measurements from the Alloy SERVER span and
    // finalize it as cancelled before headers: the total duration and the
    // outcome are still service evidence; the missing phases stay absent.
    let mut lines: Vec<String> = Vec::new();
    for line in input().lines() {
        let mut doc: Value = serde_json::from_str(line).unwrap();
        for rs in doc["resourceSpans"].as_array_mut().unwrap() {
            for ss in rs["scopeSpans"].as_array_mut().unwrap() {
                for span in ss["spans"].as_array_mut().unwrap() {
                    if span["spanId"] == "b7ad6b7169203331" {
                        let attrs = span["attributes"].as_array_mut().unwrap();
                        attrs.retain(|a| {
                            ![
                                "alloy.server.time_to_headers_ms",
                                "alloy.server.body_duration_ms",
                                "http.response.status_code",
                            ]
                            .contains(&a["key"].as_str().unwrap_or(""))
                        });
                        for a in attrs.iter_mut() {
                            if a["key"] == "alloy.response.body.outcome" {
                                a["value"] = json!({"stringValue": "cancelled_before_headers"});
                            }
                        }
                    }
                }
            }
        }
        lines.push(doc.to_string());
    }
    let report = import(
        &lines.join("\n"),
        Some(OK_TRACE),
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    assert!(
        report
            .observation("alloy:b7ad6b7169203331:time_to_headers")
            .is_none(),
        "unmeasured header phase stays absent"
    );
    assert!(
        report.observation("alloy:b7ad6b7169203331:body").is_none(),
        "unmeasured body phase stays absent"
    );
    let total = report
        .observation("alloy:b7ad6b7169203331:duration")
        .expect("total duration survives");
    assert!(total.duration_ms().is_some_and(|v| v > 0.0), "{total:?}");
    let response = report
        .observation("alloy:b7ad6b7169203331:response")
        .expect("response event survives");
    assert_eq!(
        response.attr("body.outcome"),
        Some("cancelled_before_headers")
    );
}

#[test]
fn header_interval_anchors_at_middleware_entry_not_span_creation() {
    // Durations are measured from middleware entry; the span is timestamped
    // at creation, after preparation. With 100 ms of exported preparation,
    // the header phase must start (and end) 100 ms earlier than the
    // unadjusted span-start derivation.
    let mut lines: Vec<String> = Vec::new();
    for line in input().lines() {
        let mut doc: Value = serde_json::from_str(line).unwrap();
        for rs in doc["resourceSpans"].as_array_mut().unwrap() {
            for ss in rs["scopeSpans"].as_array_mut().unwrap() {
                for span in ss["spans"].as_array_mut().unwrap() {
                    if span["spanId"] == "b7ad6b7169203331" {
                        span["attributes"]
                            .as_array_mut()
                            .unwrap()
                            .push(json!({"key": "alloy.server.preparation_ms", "value": {"doubleValue": 100.0}}));
                    }
                }
            }
        }
        lines.push(doc.to_string());
    }
    let report = import(
        &lines.join("\n"),
        Some(OK_TRACE),
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    let server = report
        .observation("alloy:b7ad6b7169203331:time_to_headers")
        .unwrap();
    assert_eq!(
        server.interval,
        Some(Interval::new(
            1_790_000_000_600_000_000,
            1_790_000_000_730_000_000
        )),
        "span start (700 ms) minus preparation (100 ms), plus time to headers (130 ms)"
    );
}

#[test]
fn edge_unknown_sentinel_becomes_unavailable_not_zero() {
    let report = import(
        &input(),
        Some(REJECTED_TRACE),
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    let ttfb = report
        .observation("edge:1234567890abcdef:backend_ttfb")
        .unwrap();
    assert_eq!(ttfb.availability, Availability::Unavailable);
    assert_eq!(ttfb.value, None);
    assert_eq!(ttfb.duration_ms(), None);
    assert_eq!(ttfb.attr("producer.sentinel"), Some("-1"));

    let findings = analyze(&report, &Thresholds::default());
    let finding = findings
        .iter()
        .find(|f| f.code == "alloy.edge.no_backend_response_recorded")
        .unwrap();
    assert_eq!(finding.confidence, Confidence::Likely);
    assert!(
        finding
            .does_not_prove
            .iter()
            .any(|d| d.contains("never reached"))
    );
}

#[test]
fn malformed_ids_and_selection_are_rejected() {
    assert_eq!(
        import(
            &input(),
            Some("NOT-HEX"),
            collector(),
            &ImportLimits::default()
        )
        .unwrap_err(),
        ImportError::InvalidTraceId
    );
    let base64_ids = r#"{"resourceSpans":[{"resource":{},"scopeSpans":[{"scope":{"name":"ferrum-edge"},"spans":[{"traceId":"S/kvNXezTaajzpKdDg5HNg==","spanId":"APBnqgupArc=","kind":2}]}]}]}"#;
    assert_eq!(
        import(base64_ids, None, collector(), &ImportLimits::default()).unwrap_err(),
        ImportError::NoSpans(None)
    );
    assert!(matches!(
        import("{not json", None, collector(), &ImportLimits::default()).unwrap_err(),
        ImportError::InvalidJson { line: 1, .. }
    ));
}

#[test]
fn span_limit_is_enforced() {
    let mut limits = ImportLimits::default();
    limits.max_spans = 2;
    assert!(matches!(
        import(&input(), Some(OK_TRACE), collector(), &limits).unwrap_err(),
        ImportError::TooLarge(_)
    ));
}

/// One export request with `spans` as its only span list.
fn request_with(spans: Vec<Value>) -> String {
    let scope = json!({ "scope": { "name": "test" }, "spans": spans });
    json!({ "resourceSpans": [{ "resource": {}, "scopeSpans": [scope] }] }).to_string()
}

#[test]
fn malformed_span_entries_count_against_the_span_limit() {
    let mut limits = ImportLimits::default();
    limits.max_spans = 2;
    let too_many = ImportError::TooLarge("more than 2 spans".into());
    let malformed = json!({ "name": "no ids" });
    let valid = json!({ "traceId": OK_TRACE, "spanId": "00f067aa0ba902b7", "kind": 2 });

    let three = request_with(vec![malformed.clone(); 3]);
    assert_eq!(trace_ids(&three, &limits).unwrap_err(), too_many);
    let error = import(&three, None, collector(), &limits).unwrap_err();
    assert_eq!(error, too_many);
    let two = request_with(vec![malformed.clone(); 2]);
    assert!(trace_ids(&two, &limits).unwrap().is_empty());

    // Valid and malformed entries share one budget, across lines.
    let lines = [
        request_with(vec![malformed.clone(), valid.clone()]),
        request_with(vec![malformed.clone()]),
    ];
    let joined = lines.join("\n");
    assert_eq!(trace_ids(&joined, &limits).unwrap_err(), too_many);
    let within = request_with(vec![malformed, valid]);
    assert_eq!(trace_ids(&within, &limits).unwrap(), [OK_TRACE]);
}

/// Selecting one trace of a mixed export gives the report of an export that
/// holds only that trace.
#[test]
fn a_selected_trace_imports_as_if_it_were_alone() {
    const ATTEMPT_TRACE: &str = "5bf92f3577b34da6a3ce929d0e0e4736";
    let mixed: Vec<String> = [
        "edge-alloy-trace.jsonl",
        "edge-attempt-spans.jsonl",
        "body-phase-operation.jsonl",
    ]
    .iter()
    .flat_map(|name| {
        let mut text = otlp_fixture(name);
        if *name == "edge-attempt-spans.jsonl" {
            // It reuses the main trace's ids with other content.
            text = text.replace(OK_TRACE, ATTEMPT_TRACE);
        }
        text.lines().map(str::to_owned).collect::<Vec<_>>()
    })
    .collect();
    let mixed = mixed.join("\n");
    let limits = ImportLimits::default();
    let ids = trace_ids(&mixed, &limits).unwrap();
    assert_eq!(ids.len(), 4, "{ids:?}");
    assert!(ids.is_sorted());
    for id in &ids {
        let alone: Vec<String> = mixed
            .lines()
            .map(|line| {
                let mut value: Value = serde_json::from_str(line).unwrap();
                for resource in value["resourceSpans"].as_array_mut().unwrap() {
                    for scope in resource["scopeSpans"].as_array_mut().unwrap() {
                        let spans = scope["spans"].as_array_mut().unwrap();
                        spans.retain(|span| span["traceId"] == **id);
                    }
                }
                value.to_string()
            })
            .collect();
        let alone = alone.join("\n");
        let select = |input: &str, id| import(input, id, collector(), &limits).unwrap();
        let expected = select(&alone, None);
        assert!(!expected.observations.is_empty(), "{id}");
        assert_eq!(expected.subject.trace_id.as_ref(), Some(id));
        assert_eq!(select(&mixed, Some(id)), expected);
        assert_eq!(select(&alone, Some(id)), expected);
    }
}

/// The whole input is checked whatever is selected: an error after the
/// selected spans, or after the traces became ambiguous, still wins.
#[test]
fn a_later_error_wins_over_the_selection() {
    let trace = |id: &str| {
        request_with(vec![
            json!({ "traceId": id, "spanId": "00f067aa0ba902b7", "kind": 2 }),
        ])
    };
    let lines = [trace(OK_TRACE), trace(REJECTED_TRACE)].join("\n");
    let absent = "f".repeat(32);
    let mut limits = ImportLimits::default();
    limits.max_spans = 2;
    limits.max_depth = 16;
    let deep = "[".repeat(17);
    let third = trace(OK_TRACE);
    for (tail, expected) in [
        ("{not json", None),
        (deep.as_str(), Some("line 3 nesting exceeds 16")),
        (third.as_str(), Some("more than 2 spans")),
    ] {
        let input = format!("{lines}\n{tail}\n");
        let check = |error: ImportError| match expected {
            Some(message) => assert_eq!(error, ImportError::TooLarge(message.into())),
            None => assert!(matches!(error, ImportError::InvalidJson { line: 3, .. })),
        };
        check(trace_ids(&input, &limits).unwrap_err());
        for id in [None, Some(OK_TRACE), Some(absent.as_str())] {
            check(import(&input, id, collector(), &limits).unwrap_err());
        }
    }
    assert_eq!(
        import(&lines, Some(&absent), collector(), &limits).unwrap_err(),
        ImportError::NoSpans(Some(absent.clone()))
    );
    assert_eq!(
        import(&lines, None, collector(), &limits).unwrap_err(),
        ImportError::AmbiguousTrace(2)
    );
}

fn by_code<'a>(findings: &'a [Finding], code: &str) -> &'a Finding {
    findings
        .iter()
        .find(|f| f.code == code)
        .unwrap_or_else(|| panic!("no finding {code}; got {:?}", codes(findings)))
}

fn codes(findings: &[Finding]) -> Vec<&str> {
    findings.iter().map(|f| f.code.as_str()).collect()
}

fn str_attr(key: &str, value: &str) -> Value {
    json!({ "key": key, "value": { "stringValue": value } })
}

fn f64_attr(key: &str, value: f64) -> Value {
    json!({ "key": key, "value": { "doubleValue": value } })
}

/// An Alloy SERVER span that produced headers after `time_to_headers_ms` and
/// finalized its body at 1,000 ms, with one child database operation.
struct PhaseCase {
    time_to_headers_ms: f64,
    op_start_ms: u64,
    op_len_ms: u64,
    op_recorded_ms: f64,
    instance: Option<&'static str>,
    /// Ordinary Alloy spans (no Alloy measurement) between the server and
    /// the operation, outermost first; their parents are given explicitly
    /// so hostile lineage can be built too.
    wrappers: Vec<(&'static str, &'static str)>,
    /// The instrumentation scope every span is exported under.
    scope: &'static str,
}

impl PhaseCase {
    /// Headers at 100 ms and an operation over `[op_start_ms, op_start_ms + op_len_ms]`.
    fn op(op_start_ms: u64, op_len_ms: u64) -> Self {
        Self {
            time_to_headers_ms: 100.0,
            op_start_ms,
            op_len_ms,
            op_recorded_ms: op_len_ms as f64,
            instance: Some("orders-1"),
            wrappers: Vec::new(),
            scope: "ferrum-alloy-telemetry",
        }
    }

    fn otlp(&self) -> String {
        let mut resource = vec![str_attr("service.name", "orders-api")];
        if let Some(instance) = self.instance {
            resource.push(str_attr("service.instance.id", instance));
        }
        let server = json!({
            "traceId": PHASE_TRACE,
            "spanId": "b7ad6b7169203331",
            "name": "GET /orders/export",
            "kind": 2,
            "startTimeUnixNano": T0.to_string(),
            "endTimeUnixNano": (T0 + 1_000 * MS).to_string(),
            "attributes": [
                f64_attr("alloy.server.time_to_headers_ms", self.time_to_headers_ms),
                f64_attr("alloy.server.body_duration_ms", 900.0),
                f64_attr("alloy.server.duration_ms", 1_000.0),
                str_attr("alloy.response.body.outcome", "completed"),
            ],
        });
        let op_start = T0 + self.op_start_ms * MS;
        let mut spans = vec![server];
        for (span_id, parent) in &self.wrappers {
            spans.push(json!({
                "traceId": PHASE_TRACE,
                "spanId": span_id,
                "parentSpanId": parent,
                "name": "handler step",
                "kind": 1,
                "startTimeUnixNano": T0.to_string(),
                "endTimeUnixNano": (T0 + 100 * MS).to_string(),
                "attributes": [str_attr("code.function", "load_rows")],
            }));
        }
        let op_parent = self
            .wrappers
            .last()
            .map_or("b7ad6b7169203331", |(id, _)| *id);
        let operation = json!({
            "traceId": PHASE_TRACE,
            "spanId": "c1d2e3f405060708",
            "parentSpanId": op_parent,
            "name": "orders.rows",
            "kind": 3,
            "startTimeUnixNano": op_start.to_string(),
            "endTimeUnixNano": (op_start + self.op_len_ms * MS).to_string(),
            "attributes": [
                f64_attr("alloy.operation.duration_ms", self.op_recorded_ms),
                str_attr("alloy.operation.name", "orders.rows"),
                str_attr("alloy.operation.kind", "db"),
            ],
        });
        spans.push(operation);
        json!({
            "resourceSpans": [{
                "resource": { "attributes": resource },
                "scopeSpans": [{
                    "scope": { "name": self.scope },
                    "spans": spans,
                }],
            }],
        })
        .to_string()
    }

    fn report(&self) -> DiagnosticReport {
        import(&self.otlp(), None, collector(), &ImportLimits::default()).unwrap()
    }

    fn findings(&self) -> Vec<Finding> {
        analyze(&self.report(), &Thresholds::default())
    }
}

const HEADER_PHASE_CODES: &[&str] = &[
    "alloy.service.operation_dominates",
    "alloy.evidence.operation_exceeds_enclosing",
];

fn assert_not_blamed_on_headers(case: &PhaseCase) {
    let findings = case.findings();
    for code in HEADER_PHASE_CODES {
        assert!(
            !codes(&findings).contains(code),
            "operation at {} ms for {} ms must not be compared with time to headers: {:?}",
            case.op_start_ms,
            case.op_len_ms,
            codes(&findings)
        );
    }
}

#[test]
fn header_interval_ends_at_time_to_headers_not_at_span_end() {
    let report = import(
        &PhaseCase::op(200, 200).otlp(),
        None,
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    let server = report
        .observation("alloy:b7ad6b7169203331:time_to_headers")
        .unwrap();
    assert_eq!(server.interval, Some(Interval::new(T0, T0 + 100 * MS)));
}

#[test]
fn time_to_headers_that_does_not_fit_its_span_leaves_the_interval_unknown() {
    let case = PhaseCase {
        time_to_headers_ms: 2_000.0,
        ..PhaseCase::op(10, 80)
    };
    let report = import(&case.otlp(), None, collector(), &ImportLimits::default()).unwrap();
    let server = report
        .observation("alloy:b7ad6b7169203331:time_to_headers")
        .unwrap();
    assert_eq!(server.duration_ms(), Some(2_000.0));
    assert_eq!(server.interval, None, "never manufacture a header phase");
}

#[test]
fn operations_after_headers_are_not_blamed_on_time_to_headers() {
    // Longer than time to headers, shorter than it, and starting exactly at
    // the headers boundary.
    for (start, len) in [(200, 200), (200, 80), (100, 60), (500, 400)] {
        assert_not_blamed_on_headers(&PhaseCase::op(start, len));
    }
}

#[test]
fn body_phase_fixture_does_not_blame_the_database_on_time_to_headers() {
    let report = import(
        &otlp_fixture("body-phase-operation.jsonl"),
        None,
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    let server = report
        .observation("alloy:b7ad6b7169203331:time_to_headers")
        .unwrap();
    assert_eq!(server.interval, Some(Interval::new(T0, T0 + 100 * MS)));
    let findings = analyze(&report, &Thresholds::default());
    for code in HEADER_PHASE_CODES {
        assert!(!codes(&findings).contains(code), "{:?}", codes(&findings));
    }
    let streaming = by_code(&findings, "alloy.response.streaming_dominates");
    assert_eq!(streaming.confidence, Confidence::Likely);
}

#[test]
fn operations_crossing_the_headers_boundary_are_not_compared() {
    // Each starts before headers were produced and ends after them.
    for (start, len) in [(50, 100), (50, 80), (0, 150), (90, 30)] {
        assert_not_blamed_on_headers(&PhaseCase::op(start, len));
    }
}

#[test]
fn header_phase_operation_still_dominates() {
    for (start, len) in [(10, 80), (0, 100), (5, 60)] {
        let findings = PhaseCase::op(start, len).findings();
        let finding = by_code(&findings, "alloy.service.operation_dominates");
        assert_eq!(finding.confidence, Confidence::Likely, "{finding:?}");
        assert_eq!(finding.severity, Severity::Warning);
        assert!(finding.missing_evidence.is_empty(), "{finding:?}");
        assert!(finding.explanation.contains("orders.rows"));
    }
}

#[test]
fn nested_operation_longer_than_the_header_phase_is_conflicting() {
    let case = PhaseCase {
        op_recorded_ms: 150.0,
        ..PhaseCase::op(10, 80)
    };
    let findings = case.findings();
    let finding = by_code(&findings, "alloy.evidence.operation_exceeds_enclosing");
    assert_eq!(finding.confidence, Confidence::ConflictingEvidence);
    let found = codes(&findings);
    assert!(
        !found.contains(&"alloy.service.operation_dominates"),
        "{found:?}"
    );
}

#[test]
fn unplaced_operation_is_unknown_rather_than_likely() {
    let unnamed_instance = PhaseCase {
        instance: None,
        ..PhaseCase::op(200, 80)
    };
    // Headers claimed after the span ended: the header phase is unknown.
    let unknown_phase = PhaseCase {
        time_to_headers_ms: 1_100.0,
        ..PhaseCase::op(10, 900)
    };
    for case in [unnamed_instance, unknown_phase] {
        let findings = case.findings();
        let finding = by_code(&findings, "alloy.service.operation_dominates");
        assert_eq!(finding.confidence, Confidence::Unknown, "{finding:?}");
        assert_eq!(finding.severity, Severity::Info);
        assert!(
            finding
                .missing_evidence
                .iter()
                .any(|m| m.contains("inside the header phase")),
            "{finding:?}"
        );
        assert!(
            finding
                .does_not_prove
                .iter()
                .any(|d| d.contains("ran before response headers were produced")),
            "{finding:?}"
        );
    }
}

const ORDERS_SPAN: &str = "b7ad6b7169203331";
const BILLING_SPAN: &str = "d4e5f60718293a4b";

/// One resource of Alloy spans, named by its resource `service.name` only,
/// as Alloy's own OTLP export names it.
fn alloy_resource(service: &str, spans: Vec<Value>) -> Value {
    json!({
        "resource": { "attributes": [str_attr("service.name", service)] },
        "scopeSpans": [{
            "scope": { "name": "ferrum-alloy-telemetry" },
            "spans": spans,
        }],
    })
}

/// An Alloy SERVER span recording every server phase: five observations.
fn server_span(span_id: &str, parent: Option<&str>, start_ms: u64) -> Value {
    let start = T0 + start_ms * MS;
    let mut span = json!({
        "traceId": PHASE_TRACE,
        "spanId": span_id,
        "name": "GET /orders",
        "kind": 2,
        "startTimeUnixNano": start.to_string(),
        "endTimeUnixNano": (start + 200 * MS).to_string(),
        "attributes": [
            f64_attr("alloy.server.time_to_headers_ms", 100.0),
            f64_attr("alloy.server.body_duration_ms", 100.0),
            f64_attr("alloy.server.duration_ms", 200.0),
            f64_attr("alloy.admission.wait_ms", 0.0),
        ],
    });
    if let Some(parent) = parent {
        span["parentSpanId"] = json!(parent);
    }
    span
}

fn otlp(resources: Vec<Value>) -> String {
    json!({ "resourceSpans": resources }).to_string()
}

/// One trace of `count` Alloy SERVER spans with distinct span ids.
fn many_server_spans(count: u64) -> String {
    let spans = (1..=count)
        .map(|i| server_span(&format!("{i:016x}"), None, i))
        .collect();
    otlp(vec![alloy_resource("orders-api", spans)])
}

/// Serializes an imported report and reads it back with the default limits.
fn round_trip(report: &DiagnosticReport) -> DiagnosticReport {
    let bytes = serde_json::to_vec(report).unwrap();
    parse_offline(&bytes, &Limits::default()).unwrap().report
}

#[test]
fn resource_service_name_names_the_service() {
    let spans = vec![server_span(ORDERS_SPAN, None, 0)];
    let input = otlp(vec![alloy_resource("orders-api", spans)]);
    let imported = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    for report in [round_trip(&imported), imported] {
        assert_eq!(report.subject.service.as_deref(), Some("orders-api"));
        assert_eq!(report.observations.len(), 5);
        for observation in &report.observations {
            let (scope, id) = (&observation.scope, &observation.id);
            assert_eq!(scope.service.as_deref(), Some("orders-api"), "{id}");
            assert_eq!(scope.gateway, None, "{id}");
            // The producer names the telemetry library, not the service.
            assert_eq!(observation.producer.name, "ferrum-alloy-telemetry");
        }
    }
}

#[test]
fn edge_resource_service_name_names_the_gateway_not_the_service() {
    let imported = import(
        &input(),
        Some(OK_TRACE),
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    let report = round_trip(&imported);
    assert_eq!(report.subject.service.as_deref(), Some("orders-api"));
    let edge = report.observation("edge:00f067aa0ba902b7:total").unwrap();
    assert_eq!(edge.scope.gateway.as_deref(), Some("edge-public"));
    assert_eq!(edge.scope.service, None);
    let op = report
        .observation("alloy:c1d2e3f405060708:operation")
        .unwrap();
    assert_eq!(op.scope.service.as_deref(), Some("orders-api"));
    assert_eq!(op.scope.gateway, None);
}

#[test]
fn trace_across_services_keeps_each_name_on_its_observations() {
    let orders = alloy_resource("orders-api", vec![server_span(ORDERS_SPAN, None, 0)]);
    let billing_span = server_span(BILLING_SPAN, Some(ORDERS_SPAN), 20);
    let billing = alloy_resource("billing-api", vec![billing_span]);
    let input = otlp(vec![orders, billing]);
    let imported = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    for report in [round_trip(&imported), imported] {
        assert_eq!(report.subject.service, None, "several services");
        for (span, service) in [(ORDERS_SPAN, "orders-api"), (BILLING_SPAN, "billing-api")] {
            let names: Vec<Option<&str>> = report
                .observations
                .iter()
                .filter(|o| o.span.as_ref().is_some_and(|s| s.span_id == span))
                .map(|o| o.scope.service.as_deref())
                .collect();
            assert_eq!(names, vec![Some(service); 5], "{span}");
        }
    }
}

#[test]
fn trace_at_the_observation_limit_reads_back() {
    // 1,000 spans yield exactly the default limit of 5,000 observations.
    let report = import(
        &many_server_spans(1_000),
        None,
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    assert_eq!(report.observations.len(), 5_000);
    assert_eq!(round_trip(&report).observations.len(), 5_000);
}

#[test]
fn analysis_handles_maximum_cardinality_otlp_with_bounded_ancestry() {
    let server_count = 999;
    let mut spans: Vec<Value> = (1..=server_count)
        .map(|number| {
            let span_id = format!("{number:016x}");
            let parent = (number > 1).then(|| format!("{:016x}", number - 1));
            server_span(&span_id, parent.as_deref(), number)
        })
        .collect();
    let deepest_server = format!("{server_count:016x}");
    for number in 1..=5 {
        spans.push(json!({
            "traceId": PHASE_TRACE,
            "spanId": format!("{:016x}", server_count + number),
            "parentSpanId": deepest_server,
            "name": "orders.rows",
            "kind": 3,
            "startTimeUnixNano": T0.to_string(),
            "endTimeUnixNano": (T0 + MS).to_string(),
            "attributes": [f64_attr("alloy.operation.duration_ms", 1.0)],
        }));
    }
    let report = import(
        &otlp(vec![alloy_resource("orders-api", spans)]),
        None,
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();

    assert_eq!(report.observations.len(), 5_000);
    let _findings = analyze(&report, &Thresholds::default());
}

#[test]
fn trace_beyond_the_observation_limit_is_rejected_not_truncated() {
    // Well within the input bounds, but 5,005 observations are more than
    // `parse_offline` accepts by default.
    let input = many_server_spans(1_001);
    let error = import(&input, None, collector(), &ImportLimits::default()).unwrap_err();
    let ImportError::ReportRejected(message) = &error else {
        panic!("{error:?}");
    };
    assert!(message.contains("more than 5000 observations"), "{message}");
}

#[test]
fn report_beyond_the_byte_limit_is_rejected() {
    let mut limits = ImportLimits::default();
    limits.report.max_bytes = 2_000;
    let error = import(&many_server_spans(10), None, collector(), &limits).unwrap_err();
    assert!(
        matches!(&error, ImportError::ReportRejected(m) if m.contains("2000 bytes")),
        "{error}"
    );
}

#[test]
fn exact_duplicate_spans_are_ignored_with_a_note() {
    // A collector retry can write the same span record twice.
    let span = server_span(ORDERS_SPAN, None, 0);
    let spans = vec![span.clone(), span.clone(), span];
    let input = otlp(vec![alloy_resource("orders-api", spans)]);
    let imported = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    for report in [round_trip(&imported), imported] {
        assert_eq!(report.observations.len(), 5);
        let notes = &report.collection.notes;
        let note = "2 duplicate span record(s) ignored";
        assert!(notes.iter().any(|n| n == note), "{notes:?}");
    }
}

#[test]
fn conflicting_records_of_one_span_are_rejected() {
    let spans = vec![
        server_span(ORDERS_SPAN, None, 0),
        server_span(ORDERS_SPAN, None, 5),
    ];
    let input = otlp(vec![alloy_resource("orders-api", spans)]);
    let error = import(&input, None, collector(), &ImportLimits::default()).unwrap_err();
    let expected = ImportError::ConflictingSpans(ORDERS_SPAN.to_owned());
    assert_eq!(error, expected);
    assert_eq!(
        error.to_string(),
        format!("span {ORDERS_SPAN} appears twice with different content")
    );
}

#[test]
fn spans_too_far_apart_are_rejected_with_their_times() {
    let later_ms = 25 * 60 * 60 * 1_000;
    let spans = vec![
        server_span(ORDERS_SPAN, None, 0),
        server_span(BILLING_SPAN, None, later_ms),
    ];
    let input = otlp(vec![alloy_resource("orders-api", spans)]);
    let error = import(&input, None, collector(), &ImportLimits::default()).unwrap_err();
    let ImportError::ReportRejected(message) = &error else {
        panic!("{error:?}");
    };
    assert!(message.contains("time range too wide"), "{message}");
    assert!(message.contains(&format!("from {T0} to ")), "{message}");
    let range = "25.0 h apart; the limit is 24 h";
    assert!(message.contains(range), "{message}");
    assert!(!message.contains("/observations"), "{message}");
}

#[test]
fn empty_resource_service_name_names_nothing() {
    let mut named = server_span(ORDERS_SPAN, None, 0);
    named["attributes"]
        .as_array_mut()
        .unwrap()
        .push(str_attr("service.name", "orders-api"));
    let cases = [
        (named, Some("orders-api")),
        (server_span(ORDERS_SPAN, None, 0), None),
    ];
    for (span, expected) in cases {
        // The empty resource name neither hides the span attribute nor
        // becomes the subject's service.
        let input = otlp(vec![alloy_resource("", vec![span])]);
        let report = import(&input, None, collector(), &ImportLimits::default()).unwrap();
        assert_eq!(report.subject.service.as_deref(), expected);
        for observation in &report.observations {
            assert_eq!(observation.scope.service.as_deref(), expected);
        }
    }
}

const GATEWAY_SPAN: &str = "00f067aa0ba902b7";
const FIRST_ATTEMPT: &str = "a1a1a1a1a1a1a1a1";
const SECOND_ATTEMPT: &str = "a2a2a2a2a2a2a2a2";
const RETRIED_SPAN: &str = "c3c3c3c3c3c3c3c3";

/// One resource of Ferrum Edge spans.
fn edge_resource(spans: Vec<Value>) -> Value {
    json!({
        "resource": { "attributes": [
            str_attr("service.name", "edge-public"),
            str_attr("telemetry.sdk.name", "ferrum-edge"),
        ] },
        "scopeSpans": [{
            "scope": { "name": "ferrum-edge" },
            "spans": spans,
        }],
    })
}

/// An Edge SERVER span for a streamed response.
fn gateway_span(backend_ttfb_ms: f64) -> Value {
    json!({
        "traceId": PHASE_TRACE,
        "spanId": GATEWAY_SPAN,
        "name": "GET orders",
        "kind": 2,
        "startTimeUnixNano": T0.to_string(),
        "endTimeUnixNano": (T0 + 1_000 * MS).to_string(),
        "attributes": [
            f64_attr("gateway.latency.total_ms", 1_000.0),
            f64_attr("gateway.latency.backend_ttfb_ms", backend_ttfb_ms),
            { "key": "gateway.response.streamed", "value": { "boolValue": true } },
        ],
    })
}

/// An Edge v0.9.9 CLIENT span for backend attempt `number`, a child of the
/// gateway span, with the connection evidence emitted by Edge.
fn attempt_span(span_id: &str, number: u32, start_ms: u64) -> Value {
    let start = T0 + start_ms * MS;
    let mut attributes = vec![json!({
        "key": "gateway.backend.attempt",
        "value": { "intValue": number.to_string() }
    })];
    if number == 1 {
        attributes.push(f64_attr("gateway.backend.connection.setup_ms", 12.5));
    }
    attributes.push(json!({
        "key": "gateway.backend.connection.reused",
        "value": { "boolValue": number > 1 }
    }));
    if number > 1 {
        attributes.push(json!({
            "key": "gateway.backend.retry_reason",
            "value": { "stringValue": "connection_failure" }
        }));
    }
    json!({
        "traceId": PHASE_TRACE,
        "spanId": span_id,
        "parentSpanId": GATEWAY_SPAN,
        "name": "GET",
        "kind": 3,
        "startTimeUnixNano": start.to_string(),
        "endTimeUnixNano": (start + 250 * MS).to_string(),
        "attributes": attributes,
    })
}

#[test]
fn edge_attempt_span_links_the_service_to_the_gateway_request() {
    let edge = vec![gateway_span(300.0), attempt_span(FIRST_ATTEMPT, 1, 10)];
    let alloy = vec![server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20)];
    let resources = vec![edge_resource(edge), alloy_resource("orders-api", alloy)];
    let input = otlp(resources);
    let imported = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    let report = round_trip(&imported);
    let attempt = report
        .observation(&format!("edge:{FIRST_ATTEMPT}:attempt"))
        .unwrap();
    assert_eq!(attempt.name, "edge.backend.attempt");
    assert_eq!(attempt.attr("attempt"), Some("1"));
    assert_eq!(attempt.scope.gateway.as_deref(), Some("edge-public"));
    assert_eq!(
        attempt.span.as_ref().unwrap().parent_span_id.as_deref(),
        Some(GATEWAY_SPAN)
    );
    // The link, attempt duration, setup timing, and connection reuse are imported.
    let from_attempt = report
        .observations
        .iter()
        .filter(|o| o.span.as_ref().is_some_and(|s| s.span_id == FIRST_ATTEMPT))
        .count();
    assert_eq!(from_attempt, 4);
    assert_eq!(attempt.value, None);
    let timing = report
        .observation(&format!("edge:{FIRST_ATTEMPT}:attempt_duration"))
        .unwrap();
    assert_eq!(timing.name, "edge.backend.attempt.duration");
    assert_eq!(timing.scope.attempt, Some(1));
    assert_eq!(timing.duration_ms(), Some(250.0));
    let setup = report
        .observation(&format!("edge:{FIRST_ATTEMPT}:connection_setup"))
        .unwrap();
    assert_eq!(setup.name, "edge.backend.connection.setup");
    assert_eq!(setup.duration_ms(), Some(12.5));
    let reused = report
        .observation(&format!("edge:{FIRST_ATTEMPT}:connection_reused"))
        .unwrap();
    assert_eq!(reused.attr("reused"), Some("false"));

    let findings = analyze(&report, &Thresholds::default());
    let found = codes(&findings);
    assert!(
        !found.contains(&"alloy.telemetry.service_span_missing"),
        "the service span is linked through the attempt: {found:?}"
    );
    let residual = by_code(&findings, "alloy.gateway.unattributed_interval");
    assert_eq!(residual.confidence, Confidence::Likely);
    assert!(
        residual.explanation.contains("150.0 ms"),
        "{}",
        residual.explanation
    );
    // The attempt measured its setup, so setup timing is not missing, and
    // other attempts and backoff lie outside the attempt span.
    assert!(
        !residual
            .missing_evidence
            .iter()
            .any(|m| m == "gateway connection setup timing"),
        "{residual:?}"
    );
    let retries = residual
        .alternatives
        .iter()
        .any(|a| a.contains("gateway retries"));
    assert!(!retries, "{residual:?}");
}

#[test]
fn edge_retry_attempt_spans_report_several_service_attempts() {
    let edge = vec![
        gateway_span(450.0),
        attempt_span(FIRST_ATTEMPT, 1, 10),
        attempt_span(SECOND_ATTEMPT, 2, 360),
    ];
    let alloy = vec![
        server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20),
        server_span(RETRIED_SPAN, Some(SECOND_ATTEMPT), 370),
    ];
    let resources = vec![edge_resource(edge), alloy_resource("orders-api", alloy)];
    let input = otlp(resources);
    let report = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    let reused_setup = report
        .observation(&format!("edge:{SECOND_ATTEMPT}:connection_setup"))
        .unwrap();
    assert_eq!(reused_setup.availability, Availability::NotApplicable);
    let findings = analyze(&report, &Thresholds::default());
    let found = codes(&findings);
    let multiple = by_code(&findings, "alloy.gateway.multiple_service_attempts");
    assert_eq!(multiple.confidence, Confidence::Likely);
    assert!(multiple.explanation.contains("attempt 1"));
    assert!(multiple.explanation.contains("attempt 2"));
    assert!(
        multiple
            .evidence
            .iter()
            .any(|e| e.key == catalog::EDGE_BACKEND_CONNECTION_SETUP)
    );
    assert!(
        multiple
            .evidence
            .iter()
            .any(|e| e.key == "gateway.backend.connection.reused")
    );
    assert!(
        multiple
            .evidence
            .iter()
            .any(|e| e.key == "gateway.backend.retry_reason" && e.attempt == Some(2))
    );
    for code in [
        "alloy.gateway.unattributed_interval",
        "alloy.gateway.timings_not_comparable",
        "alloy.evidence.service_exceeds_gateway",
        "alloy.telemetry.service_span_missing",
    ] {
        assert!(!found.contains(&code), "{code}: {found:?}");
    }
    assert!(multiple.evidence.iter().any(|e| e.attempt == Some(1)));
    assert!(multiple.evidence.iter().any(|e| e.attempt == Some(2)));
    // Attempt 1 measured its setup and attempt 2 reused the connection.
    assert!(multiple.missing_evidence.is_empty(), "{multiple:?}");
}

#[test]
fn multiple_service_spans_without_attempt_spans_keep_the_legacy_r003_output() {
    let edge = vec![gateway_span(450.0)];
    let alloy = vec![
        server_span(ORDERS_SPAN, Some(GATEWAY_SPAN), 20),
        server_span(RETRIED_SPAN, Some(GATEWAY_SPAN), 370),
    ];
    let report = import(
        &otlp(vec![
            edge_resource(edge),
            alloy_resource("orders-api", alloy),
        ]),
        None,
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    let findings = analyze(&report, &Thresholds::default());
    let multiple = by_code(&findings, "alloy.gateway.multiple_service_attempts");
    assert_eq!(multiple.rule_version, 4);
    assert_eq!(
        multiple.explanation,
        "2 service server spans are linked to the same gateway span, directly or through gateway backend attempt spans, so these are probably separate attempts. Ferrum Edge v0.9.8 reuses one traceparent for every retry attempt; v0.9.9 and later export a span per attempt, but this report has no gateway backend attempt span with a duration for this request, so per-attempt timing cannot be compared. Gateway and service timings are not compared."
    );
    assert_eq!(
        multiple.missing_evidence,
        ["per-attempt gateway spans or attempt identifiers"]
    );
}

#[test]
fn committed_attempt_span_fixture_imports_per_attempt_timing() {
    let report = import(
        include_str!("../../../contracts/fixtures/otlp/edge-attempt-spans.jsonl"),
        None,
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    // The service span comes from its own resource, not from the gateway's.
    let service = report
        .observation("alloy:c3c3c3c3c3c3c3c3:time_to_headers")
        .unwrap();
    assert_eq!(service.producer.kind, ProducerKind::Alloy);
    assert_eq!(service.producer.instance.as_deref(), Some("orders-1"));
    let timing = report
        .observation("edge:a1a1a1a1a1a1a1a1:attempt_duration")
        .unwrap();
    assert_eq!(timing.producer.version.as_deref(), Some("0.9.9"));
    assert_eq!(timing.duration_ms(), Some(452.0));
    let findings = analyze(&report, &Thresholds::default());
    let residual = by_code(&findings, "alloy.gateway.unattributed_interval");
    assert!(
        residual
            .evidence
            .iter()
            .any(|e| e.key == catalog::EDGE_BACKEND_ATTEMPT_DURATION)
    );
    assert!(
        residual
            .evidence
            .iter()
            .any(|e| e.key == catalog::EDGE_BACKEND_CONNECTION_SETUP)
    );
    assert!(
        residual.explanation.contains("352.0 ms"),
        "{}",
        residual.explanation
    );
    assert!(
        !residual
            .missing_evidence
            .iter()
            .any(|m| m == "gateway connection setup timing"),
        "{residual:?}"
    );
}

#[test]
fn committed_v098_fixture_preserves_multiple_attempt_refusal() {
    let report = import(
        include_str!("../../../contracts/fixtures/otlp/edge-no-attempt-spans.jsonl"),
        None,
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    let ttfb = report
        .observation("edge:00f067aa0ba902b7:backend_ttfb")
        .unwrap();
    assert_eq!(ttfb.producer.version.as_deref(), Some("0.9.8"));
    let findings = analyze(&report, &Thresholds::default());
    let multiple = by_code(&findings, "alloy.gateway.multiple_service_attempts");
    assert_eq!(multiple.rule_version, 4);
    assert!(
        multiple
            .explanation
            .contains("Gateway and service timings are not compared.")
    );
    assert_eq!(
        multiple.missing_evidence,
        ["per-attempt gateway spans or attempt identifiers"]
    );
}

/// `span` with its `gateway.response.streamed` attribute set to `streamed`,
/// or without one.
fn with_streamed(mut span: Value, streamed: Option<bool>) -> Value {
    let key = "gateway.response.streamed";
    let attributes = span["attributes"].as_array_mut().unwrap();
    attributes.retain(|a| a["key"] != key);
    if let Some(streamed) = streamed {
        attributes.push(json!({
            "key": key,
            "value": { "boolValue": streamed }
        }));
    }
    span
}

/// `span` with the double attribute `key` set to `value`.
fn with_f64(mut span: Value, key: &str, value: f64) -> Value {
    let attributes = span["attributes"].as_array_mut().unwrap();
    attributes.retain(|a| a["key"] != key);
    attributes.push(f64_attr(key, value));
    span
}

/// An attempt span with only its attempt number, as from a pool that reports
/// no connection evidence (the bundled HTTP/1.1 client, for example).
fn bare_attempt_span(span_id: &str, number: u32, start_ms: u64) -> Value {
    let mut span = attempt_span(span_id, number, start_ms);
    span["attributes"]
        .as_array_mut()
        .unwrap()
        .retain(|a| a["key"] == "gateway.backend.attempt");
    span
}

/// Imports Edge and Alloy spans of one trace and runs the rules.
fn analyze_spans(edge: Vec<Value>, alloy: Vec<Value>) -> (DiagnosticReport, Vec<Finding>) {
    let resources = vec![edge_resource(edge), alloy_resource("orders-api", alloy)];
    let input = otlp(resources);
    let imported = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    let report = round_trip(&imported);
    let findings = analyze(&report, &Thresholds::default());
    (report, findings)
}

#[test]
fn a_service_outlasting_its_attempt_is_conflicting_and_not_compared() {
    let edge = vec![
        gateway_span(450.0),
        attempt_span(FIRST_ATTEMPT, 1, 10),
        attempt_span(SECOND_ATTEMPT, 2, 360),
    ];
    let slow = server_span(RETRIED_SPAN, Some(SECOND_ATTEMPT), 370);
    let slow = with_f64(slow, "alloy.server.time_to_headers_ms", 300.0);
    let slow = with_f64(slow, "alloy.server.duration_ms", 400.0);
    let alloy = vec![server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20), slow];
    let (_, findings) = analyze_spans(edge, alloy);

    let conflict = by_code(&findings, "alloy.evidence.service_exceeds_gateway");
    assert_eq!(conflict.confidence, Confidence::ConflictingEvidence);
    assert!(
        conflict
            .evidence
            .iter()
            .any(|e| e.key == catalog::EDGE_BACKEND_ATTEMPT_DURATION && e.attempt == Some(2)),
        "{conflict:?}"
    );
    let multiple = by_code(&findings, "alloy.gateway.multiple_service_attempts");
    assert_eq!(multiple.confidence, Confidence::Likely);
    let explanation = &multiple.explanation;
    let first = "attempt 1: gateway attempt 250.0 ms minus service 100.0 ms = 150.0 ms";
    assert!(explanation.contains(first), "{explanation}");
    // The negative residual is never reported as a comparison.
    assert!(!explanation.contains("attempt 2:"), "{explanation}");
    assert!(!explanation.contains("-50.0"), "{explanation}");
    assert!(
        explanation.contains("conflicting evidence"),
        "{explanation}"
    );
    let compared_second = multiple
        .evidence
        .iter()
        .any(|e| e.key == catalog::EDGE_BACKEND_ATTEMPT_DURATION && e.attempt == Some(2));
    assert!(!compared_second, "{multiple:?}");
}

#[test]
fn an_attempt_span_without_a_usable_interval_is_not_timed() {
    let mut no_start = attempt_span(FIRST_ATTEMPT, 1, 10);
    let fields = no_start.as_object_mut().unwrap();
    fields.remove("startTimeUnixNano");
    let mut reversed = attempt_span(FIRST_ATTEMPT, 1, 10);
    reversed["endTimeUnixNano"] = json!((T0 + 5 * MS).to_string());
    let cases = [
        (no_start, vec!["span.end_unix_nano"]),
        (reversed, vec!["span.start_unix_nano", "span.end_unix_nano"]),
    ];
    for (attempt, kept) in cases {
        let edge = vec![gateway_span(300.0), attempt];
        let alloy = vec![server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20)];
        let (report, findings) = analyze_spans(edge, alloy);
        let timing = report
            .observation(&format!("edge:{FIRST_ATTEMPT}:attempt_duration"))
            .unwrap();
        // Unknown, never zero, and the raw timestamps stay visible.
        assert_eq!(timing.availability, Availability::Unavailable);
        assert_eq!(timing.value, None);
        for key in kept {
            assert!(timing.attr(key).is_some(), "{key}: {timing:?}");
        }
        let found = codes(&findings);
        for code in [
            "alloy.gateway.unattributed_interval",
            "alloy.evidence.service_exceeds_gateway",
        ] {
            assert!(!found.contains(&code), "{code}: {found:?}");
        }
        let not_comparable = by_code(&findings, "alloy.gateway.timings_not_comparable");
        assert_eq!(not_comparable.confidence, Confidence::Unknown);
        assert!(
            not_comparable
                .missing_evidence
                .iter()
                .any(|m| m.starts_with("a usable gateway attempt duration")),
            "{not_comparable:?}"
        );
        let cited = not_comparable
            .evidence
            .iter()
            .find(|e| e.key == catalog::EDGE_BACKEND_ATTEMPT_DURATION)
            .map(|e| e.value.as_str());
        assert_eq!(cited, Some("unavailable"), "{not_comparable:?}");
    }
}

#[test]
fn setup_timing_is_missing_unless_the_attempt_measured_or_skipped_it() {
    let cases = [
        // A pool that reports no connection evidence.
        (bare_attempt_span(FIRST_ATTEMPT, 1, 10), true),
        // A reused connection has no setup phase.
        (attempt_span(FIRST_ATTEMPT, 2, 10), false),
    ];
    for (attempt, listed) in cases {
        let edge = vec![gateway_span(300.0), attempt];
        let alloy = vec![server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20)];
        let (_, findings) = analyze_spans(edge, alloy);
        let residual = by_code(&findings, "alloy.gateway.unattributed_interval");
        let lists_setup = residual
            .missing_evidence
            .iter()
            .any(|m| m == "gateway connection setup timing");
        assert_eq!(lists_setup, listed, "{residual:?}");
    }
}

#[test]
fn a_buffered_attempt_without_pool_evidence_falls_back_to_the_gateway_aggregate() {
    // Edge's HTTP/3 bridge to an HTTP/1.1 or HTTP/2 backend can end a buffered
    // attempt at its response head, and its client reports no connection.
    let edge = vec![
        with_streamed(gateway_span(300.0), Some(false)),
        bare_attempt_span(FIRST_ATTEMPT, 1, 10),
    ];
    let alloy = vec![server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20)];
    let (_, findings) = analyze_spans(edge, alloy);
    let residual = by_code(&findings, "alloy.gateway.unattributed_interval");
    assert!(
        residual
            .evidence
            .iter()
            .any(|e| e.key == "gateway.latency.backend_ttfb_ms" && e.value == "300.0 ms"),
        "{residual:?}"
    );
    assert!(
        !residual
            .evidence
            .iter()
            .any(|e| e.key == catalog::EDGE_BACKEND_ATTEMPT_DURATION),
        "{residual:?}"
    );
    let fallback = "a gateway attempt end boundary that includes the buffered response body";
    assert!(
        residual.missing_evidence.iter().any(|m| m == fallback),
        "{residual:?}"
    );

    // The direct HTTP/2 and gRPC pools report the connection, and their
    // buffered attempts end with the complete response.
    let mut attempt = attempt_span(FIRST_ATTEMPT, 1, 10);
    attempt["endTimeUnixNano"] = json!((T0 + 330 * MS).to_string());
    let edge = vec![with_streamed(gateway_span(400.0), Some(false)), attempt];
    let alloy = vec![server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20)];
    let (_, findings) = analyze_spans(edge, alloy);
    let residual = by_code(&findings, "alloy.gateway.unattributed_interval");
    assert!(
        residual
            .evidence
            .iter()
            .any(|e| e.key == catalog::EDGE_BACKEND_ATTEMPT_DURATION && e.value == "320.0 ms"),
        "{residual:?}"
    );
    assert!(
        residual.explanation.contains("120.0 ms"),
        "{}",
        residual.explanation
    );
}

#[test]
fn attempt_durations_are_compared_when_the_gateway_aggregate_is_unknown() {
    let edge = vec![
        gateway_span(-1.0),
        attempt_span(FIRST_ATTEMPT, 1, 10),
        attempt_span(SECOND_ATTEMPT, 2, 360),
    ];
    let alloy = vec![
        server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20),
        server_span(RETRIED_SPAN, Some(SECOND_ATTEMPT), 370),
    ];
    let (_, findings) = analyze_spans(edge, alloy);
    let multiple = by_code(&findings, "alloy.gateway.multiple_service_attempts");
    for number in [1, 2] {
        let compared = format!("attempt {number}: gateway attempt 250.0 ms");
        assert!(multiple.explanation.contains(&compared), "{multiple:?}");
    }
    assert!(
        multiple
            .evidence
            .iter()
            .any(|e| e.key == "gateway.latency.backend_ttfb_ms" && e.value == "unavailable"),
        "{multiple:?}"
    );

    // One attempt is compared on its own.
    let edge = vec![gateway_span(-1.0), attempt_span(FIRST_ATTEMPT, 1, 10)];
    let alloy = vec![server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20)];
    let (_, findings) = analyze_spans(edge, alloy);
    let residual = by_code(&findings, "alloy.gateway.unattributed_interval");
    assert!(
        residual
            .evidence
            .iter()
            .any(|e| e.key == catalog::EDGE_BACKEND_ATTEMPT_DURATION)
    );

    // Without a buffering mode, the attempts are not compared, and the
    // finding says so.
    let edge = vec![
        with_streamed(gateway_span(-1.0), None),
        attempt_span(FIRST_ATTEMPT, 1, 10),
        attempt_span(SECOND_ATTEMPT, 2, 360),
    ];
    let alloy = vec![
        server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20),
        server_span(RETRIED_SPAN, Some(SECOND_ATTEMPT), 370),
    ];
    let (_, findings) = analyze_spans(edge, alloy);
    let multiple = by_code(&findings, "alloy.gateway.multiple_service_attempts");
    assert!(
        multiple.explanation.contains("Not compared: attempt 1"),
        "{}",
        multiple.explanation
    );
    assert!(
        multiple
            .missing_evidence
            .iter()
            .any(|m| m == "gateway response buffering mode"),
        "{multiple:?}"
    );
}

#[test]
fn edge_attempt_span_without_a_service_child_leaves_one_request_unlinked() {
    let edge = vec![gateway_span(5.0), attempt_span(FIRST_ATTEMPT, 1, 10)];
    let input = otlp(vec![edge_resource(edge)]);
    let report = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    let findings = analyze(&report, &Thresholds::default());
    let missing = findings
        .iter()
        .filter(|f| f.code == "alloy.telemetry.service_span_missing")
        .count();
    assert_eq!(missing, 1, "{:?}", codes(&findings));
}

/// Rule `alloy.r003` codes, which compare gateway and service timings only
/// for a service linked to the gateway request.
const GATEWAY_COMPARISONS: &[&str] = &[
    "alloy.gateway.unattributed_interval",
    "alloy.gateway.timings_not_comparable",
    "alloy.evidence.service_exceeds_gateway",
    "alloy.gateway.multiple_service_attempts",
];

/// The gateway request has no linked service: `alloy.r004` reports it at
/// `unknown`, and `alloy.r003` compares nothing.
fn assert_service_unlinked(report: &DiagnosticReport) {
    let findings = analyze(report, &Thresholds::default());
    let missing = by_code(&findings, "alloy.telemetry.service_span_missing");
    assert_eq!(missing.confidence, Confidence::Unknown);
    let found = codes(&findings);
    for code in GATEWAY_COMPARISONS {
        assert!(!found.contains(code), "{code}: {found:?}");
    }
}

#[test]
fn a_chain_of_two_attempt_spans_does_not_link_the_service() {
    let mut second = attempt_span(SECOND_ATTEMPT, 2, 20);
    second["parentSpanId"] = json!(FIRST_ATTEMPT);
    let edge = vec![
        gateway_span(300.0),
        attempt_span(FIRST_ATTEMPT, 1, 10),
        second,
    ];
    let alloy = vec![server_span(ORDERS_SPAN, Some(SECOND_ATTEMPT), 30)];
    let resources = vec![edge_resource(edge), alloy_resource("orders-api", alloy)];
    let input = otlp(resources);
    let report = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    assert_service_unlinked(&report);
}

#[test]
fn a_service_under_an_unexported_attempt_span_stays_unlinked() {
    // Edge drops an attempt span when its export buffer is full, or the
    // collector may never receive it.
    let edge = vec![gateway_span(300.0)];
    let alloy = vec![server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20)];
    let resources = vec![edge_resource(edge), alloy_resource("orders-api", alloy)];
    let input = otlp(resources);
    let report = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    assert_service_unlinked(&report);
}

#[test]
fn an_attempt_span_in_another_trace_does_not_link_the_service() {
    let mut elsewhere = attempt_span(FIRST_ATTEMPT, 1, 10);
    elsewhere["traceId"] = json!(OK_TRACE);
    let edge = vec![gateway_span(300.0), elsewhere];
    let alloy = vec![server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20)];
    let resources = vec![edge_resource(edge), alloy_resource("orders-api", alloy)];
    let input = otlp(resources);
    let limits = ImportLimits::default();
    let mut report = import(&input, Some(PHASE_TRACE), collector(), &limits).unwrap();
    // Merge the other trace's attempt, whose span id and parent id match this
    // trace's: linkage must still compare trace ids.
    let other = import(&input, Some(OK_TRACE), collector(), &limits).unwrap();
    let attempt = format!("edge:{FIRST_ATTEMPT}:attempt");
    assert!(report.observation(&attempt).is_none());
    report.observations.extend(other.observations);
    assert!(report.observation(&attempt).is_some());
    assert_service_unlinked(&report);
}

#[test]
fn an_edge_client_span_without_an_attempt_number_is_not_an_attempt() {
    // For example, a mesh workload-metrics span on outbound traffic.
    let mut client = attempt_span(FIRST_ATTEMPT, 1, 10);
    client["attributes"] = json!([]);
    let edge = vec![gateway_span(300.0), client];
    let alloy = vec![server_span(ORDERS_SPAN, Some(FIRST_ATTEMPT), 20)];
    let resources = vec![edge_resource(edge), alloy_resource("orders-api", alloy)];
    let input = otlp(resources);
    let report = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    let from_client = report
        .observations
        .iter()
        .filter(|o| o.span.as_ref().is_some_and(|s| s.span_id == FIRST_ATTEMPT))
        .count();
    assert_eq!(from_client, 0);
    assert_service_unlinked(&report);
}

const OTHER_GATEWAY_SPAN: &str = "00f067aa0ba902b8";

#[test]
fn degraded_evidence_follows_at_most_one_attempt_span() {
    let mut second = attempt_span(SECOND_ATTEMPT, 2, 20);
    second["parentSpanId"] = json!(FIRST_ATTEMPT);
    let mut other_gateway = gateway_span(300.0);
    other_gateway["spanId"] = json!(OTHER_GATEWAY_SPAN);
    let edge = vec![
        gateway_span(300.0),
        other_gateway,
        attempt_span(FIRST_ATTEMPT, 1, 10),
        second,
    ];
    let alloy = vec![server_span(ORDERS_SPAN, Some(SECOND_ATTEMPT), 30)];
    let resources = vec![edge_resource(edge), alloy_resource("orders-api", alloy)];
    let input = otlp(resources);
    let mut report = import(&input, None, collector(), &ImportLimits::default()).unwrap();
    for o in &mut report.observations {
        if o.span.as_ref().is_some_and(|s| s.span_id == ORDERS_SPAN) {
            o.availability = Availability::NotSampled;
        }
    }
    // Two gateway requests lack a service, and the unsampled service span is
    // two attempt hops from either, so it is attributed to neither of them.
    let findings = analyze(&report, &Thresholds::default());
    by_code(&findings, "alloy.telemetry.degraded_evidence_unlinked");
}

const SERVICES: &[&str] = &["orders-api", "billing-api", "search-api"];
const EDGE_KEYS: [&str; 2] = [
    "gateway.latency.total_ms",
    "gateway.latency.backend_ttfb_ms",
];
const ALLOY_KEYS: [&str; 2] = [
    "alloy.server.time_to_headers_ms",
    "alloy.server.duration_ms",
];

/// One generated SERVER span: Edge or Alloy, its service, two durations
/// (absent, negative, or measured), start and length in milliseconds, a span
/// id that may repeat, and whether its clock is far from the others.
type GeneratedSpan = (bool, usize, Option<f64>, Option<f64>, u64, u64, u64, bool);

/// An OTLP export of `spans`. A `clean` export gives every span its own id
/// and puts every span on one clock.
fn generated_otlp(spans: &[GeneratedSpan], clean: bool) -> String {
    let mut resources = Vec::new();
    for (index, span) in spans.iter().enumerate() {
        let &(edge, service, first, second, start_ms, len_ms, id, skewed) = span;
        let id = if clean { index as u64 + 1 } else { id };
        let skewed = skewed && !clean;
        let start = if skewed { 1_000 } else { T0 + start_ms * MS };
        let (scope, name, keys) = if edge {
            ("ferrum-edge", "edge-public", EDGE_KEYS)
        } else {
            ("ferrum-alloy-telemetry", SERVICES[service], ALLOY_KEYS)
        };
        let attributes: Vec<Value> = keys
            .iter()
            .zip([first, second])
            .filter_map(|(key, value)| value.map(|v| f64_attr(key, v)))
            .collect();
        resources.push(json!({
            "resource": { "attributes": [str_attr("service.name", name)] },
            "scopeSpans": [{
                "scope": { "name": scope },
                "spans": [{
                    "traceId": PHASE_TRACE,
                    "spanId": format!("{id:016x}"),
                    "kind": 2,
                    "startTimeUnixNano": start.to_string(),
                    "endTimeUnixNano": (start + len_ms * MS).to_string(),
                    "attributes": attributes,
                }],
            }],
        }));
    }
    otlp(resources)
}

proptest! {
    /// Whatever an import accepts reads back with `parse_offline` under the
    /// same report limits, and the subject names a service only when every
    /// service-scoped observation names the same one. Conversely, a clean
    /// export well inside the default limits always imports.
    #[test]
    fn successful_imports_read_back_under_the_report_limits(
        spans in prop::collection::vec(
            (
                any::<bool>(),
                0..SERVICES.len(),
                prop::option::of(-5.0f64..5_000.0),
                prop::option::of(-5.0f64..5_000.0),
                0u64..60_000,
                0u64..5_000,
                1u64..48,
                prop::bool::weighted(0.05),
            ),
            1..40,
        ),
        max_observations in 1usize..120,
        max_bytes in 500usize..60_000,
    ) {
        let input = generated_otlp(&spans, false);
        let mut tight = ImportLimits::default();
        tight.report.max_observations = max_observations;
        tight.report.max_bytes = max_bytes;
        for limits in [ImportLimits::default(), tight] {
            let result = import(&input, None, collector(), &limits);
            prop_assert!(
                matches!(
                    &result,
                    Ok(_) | Err(ImportError::ReportRejected(_) | ImportError::ConflictingSpans(_))
                ),
                "{:?}",
                result.as_ref().err()
            );
            let Ok(report) = result else {
                continue;
            };
            let bytes = serde_json::to_vec(&report).unwrap();
            let parsed = parse_offline(&bytes, &limits.report);
            prop_assert!(parsed.is_ok(), "{:?}", parsed.err());
            let services: BTreeSet<&str> = report
                .observations
                .iter()
                .filter_map(|o| o.scope.service.as_deref())
                .collect();
            let single = if services.len() == 1 { services.first().copied() } else { None };
            prop_assert_eq!(report.subject.service.as_deref(), single);
        }

        // At most 39 spans of at most five observations each, within one
        // minute: far inside 5,000 observations, 4 MiB, and 24 hours.
        let clean = generated_otlp(&spans, true);
        let result = import(&clean, None, collector(), &ImportLimits::default());
        prop_assert!(result.is_ok(), "{:?}", result.err());
    }
}

const PHASE_SERVER: &str = "b7ad6b7169203331";

fn operation_observation(report: &DiagnosticReport) -> &Observation {
    report
        .observations
        .iter()
        .find(|o| o.name == "alloy.operation.duration")
        .unwrap()
}

/// Ordinary Alloy spans between a server and its operation carry no
/// measurement, so the report does not contain them; the operation still
/// reaches its server through them (#219).
#[test]
fn an_operation_under_ordinary_spans_still_dominates_its_server() {
    let direct = PhaseCase::op(10, 80);
    let wrapped = PhaseCase {
        wrappers: vec![
            ("0000000000000002", PHASE_SERVER),
            ("0000000000000004", "0000000000000002"),
        ],
        ..PhaseCase::op(10, 80)
    };
    // Alloy instrumentation exported through the application's own tracer:
    // the wrappers are not recognized as Alloy spans, but are the same
    // process's spans all the same.
    let app_scope = |case: PhaseCase| PhaseCase {
        scope: "orders-app",
        ..case
    };
    let app_direct = app_scope(PhaseCase::op(10, 80));
    let app_wrapped = app_scope(PhaseCase {
        wrappers: wrapped.wrappers.clone(),
        ..PhaseCase::op(10, 80)
    });
    for case in [direct, wrapped, app_direct, app_wrapped] {
        let report = case.report();
        // The wrappers are lineage only: they yield no observation.
        for (span_id, _) in &case.wrappers {
            assert!(
                report
                    .observations
                    .iter()
                    .all(|o| o.span.as_ref().is_none_or(|s| s.span_id != *span_id)),
                "{span_id} must not become an observation"
            );
        }
        let operation = operation_observation(&report);
        let span = operation.span.as_ref().unwrap();
        let lineage = operation.attributes.get("lineage.parent_span_id");
        if let Some((parent, _)) = case.wrappers.last() {
            assert_eq!(
                span.parent_span_id.as_deref(),
                Some(*parent),
                "real parent kept"
            );
            assert_eq!(lineage.map(String::as_str), Some(PHASE_SERVER));
        } else {
            assert_eq!(lineage, None, "a direct child needs no lineage hint");
        }
        for findings in [
            analyze(&report, &Thresholds::default()),
            analyze(&round_trip(&report), &Thresholds::default()),
        ] {
            let finding = by_code(&findings, "alloy.service.operation_dominates");
            assert_eq!(finding.confidence, Confidence::Likely, "{finding:?}");
        }
    }
}

/// Lineage through ordinary spans is bounded: a parent cycle, or a chain
/// ending at an unobserved root, adds no hint and finds nothing.
#[test]
fn ordinary_span_lineage_that_never_reaches_a_server_adds_nothing() {
    let cycle = PhaseCase {
        wrappers: vec![
            ("0000000000000002", "0000000000000004"),
            ("0000000000000004", "0000000000000002"),
        ],
        ..PhaseCase::op(10, 80)
    };
    let detached = PhaseCase {
        wrappers: vec![("0000000000000002", "00000000000000ff")],
        ..PhaseCase::op(10, 80)
    };
    for case in [cycle, detached] {
        let report = case.report();
        let operation = operation_observation(&report);
        assert_eq!(operation.attributes.get("lineage.parent_span_id"), None);
        let findings = analyze(&report, &Thresholds::default());
        assert!(
            !codes(&findings).contains(&"alloy.service.operation_dominates"),
            "{:?}",
            codes(&findings)
        );
    }
}

/// A malformed hint (here the all-zero span id, which is never a valid
/// span) is ignored, and diagnosis follows the span's own parent.
#[test]
fn a_malformed_lineage_hint_is_ignored() {
    let mut report = PhaseCase::op(10, 80).report();
    let operation = report
        .observations
        .iter_mut()
        .find(|o| o.name == "alloy.operation.duration")
        .unwrap();
    operation.attributes.insert(
        "lineage.parent_span_id".to_owned(),
        "0000000000000000".to_owned(),
    );
    let findings = analyze(&round_trip(&report), &Thresholds::default());
    let finding = by_code(&findings, "alloy.service.operation_dominates");
    assert_eq!(finding.confidence, Confidence::Likely, "{finding:?}");
}

/// Lineage never skips a span of another process: a wrapper exported by a
/// different service instance ends the walk.
#[test]
fn lineage_does_not_cross_into_another_process() {
    let case = PhaseCase {
        wrappers: vec![("0000000000000002", PHASE_SERVER)],
        ..PhaseCase::op(10, 80)
    };
    let mut otlp: Value = serde_json::from_str(&case.otlp()).unwrap();
    // Move the wrapper into its own resource (another instance).
    let spans = otlp["resourceSpans"][0]["scopeSpans"][0]["spans"]
        .as_array_mut()
        .unwrap();
    let wrapper_index = spans
        .iter()
        .position(|s| s["spanId"] == "0000000000000002")
        .unwrap();
    let wrapper = spans.remove(wrapper_index);
    otlp["resourceSpans"].as_array_mut().unwrap().push(json!({
        "resource": { "attributes": [
            str_attr("service.name", "orders-api"),
            str_attr("service.instance.id", "orders-2"),
        ] },
        "scopeSpans": [{ "scope": { "name": "other" }, "spans": [wrapper] }],
    }));
    let report = import(
        &otlp.to_string(),
        None,
        collector(),
        &ImportLimits::default(),
    )
    .unwrap();
    let operation = operation_observation(&report);
    assert_eq!(operation.attributes.get("lineage.parent_span_id"), None);
}

/// Inserts an ordinary span (no Alloy measurement) of the Alloy service's
/// own resource and scope between `child` and its parent.
fn wrap_span(otlp: &str, child: &str, wrapper: &str) -> String {
    otlp.lines()
        .map(|line| {
            let mut request: Value = serde_json::from_str(line).unwrap();
            for resource in request["resourceSpans"].as_array_mut().unwrap() {
                for scope in resource["scopeSpans"].as_array_mut().unwrap() {
                    let spans = scope["spans"].as_array_mut().unwrap();
                    let Some(index) = spans.iter().position(|s| s["spanId"] == child) else {
                        continue;
                    };
                    let mut ordinary = spans[index].clone();
                    ordinary["spanId"] = json!(wrapper);
                    ordinary["name"] = json!("handler step");
                    ordinary["kind"] = json!(1);
                    ordinary["attributes"] = json!([str_attr("code.function", "route")]);
                    spans[index]["parentSpanId"] = json!(wrapper);
                    spans.push(ordinary);
                }
            }
            request.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A wrapper between the service SERVER span and the gateway (its SERVER
/// span, or its backend attempt) keeps the service linked to the gateway
/// request, so the gateway/service comparison survives, also after a
/// report round trip.
#[test]
fn services_under_ordinary_spans_stay_linked_to_the_gateway() {
    for (fixture, service, wrapper) in [
        (input(), "b7ad6b7169203331", "0000000000000abc"),
        (
            otlp_fixture("edge-attempt-spans.jsonl"),
            "c3c3c3c3c3c3c3c3",
            "0000000000000abd",
        ),
    ] {
        let wrapped = wrap_span(&fixture, service, wrapper);
        let trace = (fixture == input()).then_some(OK_TRACE);
        let report = import(&wrapped, trace, collector(), &ImportLimits::default()).unwrap();
        for report in [report.clone(), round_trip(&report)] {
            let findings = analyze(&report, &Thresholds::default());
            let found = codes(&findings);
            assert!(
                found.contains(&"alloy.gateway.unattributed_interval"),
                "{service}: {found:?}"
            );
            assert!(
                !found.contains(&"alloy.telemetry.service_span_missing"),
                "{service}: {found:?}"
            );
        }
    }
}
