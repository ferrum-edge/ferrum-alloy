//! Deterministic diagnosis rules.
//!
//! Every rule reads only observations, never supplied findings, and produces
//! findings whose confidence reflects evidence strength:
//!
//! * `confirmed` requires evidence from a verified producer over a verified
//!   collection path. Offline files never qualify (see [`crate::parse`]).
//! * `likely` covers unverified or indirect evidence.
//! * `unknown` is the correct answer when evidence cannot separate causes.
//! * `conflicting_evidence` preserves contradictions instead of hiding them.
//!
//! Rules never sum overlapping durations, never clamp negative residuals to
//! zero, and never convert missing telemetry into a networking diagnosis.
//!
//! Timing rules use only durations that [`Observation::duration_ms`] accepts:
//! measurements of a known kind and time unit with a finite, non-negative
//! value. Negative or otherwise invalid values are reported as inconsistent
//! evidence and never used in a comparison. Spans are identified by trace id
//! and span id together, and a parent link is followed only within its trace.
//!
//! A service span is linked to a gateway request when its parent is the
//! gateway's span, or a gateway backend attempt (`edge.backend.attempt`, a
//! Ferrum Edge v0.9.9 CLIENT span) whose own parent is the gateway's span.
//! Observations from an attempt span describe that attempt, never a gateway
//! request of their own.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::catalog::{self, EDGE_GATEWAY_ERROR_TOKENS, EDGE_PRE_UPSTREAM_PHASES};
use crate::model::{
    Availability, Confidence, DiagnosticReport, Evidence, EvidenceSource, Finding, Observation,
    ObservationKind, Owner, ProducerKind, Remediation, Severity, SourceScope, SpanRef, Trust, Unit,
    Verification,
};

/// Tunable thresholds. Defaults are documented in `docs/measurement-semantics.md`.
///
/// Start from [`Thresholds::default`] and assign the thresholds to change; a
/// later release may add one.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Thresholds {
    /// Minimum share of time-to-headers a single operation must take to be
    /// reported as dominating.
    pub dominance_fraction: f64,
    /// Ignore services faster than this (milliseconds) for dominance findings.
    pub dominance_min_ms: f64,
    /// Minimum unattributed residual (milliseconds) worth reporting.
    pub residual_min_ms: f64,
    /// Minimum unattributed residual as a share of the gateway measurement.
    pub residual_min_fraction: f64,
    /// Minimum body duration (milliseconds) for a streaming finding.
    pub streaming_min_ms: f64,
    /// Clock-reading slack allowed when checking interval nesting (nanoseconds).
    pub nesting_slack_nanos: u64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            dominance_fraction: 0.5,
            dominance_min_ms: 5.0,
            residual_min_ms: 50.0,
            residual_min_fraction: 0.2,
            streaming_min_ms: 100.0,
            nesting_slack_nanos: 1_000_000,
        }
    }
}

/// Most parent hops followed when linking a span to an ancestor. The walk is
/// bounded, so a parent cycle in hostile input cannot loop forever.
const MAX_ANCESTOR_HOPS: usize = 64;

/// The parent an Alloy observation's span is linked through: the importer's
/// [`catalog::LINEAGE_PARENT_SPAN_ID`] when it is a well-formed span id (the
/// real parent is an ordinary span the report does not contain), otherwise
/// the span's own parent id.
fn lineage_parent<'a>(observation: &'a Observation, span: &'a SpanRef) -> Option<&'a str> {
    observation
        .attributes
        .get(catalog::LINEAGE_PARENT_SPAN_ID)
        .map(String::as_str)
        .filter(|id| {
            id.len() == 16
                && id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                && id.bytes().any(|b| b != b'0')
        })
        .or(span.parent_span_id.as_deref())
}

/// Most unsampled, dropped, or unexported observations one finding cites.
pub const MAX_DEGRADED_CITATIONS_PER_FINDING: usize = 32;

/// Most unsampled, dropped, or unexported observations cited across one
/// [`analyze`] run. A finding that reaches either cap says how many it left out.
pub const MAX_DEGRADED_CITATIONS_PER_RUN: usize = 512;

/// Runs every rule and returns findings in deterministic order.
pub fn analyze(report: &DiagnosticReport, thresholds: &Thresholds) -> Vec<Finding> {
    let index = Index::build(report);
    let mut findings = Vec::new();
    rule_edge_rejection(&index, &mut findings);
    rule_gateway_error(&index, &mut findings);
    rule_operation_dominates(&index, thresholds, &mut findings);
    rule_unattributed_interval(&index, thresholds, &mut findings);
    rule_streaming(&index, thresholds, &mut findings);
    rule_body_incomplete(&index, &mut findings);
    rule_negative_values(&index, &mut findings);
    rule_incomplete(&index, &mut findings);
    sort_findings(&mut findings);
    findings
}

/// Orders by severity (most severe first), then rule id, code, and evidence ids.
pub fn sort_findings(findings: &mut [Finding]) {
    fn rank(severity: &Severity) -> u8 {
        match severity {
            Severity::Error => 0,
            Severity::Warning => 1,
            Severity::Info => 2,
            Severity::Unrecognized(_) => 3,
        }
    }
    findings.sort_by(|a, b| {
        rank(&a.severity)
            .cmp(&rank(&b.severity))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
            .then_with(|| a.code.cmp(&b.code))
            .then_with(|| a.supporting_observations.cmp(&b.supporting_observations))
    });
}

/// A span's identity, `(trace_id, span_id)`. A span id is unique only within
/// its trace, so every join compares both, and a parent span id names a span
/// in the child's own trace.
type SpanKey<'a> = (&'a str, &'a str);

/// The key of observations that carry no span.
const NO_SPAN: SpanKey<'static> = ("", "");

fn span_key(span: &SpanRef) -> SpanKey<'_> {
    (span.trace_id.as_str(), span.span_id.as_str())
}

/// A gateway or service request reconstructed from observations sharing a span.
#[derive(Debug, Default)]
struct RequestView<'a> {
    span: Option<&'a SpanRef>,
    observations: Vec<&'a Observation>,
}

impl<'a> RequestView<'a> {
    fn named(&self, name: &str) -> Option<&'a Observation> {
        self.observations.iter().copied().find(|o| o.name == name)
    }

    fn key(&self) -> Option<SpanKey<'a>> {
        self.span.map(span_key)
    }

    /// The duration of a backend attempt span, for an attempt's view.
    fn attempt_duration(&self) -> Option<&'a Observation> {
        self.named(catalog::EDGE_BACKEND_ATTEMPT_DURATION)
    }
}

struct Index<'a> {
    report: &'a DiagnosticReport,
    verified_collection: bool,
    /// Edge requests keyed by span identity ([`NO_SPAN`] when no span is known).
    edge: BTreeMap<SpanKey<'a>, RequestView<'a>>,
    /// Alloy server requests keyed by span identity.
    service: BTreeMap<SpanKey<'a>, RequestView<'a>>,
    /// Service requests keyed by their gateway parent span: the service span's
    /// parent, or the parent of the gateway attempt span that is its parent.
    /// Values retain the span-key order of `service` so linked services stay
    /// deterministic.
    services_by_parent: BTreeMap<SpanKey<'a>, Vec<SpanKey<'a>>>,
    operations: Vec<&'a Observation>,
    /// Alloy span identity -> parent span id in the same trace, for every Alloy
    /// observation with a span.
    alloy_parents: BTreeMap<SpanKey<'a>, Option<&'a str>>,
    /// Gateway backend attempt span identity -> parent span id in the same
    /// trace. Attempts are links, never gateway requests of their own.
    attempt_parents: BTreeMap<SpanKey<'a>, Option<&'a str>>,
    /// Gateway backend attempts keyed by attempt span identity: the link,
    /// duration, and connection observations of each attempt span.
    attempts: BTreeMap<SpanKey<'a>, RequestView<'a>>,
    /// Attempt span identities keyed by their parent span, in the order of
    /// `attempts`.
    attempts_by_parent: BTreeMap<SpanKey<'a>, Vec<SpanKey<'a>>>,
}

const SERVICE_NAMES: &[&str] = &[
    catalog::ALLOY_TIME_TO_HEADERS,
    catalog::ALLOY_BODY_DURATION,
    catalog::ALLOY_SERVER_DURATION,
    catalog::ALLOY_RESPONSE,
    catalog::ALLOY_ADMISSION_WAIT,
];

/// Observations that describe one gateway backend attempt span.
const ATTEMPT_NAMES: &[&str] = &[
    catalog::EDGE_BACKEND_ATTEMPT,
    catalog::EDGE_BACKEND_ATTEMPT_DURATION,
    catalog::EDGE_BACKEND_CONNECTION_SETUP,
    catalog::EDGE_BACKEND_CONNECTION_DNS,
    catalog::EDGE_BACKEND_CONNECTION_TCP_CONNECT,
    catalog::EDGE_BACKEND_CONNECTION_TLS_HANDSHAKE,
    catalog::EDGE_BACKEND_CONNECTION_REUSED,
];

impl<'a> Index<'a> {
    fn build(report: &'a DiagnosticReport) -> Self {
        let mut edge: BTreeMap<SpanKey<'_>, RequestView<'_>> = BTreeMap::new();
        let mut service: BTreeMap<SpanKey<'_>, RequestView<'_>> = BTreeMap::new();
        let mut operations = Vec::new();
        let mut alloy_parents = BTreeMap::new();
        let mut attempt_parents = BTreeMap::new();
        let mut attempts: BTreeMap<SpanKey<'_>, RequestView<'_>> = BTreeMap::new();
        for observation in &report.observations {
            let key = observation.span.as_ref().map_or(NO_SPAN, span_key);
            match observation.producer.kind {
                ProducerKind::Edge if ATTEMPT_NAMES.contains(&observation.name.as_str()) => {
                    let Some(span) = &observation.span else {
                        continue;
                    };
                    if observation.name == catalog::EDGE_BACKEND_ATTEMPT {
                        attempt_parents
                            .entry(key)
                            .or_insert(span.parent_span_id.as_deref());
                    }
                    let view = attempts.entry(key).or_default();
                    view.span = view.span.or(Some(span));
                    view.observations.push(observation);
                }
                ProducerKind::Edge => {
                    let view = edge.entry(key).or_default();
                    view.span = view.span.or(observation.span.as_ref());
                    view.observations.push(observation);
                }
                ProducerKind::Alloy => {
                    if let Some(span) = &observation.span {
                        alloy_parents
                            .entry(span_key(span))
                            .or_insert(lineage_parent(observation, span));
                    }
                    if observation.name == catalog::ALLOY_OPERATION_DURATION {
                        operations.push(observation);
                    } else if SERVICE_NAMES.contains(&observation.name.as_str()) {
                        let view = service.entry(key).or_default();
                        view.span = view.span.or(observation.span.as_ref());
                        view.observations.push(observation);
                    }
                }
                _ => {}
            }
        }
        let mut services_by_parent: BTreeMap<SpanKey<'a>, Vec<SpanKey<'a>>> = BTreeMap::new();
        for (service_key, view) in &service {
            let Some(span) = view.span else {
                continue;
            };
            // The effective Alloy parent: past any ordinary wrapper span.
            let parent = match alloy_parents.get(service_key) {
                Some(parent) => *parent,
                None => span.parent_span_id.as_deref(),
            };
            let Some(parent) = parent else {
                continue;
            };
            let trace = span.trace_id.as_str();
            // One hop through a gateway attempt, never a chain of them.
            let gateway = match attempt_parents.get(&(trace, parent)) {
                Some(&Some(attempt_parent)) => attempt_parent,
                _ => parent,
            };
            services_by_parent
                .entry((trace, gateway))
                .or_default()
                .push(*service_key);
        }
        let mut attempts_by_parent: BTreeMap<SpanKey<'a>, Vec<SpanKey<'a>>> = BTreeMap::new();
        for (attempt_key, view) in &attempts {
            let Some(span) = view.span else {
                continue;
            };
            let Some(parent) = span.parent_span_id.as_deref() else {
                continue;
            };
            attempts_by_parent
                .entry((span.trace_id.as_str(), parent))
                .or_default()
                .push(*attempt_key);
        }
        Self {
            report,
            verified_collection: report.collection.verification == Verification::Verified,
            edge,
            service,
            services_by_parent,
            operations,
            alloy_parents,
            attempt_parents,
            attempts,
            attempts_by_parent,
        }
    }

    fn verified(&self, observation: &Observation) -> bool {
        self.verified_collection && observation.trust == Trust::Verified
    }

    /// Service requests whose parent is the given gateway span, in its trace.
    fn services_under(&self, edge_span: &SpanRef) -> Vec<&RequestView<'a>> {
        self.services_by_parent
            .get(&(edge_span.trace_id.as_str(), edge_span.span_id.as_str()))
            .into_iter()
            .flatten()
            .filter_map(|key| self.service.get(key))
            .collect()
    }

    /// Backend attempt spans whose parent is the given gateway span, in its
    /// trace.
    fn attempts_under(&self, edge_span: &SpanRef) -> Vec<&RequestView<'a>> {
        self.attempts_by_parent
            .get(&(edge_span.trace_id.as_str(), edge_span.span_id.as_str()))
            .into_iter()
            .flatten()
            .filter_map(|key| self.attempts.get(key))
            .collect()
    }

    /// The backend attempt span a service span names as its parent, when that
    /// attempt's own parent is the given gateway span in the same trace.
    fn attempt_of(
        &self,
        service: &RequestView<'a>,
        edge_span: &SpanRef,
    ) -> Option<&RequestView<'a>> {
        let span = service.span?;
        let parent = self.parent_of(span)?;
        let attempt = self.attempts.get(&(span.trace_id.as_str(), parent))?;
        let gateway = attempt.span?.parent_span_id.as_deref();
        if span.trace_id != edge_span.trace_id || gateway != Some(edge_span.span_id.as_str()) {
            return None;
        }
        Some(attempt)
    }

    /// Returns the measured service ancestors of `span`, following each
    /// parent at most once and stopping immediately when a cycle is found.
    fn service_ancestors(
        &self,
        span: &'a SpanRef,
        mut parent_lookup: impl FnMut(),
    ) -> Vec<SpanKey<'a>> {
        let trace = span.trace_id.as_str();
        let mut current = span.span_id.as_str();
        let mut visited = BTreeSet::new();
        let mut ancestors = Vec::new();
        for _ in 0..MAX_ANCESTOR_HOPS {
            if !visited.insert(current) {
                break;
            }
            parent_lookup();
            let Some(parent) = self.alloy_parents.get(&(trace, current)).copied().flatten() else {
                break;
            };
            if visited.contains(parent) {
                break;
            }
            let key = (trace, parent);
            if self.service.contains_key(&key) {
                ancestors.push(key);
            }
            current = parent;
        }
        ancestors
    }

    /// Indexes operations under every measured service in their bounded
    /// ancestry. Each operation's ancestry is traversed once, independent of
    /// the number of services in the report.
    fn operations_by_service_ancestor(
        &self,
        mut parent_lookup: impl FnMut(),
    ) -> BTreeMap<SpanKey<'a>, Vec<&'a Observation>> {
        let mut operations_by_service = BTreeMap::new();
        for operation in &self.operations {
            let Some(span) = operation.span.as_ref() else {
                continue;
            };
            for ancestor in self.service_ancestors(span, &mut parent_lookup) {
                operations_by_service
                    .entry(ancestor)
                    .or_insert_with(Vec::new)
                    .push(*operation);
            }
        }
        operations_by_service
    }

    /// The parent a lineage walk follows from `span`: its recorded Alloy
    /// lineage parent when it is an Alloy span ([`lineage_parent`]),
    /// otherwise its own parent id.
    fn parent_of<'s>(&'s self, span: &'s SpanRef) -> Option<&'s str> {
        match self
            .alloy_parents
            .get(&(span.trace_id.as_str(), span.span_id.as_str()))
        {
            Some(parent) => *parent,
            None => span.parent_span_id.as_deref(),
        }
    }

    /// Returns the nearest span id in `span`'s lineage that `accept` matches:
    /// the span itself, its own parent, then its parent's Alloy ancestors and
    /// at most one gateway attempt. Every id is in `span`'s own trace, and the
    /// walk never follows a parent into another trace. The walk starts at the
    /// span's own parent, so a span that is not an Alloy span still reaches the
    /// gateway above its Alloy parent, and an Alloy span reaches the gateway
    /// above its attempt; a second attempt ends the walk, as it ends service
    /// linkage. It stops after [`MAX_ANCESTOR_HOPS`] parents, so a parent cycle
    /// cannot loop.
    fn nearest_in_lineage<'s>(
        &'s self,
        span: &'s SpanRef,
        accept: impl Fn(&str) -> bool,
    ) -> Option<&'s str> {
        if accept(span.span_id.as_str()) {
            return Some(span.span_id.as_str());
        }
        let trace = span.trace_id.as_str();
        let mut current: &'s str = self.parent_of(span)?;
        if accept(current) {
            return Some(current);
        }
        let mut through_attempt = false;
        for _ in 0..MAX_ANCESTOR_HOPS {
            let key = (trace, current);
            let parent = match self.alloy_parents.get(&key) {
                Some(parent) => *parent,
                // One hop through a gateway attempt, never a chain of them.
                None if !through_attempt => {
                    through_attempt = true;
                    self.attempt_parents.get(&key).copied().flatten()
                }
                None => None,
            }?;
            if accept(parent) {
                return Some(parent);
            }
            current = parent;
        }
        None
    }
}

fn evidence(source: EvidenceSource, key: &str, value: impl Into<String>) -> Evidence {
    Evidence {
        source,
        key: key.to_owned(),
        value: value.into(),
        attempt: None,
    }
}

fn source_for(observation: &Observation) -> EvidenceSource {
    match observation.producer.kind {
        ProducerKind::Edge => EvidenceSource::GatewayTelemetry,
        ProducerKind::Alloy => EvidenceSource::ServiceTelemetry,
        ProducerKind::User => EvidenceSource::Assertion,
        _ => EvidenceSource::HttpHeader,
    }
}

fn ms(value: f64) -> String {
    // Adding zero turns a negative zero into zero, so it never renders as "-0.0".
    let value = value + 0.0;
    format!("{value:.1} ms")
}

struct FindingBuilder(Finding, HashSet<String>);

impl FindingBuilder {
    fn new(code: &str, rule_id: &str, rule_version: u32, title: &str) -> Self {
        Self(
            Finding {
                code: code.to_owned(),
                rule_id: rule_id.to_owned(),
                rule_version,
                title: title.to_owned(),
                explanation: String::new(),
                scope: SourceScope::Unknown,
                confidence: Confidence::Unknown,
                severity: Severity::Info,
                evidence: Vec::new(),
                alternatives: Vec::new(),
                does_not_prove: Vec::new(),
                remediation: Vec::new(),
                owner: Owner::Unknown,
                confirm_with: Vec::new(),
                supporting_observations: Vec::new(),
                missing_evidence: Vec::new(),
            },
            HashSet::new(),
        )
    }
    fn explanation(mut self, text: String) -> Self {
        self.0.explanation = text;
        self
    }
    fn scope(mut self, scope: SourceScope) -> Self {
        self.0.scope = scope;
        self
    }
    fn confidence(mut self, confidence: Confidence) -> Self {
        self.0.confidence = confidence;
        self
    }
    fn severity(mut self, severity: Severity) -> Self {
        self.0.severity = severity;
        self
    }
    fn owner(mut self, owner: Owner) -> Self {
        self.0.owner = owner;
        self
    }
    fn cite(mut self, observation: &Observation, key: &str, value: impl Into<String>) -> Self {
        self.0.evidence.push(Evidence {
            attempt: observation.scope.attempt,
            ..evidence(source_for(observation), key, value)
        });
        if self.1.insert(observation.id.clone()) {
            self.0.supporting_observations.push(observation.id.clone());
        }
        self
    }
    /// Cites degraded observations up to [`MAX_DEGRADED_CITATIONS_PER_FINDING`]
    /// and the run's remaining `budget`, then says in the explanation how many
    /// were left out. Call it after [`Self::explanation`].
    fn cite_degraded(mut self, observations: &[&Observation], budget: &mut usize) -> Self {
        let cited = observations
            .len()
            .min(MAX_DEGRADED_CITATIONS_PER_FINDING)
            .min(*budget);
        for observation in observations.iter().take(cited) {
            self = self.cite(
                observation,
                &observation.name,
                observation.availability.as_str(),
            );
        }
        *budget -= cited;
        let omitted = observations.len() - cited;
        if omitted > 0 {
            let noun = if omitted == 1 {
                "observation is"
            } else {
                "observations are"
            };
            let note = format!(
                " {omitted} more degraded {noun} not cited; the citation limit was reached."
            );
            self.0.explanation.push_str(&note);
        }
        self
    }
    fn alternatives(mut self, items: &[&str]) -> Self {
        self.0
            .alternatives
            .extend(items.iter().map(|s| (*s).to_owned()));
        self
    }
    fn does_not_prove(mut self, items: &[&str]) -> Self {
        self.0
            .does_not_prove
            .extend(items.iter().map(|s| (*s).to_owned()));
        self
    }
    fn confirm_with(mut self, items: &[&str]) -> Self {
        self.0
            .confirm_with
            .extend(items.iter().map(|s| (*s).to_owned()));
        self
    }
    fn missing(mut self, items: &[&str]) -> Self {
        self.0
            .missing_evidence
            .extend(items.iter().map(|s| (*s).to_owned()));
        self
    }
    fn remediation(mut self, text: &str, owner: Owner) -> Self {
        self.0.remediation.push(Remediation {
            text: text.to_owned(),
            owner,
        });
        self
    }
    fn build(mut self) -> Finding {
        self.0.supporting_observations.sort();
        self.0
    }
}

/// R001: Edge rejected the request before any upstream attempt.
fn rule_edge_rejection(index: &Index<'_>, out: &mut Vec<Finding>) {
    const RULE: &str = "alloy.r001";
    const VERSION: u32 = 4;
    for view in index.edge.values() {
        let services = view
            .span
            .map(|span| index.services_under(span))
            .unwrap_or_default();
        if let Some(rejected) = view.named(catalog::EDGE_REQUEST_REJECTED) {
            let phase = rejected.attr("phase");
            let pre_upstream = phase.is_some_and(|p| EDGE_PRE_UPSTREAM_PHASES.contains(&p));
            if phase.is_some() && !pre_upstream {
                continue;
            }
            let mut builder = FindingBuilder::new(
                "alloy.edge.rejected_before_upstream",
                RULE,
                VERSION,
                "Gateway rejected the request before contacting the service",
            )
            .scope(SourceScope::GatewayAdmission)
            .severity(Severity::Warning)
            .owner(if phase == Some("authenticate") {
                Owner::Caller
            } else {
                Owner::GatewayOperator
            })
            .cite(
                rejected,
                "edge.rejection_phase",
                phase.unwrap_or("<unknown>"),
            )
            .does_not_prove(&[
                "that the gateway policy is misconfigured",
                "which plugin rejected the request (Ferrum Edge transaction logs record only the phase)",
            ])
            .confirm_with(&[
                "the gateway transaction log entry for this request (metadata.rejection_phase)",
            ]);
            if let Some(status) = rejected.attr("status") {
                builder = builder.cite(rejected, "http.response.status_code", status);
            }
            if let Some(service) = services.first() {
                let conflicting = service.observations.first().copied();
                builder = builder
                    .confidence(Confidence::ConflictingEvidence)
                    .explanation(
                        "The gateway reports a rejection before any upstream attempt, but service telemetry is linked to the same gateway span. At least one of the two records is wrong or they describe different requests.".into(),
                    );
                if let Some(conflicting) = conflicting {
                    builder = builder.cite(conflicting, "alloy.linked_server_span", "present");
                }
            } else if phase.is_none() {
                builder = builder
                    .confidence(Confidence::Unknown)
                    .explanation(
                        "The gateway reported a rejection without a phase, so it is unknown whether an upstream attempt occurred.".into(),
                    )
                    .missing(&["edge.rejection_phase"]);
            } else {
                let confidence = if index.verified(rejected) {
                    Confidence::Confirmed
                } else {
                    Confidence::Likely
                };
                builder = builder.confidence(confidence).explanation(format!(
                    "Ferrum Edge rejected the request in its {:?} phase, which runs before any upstream attempt. No service telemetry is linked to this gateway request.",
                    phase.unwrap_or_default()
                ));
                if !index.verified(rejected) {
                    builder =
                        builder.missing(&["verified gateway provenance for the rejection event"]);
                }
            }
            out.push(builder.build());
            continue;
        }

        // No explicit rejection event: a 4xx with no backend response timing
        // recorded by the gateway is consistent with, but not proof of, a
        // gateway-side rejection.
        let (Some(response), Some(ttfb)) = (
            view.named(catalog::EDGE_RESPONSE),
            view.named(catalog::EDGE_BACKEND_TIME_TO_HEADERS),
        ) else {
            continue;
        };
        let status = response.attr("status").and_then(|s| s.parse::<u16>().ok());
        let is_4xx = status.is_some_and(|s| (400..500).contains(&s));
        if !is_4xx
            || ttfb.availability != Availability::Unavailable
            || view.named(catalog::EDGE_GATEWAY_ERROR).is_some()
        {
            continue;
        }
        let mut builder = FindingBuilder::new(
            "alloy.edge.no_backend_response_recorded",
            RULE,
            VERSION,
            "Gateway recorded no backend response for a client error",
        )
        .scope(SourceScope::GatewayAdmission)
        .severity(Severity::Warning)
        .owner(Owner::GatewayOperator)
        .cite(response, "http.response.status_code", status.map(|s| s.to_string()).unwrap_or_default())
        .cite(ttfb, "gateway.latency.backend_ttfb_ms", "unavailable (gateway sentinel)")
        .alternatives(&[
            "the gateway rejected the request in a pre-upstream phase (authentication, authorization, rate limiting, request policy)",
            "the backend timing was not recorded for another reason",
        ])
        .does_not_prove(&[
            "that the service was never reached",
            "which gateway phase or plugin produced the response",
        ])
        .confirm_with(&[
            "the gateway transaction log entry for this request (metadata.rejection_phase, latency_backend_ttfb_ms)",
        ])
        .missing(&["edge.request.rejected event with phase"]);
        if let Some(service) = services
            .first()
            .and_then(|s| s.observations.first().copied())
        {
            builder = builder
                .confidence(Confidence::ConflictingEvidence)
                .cite(service, "alloy.linked_server_span", "present")
                .explanation(
                    "The gateway recorded no backend response time, yet service telemetry is linked to the same gateway span.".into(),
                );
        } else {
            builder = builder.confidence(Confidence::Likely).explanation(
                "Ferrum Edge answered with a client error and exported its 'unknown' sentinel for backend time-to-headers, and no service telemetry is linked to this gateway request. That pattern is consistent with a gateway-side rejection before any upstream attempt.".into(),
            );
        }
        out.push(builder.build());
    }
}

/// R007: gateway error classification (X-Gateway-Error token or Edge error
/// class), and the gateway diagnostic reference a client observed.
fn rule_gateway_error(index: &Index<'_>, out: &mut Vec<Finding>) {
    const RULE: &str = "alloy.r007";
    const VERSION: u32 = 6;
    let header_events = index.report.observations.iter().filter(|o| {
        o.name == catalog::CLIENT_RESPONSE_HEADER
            && o.attr("header")
                .is_some_and(|h| h.eq_ignore_ascii_case("x-gateway-error"))
    });
    for observation in header_events {
        let token = observation.attr("value").unwrap_or_default();
        let known = EDGE_GATEWAY_ERROR_TOKENS.iter().find(|(t, _)| *t == token);
        let mut builder = FindingBuilder::new(
            "alloy.edge.gateway_error_token",
            RULE,
            VERSION,
            "Response carried a gateway error token",
        )
        .scope(SourceScope::GatewayToUpstream)
        .severity(Severity::Error)
        .owner(Owner::GatewayOperator)
        .cite(observation, "header.x-gateway-error", token)
        .does_not_prove(does_not_prove_for_token(token))
        .confirm_with(&[
            "the gateway transaction log error_class for this request",
            "gateway span attribute gateway.error.class",
        ]);
        builder = match known {
            Some((_, meaning)) => builder
                // Ferrum Edge v0.9.9 and v0.9.8 strip a backend-supplied
                // X-Gateway-Error, but older releases do not on every path, and
                // the header names no Edge version or authenticated sender, so it
                // caps at likely.
                .confidence(Confidence::Likely)
                .explanation(format!(
                    "X-Gateway-Error: {token}. {meaning} Ferrum Edge before v0.9.8 lets a backend inject the header on some paths, and the header names no gateway version, so it is not authenticated gateway evidence."
                ))
                .missing(&["authenticated gateway diagnostic record"]),
            None => builder.confidence(Confidence::Unknown).explanation(format!(
                "X-Gateway-Error carried an unrecognized token {token:?}; no meaning is inferred."
            )),
        };
        out.push(builder.build());
    }

    let references = index.report.observations.iter().filter(|o| {
        o.name == catalog::CLIENT_RESPONSE_HEADER
            && o.attr("header")
                .is_some_and(|h| h.eq_ignore_ascii_case(catalog::EDGE_DIAGNOSTIC_REF_HEADER))
    });
    for observation in references {
        out.push(diagnostic_ref_finding(observation, RULE, VERSION));
    }

    for view in index.edge.values() {
        let Some(error) = view.named(catalog::EDGE_GATEWAY_ERROR) else {
            continue;
        };
        let class = error.attr("error_class").unwrap_or("<unknown>");
        let confidence = if index.verified(error) {
            Confidence::Confirmed
        } else {
            Confidence::Likely
        };
        let builder = FindingBuilder::new(
            "alloy.edge.gateway_error_class",
            RULE,
            VERSION,
            "Gateway classified an upstream failure",
        )
        .scope(SourceScope::GatewayToUpstream)
        .severity(Severity::Error)
        .owner(Owner::GatewayOperator)
        .confidence(confidence)
        .cite(error, "gateway.error.class", class)
        .explanation(format!(
            "Ferrum Edge classified this request's failure as {class:?} in its own telemetry. The class is the gateway's typed verdict about the gateway-to-service exchange."
        ))
        .does_not_prove(&[
            "that the service process crashed or is down",
            "that a network device dropped packets",
        ])
        .confirm_with(&["the gateway transaction log entry for this request"]);
        out.push(builder.build());
    }
}

/// A Ferrum Edge diagnostic reference (`X-Ferrum-Diagnostic-Ref`) a client
/// observed on a response.
///
/// The header alone is never gateway evidence: it is not authenticated, and a
/// server that is not Ferrum Edge can send it. A well-formed reference is
/// therefore at most `likely`, names the lookup that would resolve it, and
/// raises no other finding. The rules never resolve it; the CLI's explicit
/// `diagnose --edge-admin-url` lookup does (ADR 0009). A malformed value is
/// `unknown`, is not interpreted, and is never put into a lookup.
fn diagnostic_ref_finding(observation: &Observation, rule: &str, version: u32) -> Finding {
    let value = observation.attr("value").unwrap_or_default();
    if !catalog::is_edge_diagnostic_ref(value) {
        return FindingBuilder::new(
            "alloy.edge.diagnostic_ref_malformed",
            rule,
            version,
            "Response carried a malformed gateway diagnostic reference",
        )
        .scope(SourceScope::Unknown)
        .severity(Severity::Warning)
        .owner(Owner::Unknown)
        .confidence(Confidence::Unknown)
        .cite(observation, "header.x-ferrum-diagnostic-ref", value)
        .explanation(format!(
            "X-Ferrum-Diagnostic-Ref carried {value:?}, which is not a reference Ferrum Edge mints (fd1_ and 32 lowercase hex digits, or fd2_, an 8-digit lowercase hex replica id, _, and 32 lowercase hex digits). No meaning is inferred, and it is not a value to look up."
        ))
        .alternatives(&[
            "a server or intermediary other than Ferrum Edge set the header",
            "the value was changed after the gateway sent it",
            "a later Ferrum Edge reference format that this version of Alloy does not know",
        ])
        .does_not_prove(&[
            "that Ferrum Edge sent the header",
            "that the gateway authored the response",
            "what failed",
        ])
        .build();
    }
    let replica = catalog::edge_diagnostic_ref_replica(value)
        .map(|id| format!(" Only the gateway process with replica id {id} resolves it."))
        .unwrap_or_default();
    let lookup = format!(
        "the gateway's record of this response: GET /diagnostics/v1/refs/{value} on the admin listener of the gateway process that served it, with an admin JWT whose scope includes diagnostics:read and whose ns claim names the gateway's namespace, before the reference expires (FERRUM_DIAGNOSTIC_REF_TTL_SECONDS, default 900)"
    );
    FindingBuilder::new(
        "alloy.edge.diagnostic_ref",
        rule,
        version,
        "Response carried a gateway diagnostic reference",
    )
    .scope(SourceScope::Unknown)
    .severity(Severity::Info)
    .owner(Owner::GatewayOperator)
    .confidence(Confidence::Likely)
    .cite(observation, "header.x-ferrum-diagnostic-ref", value)
    .explanation(format!(
        "X-Ferrum-Diagnostic-Ref: {value}. Ferrum Edge v0.9.9 and later stamp this opaque reference on the error responses the gateway authors when FERRUM_DIAGNOSTIC_REFS is errors or all, and remove any copy a backend or plugin sets. It embeds nothing about the request; only the gateway's authenticated lookup resolves it.{replica} The header itself is not authenticated, so it is not gateway evidence. Diagnosis rules do not resolve it; ferrum-alloy diagnose --edge-admin-url performs the authenticated lookup."
    ))
    .does_not_prove(&[
        "that Ferrum Edge minted the reference: the header is not authenticated",
        "what failed, or which side caused it: the reference embeds no cause",
        "that the reference still resolves: it expires and can be evicted",
    ])
    .confirm_with(&[lookup.as_str()])
    .missing(&["authenticated gateway diagnostic record for this reference"])
    .build()
}

fn does_not_prove_for_token(token: &str) -> &'static [&'static str] {
    match token {
        "connection_failure" => &[
            "that DNS resolution failed",
            "that TLS failed",
            "that the service is down",
            "that the backend refused or failed the connection: the gateway's own limits or egress policy can refuse first",
            "that no connection was made: a connected backend can refuse the request unprocessed or close the connection before it is sent",
        ],
        "backend_timeout" => &[
            "that the service received the request",
            "that the service is slow rather than unreachable",
        ],
        "backend_error" => &["that the service itself returned this error"],
        "circuit_breaker_open" => &["that the service is down right now"],
        "overload" => &["that the gateway host is CPU-bound"],
        "request_timeout" => &[
            "that the service received the request",
            "which gateway phase used up the deadline",
        ],
        "loop_detected" => &[
            "that the request crossed other gateways: a client can send X-Ferrum-Hops itself",
            "that a routing loop exists",
        ],
        _ => &["any specific root cause"],
    }
}

/// Where an operation ran relative to the header phase of its server request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// Same-instance intervals place the operation inside the header phase.
    Inside,
    /// Same-instance intervals place the operation after response headers were
    /// produced, for example while the response body was streamed.
    AfterHeaders,
    /// Same-instance intervals show the operation crossing a header-phase
    /// boundary, so only part of its duration belongs to the header phase.
    Straddles,
    /// No same-instance intervals place the operation.
    Unknown,
}

/// Places `operation` relative to the header-phase interval of `server`
/// (`alloy.server.time_to_headers`). Intervals from different or unnamed
/// producer instances are never compared.
fn placement(operation: &Observation, server: &Observation, slack_nanos: u64) -> Placement {
    let (Some(inner), Some(outer)) = (&operation.interval, &server.interval) else {
        return Placement::Unknown;
    };
    if !same_instance(operation, server) || inner.start_unix_nano > inner.end_unix_nano {
        return Placement::Unknown;
    }
    if inner.within(outer, slack_nanos) {
        Placement::Inside
    } else if inner.start_unix_nano.saturating_add(slack_nanos) >= outer.end_unix_nano {
        Placement::AfterHeaders
    } else {
        Placement::Straddles
    }
}

/// R002: one explicitly instrumented operation dominated time-to-headers.
///
/// Only operations placed inside the header phase, or whose placement is
/// unknown, are compared. An operation the evidence places after headers, or
/// across the headers boundary, cannot explain the time to headers with its
/// whole duration, so it is never compared. Unknown placement yields at most
/// `unknown` confidence.
fn rule_operation_dominates(index: &Index<'_>, thresholds: &Thresholds, out: &mut Vec<Finding>) {
    const RULE: &str = "alloy.r002";
    const VERSION: u32 = 3;
    let operations_by_service = index.operations_by_service_ancestor(|| {});
    for view in index.service.values() {
        let Some(server) = view.named(catalog::ALLOY_TIME_TO_HEADERS) else {
            continue;
        };
        let Some(server_ms) = server.duration_ms() else {
            continue;
        };
        if server_ms < thresholds.dominance_min_ms {
            continue;
        }
        let Some(server_span) = view.span else {
            continue;
        };
        // Candidate operations: descendants of this server span. An operation
        // placed inside the header phase outranks one whose placement is
        // unknown; otherwise the longest wins.
        let mut best: Option<(&Observation, f64, bool)> = None;
        for operation in operations_by_service
            .get(&span_key(server_span))
            .into_iter()
            .flatten()
        {
            let Some(op_ms) = operation.duration_ms() else {
                continue;
            };
            let nested = match placement(operation, server, thresholds.nesting_slack_nanos) {
                Placement::Inside => true,
                Placement::Unknown => false,
                Placement::AfterHeaders | Placement::Straddles => continue,
            };
            let rank = (nested, op_ms);
            if best.is_none_or(|(_, best_ms, best_nested)| rank > (best_nested, best_ms)) {
                best = Some((operation, op_ms, nested));
            }
        }
        let Some((operation, op_ms, nested)) = best else {
            continue;
        };
        if op_ms > server_ms {
            // Handled by the inconsistency rule when nesting is claimed;
            // otherwise the operation outlived the response head (for example
            // it continued in the body or in background work).
            if nested {
                out.push(
                    FindingBuilder::new(
                        "alloy.evidence.operation_exceeds_enclosing",
                        "alloy.r006",
                        3,
                        "Nested operation is longer than its enclosing measurement",
                    )
                    .scope(SourceScope::UpstreamApplication)
                    .severity(Severity::Warning)
                    .confidence(Confidence::ConflictingEvidence)
                    .owner(Owner::ApiOwner)
                    .cite(server, "alloy.server.time_to_headers", ms(server_ms))
                    .cite(operation, "alloy.operation.duration", ms(op_ms))
                    .explanation(
                        "An operation recorded inside the request's time-to-headers interval reports a longer duration than that interval. The measurements are inconsistent; no dominance claim is made.".into(),
                    )
                    .does_not_prove(&[
                        "which of the service time-to-headers measurement or operation duration is inaccurate",
                        "whether clock skew or a misattributed parent span explains the apparent nesting",
                        "that time was not double-counted in either measurement",
                    ])
                    .build(),
                );
            }
            continue;
        }
        let fraction = op_ms / server_ms;
        if fraction < thresholds.dominance_fraction {
            continue;
        }
        let op_name = operation
            .attr("operation.name")
            .unwrap_or("<unnamed operation>");
        let is_db = operation.attr("operation.kind") == Some("db");
        let confidence = match (nested, index.verified(operation) && index.verified(server)) {
            (true, true) => Confidence::Confirmed,
            (true, false) => Confidence::Likely,
            (false, _) => Confidence::Unknown,
        };
        let explanation = if nested {
            format!(
                "The application-observed operation {op_name:?} took {} of the {} the service spent before producing response headers ({:.0}%). Only the single largest operation is compared; overlapping operations are never added together.",
                ms(op_ms),
                ms(server_ms),
                fraction * 100.0
            )
        } else {
            format!(
                "The application-observed operation {op_name:?} took {}, {:.0}% of the {} the service spent before producing response headers, but no same-instance intervals place it inside that phase. It may have run while the response body was produced, so it is not attributed to the time to headers. Only the single largest operation is compared; overlapping operations are never added together.",
                ms(op_ms),
                fraction * 100.0,
                ms(server_ms)
            )
        };
        let mut builder = FindingBuilder::new(
            "alloy.service.operation_dominates",
            RULE,
            VERSION,
            "An instrumented operation dominated the service's time to response headers",
        )
        .scope(SourceScope::UpstreamApplication)
        .severity(if nested {
            Severity::Warning
        } else {
            Severity::Info
        })
        .owner(Owner::ApiOwner)
        .confidence(confidence)
        .cite(server, "alloy.server.time_to_headers", ms(server_ms))
        .cite(operation, "alloy.operation.duration", format!("{} ({op_name})", ms(op_ms)))
        .explanation(explanation)
        .alternatives(&[
            "the dependency was slow",
            "the operation waited on a contended resource (pool, lock, or rate limit) that is inside the measured interval",
        ])
        .confirm_with(&[
            "the dependency's own server-side measurements for the same time window",
            "pool wait measurements (alloy.db.pool_wait) for the same request",
        ]);
        if is_db {
            builder = builder.does_not_prove(&[
                "database server execution time (this is application-observed call time, including pool wait, network transfer, and driver work)",
                "that the query plan is inefficient",
            ]);
        } else {
            builder = builder.does_not_prove(&[
                "which part of the operation was slow",
                "that removing the operation would reduce end-user latency by the same amount",
            ]);
        }
        if !nested {
            builder = builder
                .does_not_prove(&[
                    "that the operation ran before response headers were produced (no same-instance intervals place it in the header phase; it may have run during the response body)",
                ])
                .missing(&[
                    "same-instance intervals placing the operation inside the header phase",
                ]);
        }
        out.push(builder.build());
    }
}

fn same_instance(a: &Observation, b: &Observation) -> bool {
    match (&a.producer.instance, &b.producer.instance) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

/// Rule id of the gateway-to-service timing comparison.
const R003: &str = "alloy.r003";
/// Version of [`R003`].
const R003_VERSION: u32 = 4;

/// Why a service span directly under the gateway span is not compared when
/// the gateway request has attempt spans.
const UNLINKED_SERVICE_NOTE: &str =
    "A service span whose parent is the gateway span, not an attempt span, is not compared.";

/// What confirms a residual that a gateway backend attempt span explains.
const ATTEMPT_CONFIRM_WITH: &[&str] = &[
    "gateway attempt span connection reuse and setup attributes",
    "gateway retry reason and sibling attempt intervals",
];

/// Why a backend attempt's duration is not compared with the service request
/// it reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AttemptGap {
    /// The gateway recorded no response buffering mode, so the matching
    /// service measurement is unknown.
    UnknownBuffering,
    /// The attempt span has no usable duration: a timestamp is missing, or
    /// its end precedes its start.
    AttemptDuration,
    /// A buffered attempt that may have ended at its response head.
    BufferedEnd,
    /// The service measurement with matching boundaries is missing or
    /// unusable.
    ServiceMeasurement,
}

impl AttemptGap {
    /// Why the attempt was not compared.
    fn reason(self) -> &'static str {
        match self {
            Self::UnknownBuffering => "the gateway did not record whether the response streamed",
            Self::AttemptDuration => {
                "the attempt span lacks a timestamp, or its end precedes its start"
            }
            Self::BufferedEnd => {
                "the buffered attempt may have ended at its response head (HTTP/3 bridge)"
            }
            Self::ServiceMeasurement => {
                "the matching service measurement is missing or not a usable duration"
            }
        }
    }

    /// The evidence that would make the attempt comparable.
    fn missing(self) -> &'static str {
        match self {
            Self::UnknownBuffering => "gateway response buffering mode",
            Self::AttemptDuration => {
                "a usable gateway attempt duration (both span timestamps, end not before start)"
            }
            Self::BufferedEnd => {
                "a gateway attempt end boundary that includes the buffered response body"
            }
            Self::ServiceMeasurement => "a usable service measurement with matching boundaries",
        }
    }
}

/// One backend attempt's duration and the service measurement whose
/// boundaries match it.
#[derive(Debug, Clone, Copy)]
struct AttemptTiming<'a> {
    duration: &'a Observation,
    service: &'a Observation,
    gateway_ms: f64,
    service_ms: f64,
}

/// Pairs a backend attempt span's duration with the service measurement whose
/// boundaries match it. A streamed attempt ends at the response head, so it
/// matches the service's time to headers. A buffered attempt ends with the
/// complete response, so it matches the service's total duration, except on
/// Ferrum Edge's HTTP/3 bridge to an HTTP/1.1 or HTTP/2 backend, where it
/// usually ends at the response head. Edge names no frontend protocol, but
/// only its direct HTTP/2 and gRPC pools, which that bridge does not use,
/// report connection reuse. A buffered attempt without that report is not
/// compared.
fn attempt_timing<'a>(
    attempt: &RequestView<'a>,
    service: &RequestView<'a>,
    streamed: Option<&str>,
) -> Result<AttemptTiming<'a>, AttemptGap> {
    let name = match streamed {
        Some("true") => catalog::ALLOY_TIME_TO_HEADERS,
        Some("false") => catalog::ALLOY_SERVER_DURATION,
        _ => return Err(AttemptGap::UnknownBuffering),
    };
    let Some(duration) = attempt.attempt_duration() else {
        return Err(AttemptGap::AttemptDuration);
    };
    let Some(gateway_ms) = duration.duration_ms() else {
        return Err(AttemptGap::AttemptDuration);
    };
    let pooled = attempt.named(catalog::EDGE_BACKEND_CONNECTION_REUSED);
    if streamed == Some("false") && pooled.is_none() {
        return Err(AttemptGap::BufferedEnd);
    }
    let Some(service_obs) = service.named(name) else {
        return Err(AttemptGap::ServiceMeasurement);
    };
    let Some(service_ms) = service_obs.duration_ms() else {
        return Err(AttemptGap::ServiceMeasurement);
    };
    Ok(AttemptTiming {
        duration,
        service: service_obs,
        gateway_ms,
        service_ms,
    })
}

/// A duration as cited: its value, or its availability when it has none.
fn cited(observation: &Observation) -> String {
    match observation.duration_ms() {
        Some(value) => ms(value),
        None => observation.availability.as_str().to_owned(),
    }
}

/// The attempt number Edge recorded on a backend attempt span.
fn attempt_number(attempt: &RequestView<'_>) -> Option<u32> {
    attempt
        .observations
        .iter()
        .find_map(|observation| observation.scope.attempt)
}

/// Whether Edge said what connection setup cost a backend attempt: a measured
/// setup, or a reused connection, which has no setup phase.
fn setup_known(attempt: &RequestView<'_>) -> bool {
    let measured = attempt
        .named(catalog::EDGE_BACKEND_CONNECTION_SETUP)
        .is_some_and(|setup| setup.duration_ms().is_some());
    let reused = attempt
        .named(catalog::EDGE_BACKEND_CONNECTION_REUSED)
        .is_some_and(|reuse| reuse.attr("reused") == Some("true"));
    measured || reused
}

/// Cites the connection setup, connection reuse, and retry reason Edge
/// recorded on a backend attempt span.
fn cite_attempt_connection(
    mut builder: FindingBuilder,
    attempt: &RequestView<'_>,
    duration: &Observation,
) -> FindingBuilder {
    if let Some(setup) = attempt.named(catalog::EDGE_BACKEND_CONNECTION_SETUP)
        && let Some(value) = setup.duration_ms()
    {
        builder = builder.cite(setup, catalog::EDGE_BACKEND_CONNECTION_SETUP, ms(value));
    }
    if let Some(reuse) = attempt.named(catalog::EDGE_BACKEND_CONNECTION_REUSED)
        && let Some(reused) = reuse.attr("reused")
    {
        builder = builder.cite(reuse, "gateway.backend.connection.reused", reused);
    }
    if let Some(reason) = duration.attr("retry_reason") {
        builder = builder.cite(duration, "gateway.backend.retry_reason", reason);
    }
    builder
}

/// `alloy.evidence.service_exceeds_gateway` for one backend attempt: the
/// service measured longer than the attempt that reached it.
fn service_exceeds_attempt(timing: AttemptTiming<'_>) -> Finding {
    let residual = timing.gateway_ms - timing.service_ms;
    let service = timing.service;
    FindingBuilder::new(
        "alloy.evidence.service_exceeds_gateway",
        "alloy.r006",
        3,
        "Service measured longer than the gateway's backend measurement",
    )
    .scope(SourceScope::GatewayToUpstream)
    .severity(Severity::Warning)
    .owner(Owner::Unknown)
    .confidence(Confidence::ConflictingEvidence)
    .cite(
        timing.duration,
        catalog::EDGE_BACKEND_ATTEMPT_DURATION,
        ms(timing.gateway_ms),
    )
    .cite(service, &service.name, ms(timing.service_ms))
    .explanation(format!(
        "The service measured {} but the gateway measured only {} for this backend attempt. The difference ({}) is negative, which the declared boundaries do not allow; it is reported instead of being clamped to zero.",
        ms(timing.service_ms),
        ms(timing.gateway_ms),
        ms(residual)
    ))
    .alternatives(&[
        "the measurements describe different requests or attempts",
        "one producer's boundaries differ from its documentation",
    ])
    .does_not_prove(&[
        "which measurement is inaccurate",
        "whether clock skew or a misattributed parent span explains the difference",
    ])
    .build()
}

/// `alloy.gateway.timings_not_comparable` for the backend attempt that reached
/// the only service request linked to a gateway request.
fn attempt_not_comparable(
    ttfb: &Observation,
    attempt: &RequestView<'_>,
    service: &RequestView<'_>,
    gap: AttemptGap,
) -> Finding {
    let mut builder = FindingBuilder::new(
        "alloy.gateway.timings_not_comparable",
        R003,
        R003_VERSION,
        "Gateway and service timings are not comparable",
    )
    .scope(SourceScope::GatewayToUpstream)
    .severity(Severity::Info)
    .owner(Owner::Unknown)
    .confidence(Confidence::Unknown)
    .cite(ttfb, "gateway.latency.backend_ttfb_ms", cited(ttfb))
    .explanation(format!(
        "The service request is linked to the gateway request through a backend attempt span, but {}, so no difference is computed.",
        gap.reason()
    ))
    .does_not_prove(&[
        "whether the gateway or service was fast or slow",
        "the size or cause of any gateway-to-service timing difference",
    ])
    .missing(&[gap.missing()]);
    if ttfb.duration_ms().is_none() {
        builder = builder.missing(&["gateway backend time to headers"]);
    }
    if let Some(duration) = attempt.attempt_duration() {
        builder = builder.cite(
            duration,
            catalog::EDGE_BACKEND_ATTEMPT_DURATION,
            cited(duration),
        );
    }
    if let Some(first) = service.observations.first() {
        builder = builder.cite(first, "alloy.server_span", "linked");
    }
    builder.build()
}

/// Compares the duration of the backend attempt that reached the only service
/// request linked to a gateway request with that service request.
fn compare_attempt(
    index: &Index<'_>,
    thresholds: &Thresholds,
    ttfb: &Observation,
    attempt: &RequestView<'_>,
    timing: AttemptTiming<'_>,
    out: &mut Vec<Finding>,
) {
    let duration = timing.duration;
    let service = timing.service;
    let gateway_ms = timing.gateway_ms;
    let service_ms = timing.service_ms;
    let residual = gateway_ms - service_ms;
    if residual < 0.0 {
        out.push(service_exceeds_attempt(timing));
        return;
    }
    if residual < thresholds.residual_min_ms
        || residual / gateway_ms < thresholds.residual_min_fraction
    {
        return;
    }
    let streamed = ttfb.attr("edge.response.streamed");
    let comparison = if streamed == Some("true") {
        "service time-to-headers (streamed response)"
    } else {
        "service total duration (buffered response: the attempt includes the body)"
    };
    // The residual depends on both measurements, so a confirmed claim needs
    // verified provenance for each of them plus the gateway's attempt.
    let attempt_known = duration.scope.attempt.is_some();
    let gateway_verified = index.verified(duration);
    let service_verified = index.verified(service);
    let confirmed = attempt_known && gateway_verified && service_verified;
    // Other attempts and the time between attempts lie outside this attempt
    // span, so retries and backoff are not alternatives here.
    let mut builder = FindingBuilder::new(
        "alloy.gateway.unattributed_interval",
        R003,
        R003_VERSION,
        "Large unattributed interval between gateway and service",
    )
    .scope(SourceScope::GatewayToUpstream)
    .severity(Severity::Warning)
    .owner(Owner::Unknown)
    .confidence(if confirmed {
        Confidence::Confirmed
    } else {
        Confidence::Likely
    })
    .cite(
        duration,
        catalog::EDGE_BACKEND_ATTEMPT_DURATION,
        ms(gateway_ms),
    )
    .cite(service, &service.name, ms(service_ms))
    .explanation(format!(
        "The gateway measured {} for this backend attempt; the {comparison} was {}. {} ({:.0}%) is unattributed: neither producer measured it.",
        ms(gateway_ms),
        ms(service_ms),
        ms(residual),
        residual / gateway_ms * 100.0
    ))
    .alternatives(&[
        "connection establishment (DNS, TCP, TLS) by the gateway for this attempt",
        "request transfer and queuing before the request entered Alloy middleware (accept backlog, TLS, header parsing)",
        "an intermediary between gateway and service",
    ])
    .alternatives(&[if streamed == Some("true") {
        "transfer of the response headers back to the gateway"
    } else {
        "response body transfer and flow control back to the gateway"
    }])
    .does_not_prove(&[
        "network latency",
        "that the network is slow",
        "that the service was idle during the interval",
    ])
    .confirm_with(ATTEMPT_CONFIRM_WITH);
    builder = cite_attempt_connection(builder, attempt, duration);
    if !confirmed {
        if !attempt_known {
            builder = builder.missing(&["gateway attempt identity"]);
        }
        if !setup_known(attempt) {
            builder = builder.missing(&["gateway connection setup timing"]);
        }
        if !gateway_verified {
            builder = builder.missing(&["verified gateway provenance for the backend timing"]);
        }
        if !service_verified {
            builder = builder.missing(&["verified service provenance for the service timing"]);
        }
    }
    out.push(builder.build());
}

/// `alloy.gateway.multiple_service_attempts` for a gateway request whose
/// backend attempt spans have durations. Each attempt is compared with the
/// service request it reached; an attempt that is not compared says why, and
/// one the service outlasted is reported as conflicting evidence instead.
fn compare_attempts<'a>(
    index: &Index<'a>,
    edge_span: &SpanRef,
    ttfb: &Observation,
    services: &[&RequestView<'a>],
    out: &mut Vec<Finding>,
) {
    let streamed = ttfb.attr("edge.response.streamed");
    let mut builder = FindingBuilder::new(
        "alloy.gateway.multiple_service_attempts",
        R003,
        R003_VERSION,
        "Several service requests share one gateway request",
    )
    .scope(SourceScope::GatewayToUpstream)
    .severity(Severity::Info)
    .owner(Owner::GatewayOperator)
    .confidence(Confidence::Likely)
    .cite(ttfb, "gateway.latency.backend_ttfb_ms", cited(ttfb))
    .does_not_prove(&["which attempt produced the final response"]);
    // Each service request with the attempt span it names as its parent, in
    // attempt order.
    let mut linked = Vec::new();
    let mut unlinked = 0;
    for service in services {
        match index.attempt_of(service, edge_span) {
            Some(attempt) => linked.push((attempt_number(attempt), attempt, *service)),
            None => unlinked += 1,
        }
    }
    linked.sort_by_key(|(number, _, _)| (number.is_none(), *number));
    let mut compared = Vec::new();
    let mut skipped = Vec::new();
    let mut conflicting = Vec::new();
    let mut gaps = BTreeSet::new();
    let mut setup_unknown = false;
    for (number, attempt, service) in linked {
        let label = match number {
            Some(number) => number.to_string(),
            None => "unknown".to_owned(),
        };
        let timing = match attempt_timing(attempt, service, streamed) {
            Ok(timing) => timing,
            Err(gap) => {
                if let Some(duration) = attempt.attempt_duration() {
                    builder = builder.cite(
                        duration,
                        catalog::EDGE_BACKEND_ATTEMPT_DURATION,
                        cited(duration),
                    );
                }
                skipped.push(format!("attempt {label}, because {}", gap.reason()));
                gaps.insert(gap);
                continue;
            }
        };
        let residual = timing.gateway_ms - timing.service_ms;
        if residual < 0.0 {
            out.push(service_exceeds_attempt(timing));
            conflicting.push(format!("attempt {label}"));
            continue;
        }
        compared.push(format!(
            "attempt {label}: gateway attempt {} minus service {} = {}",
            ms(timing.gateway_ms),
            ms(timing.service_ms),
            ms(residual)
        ));
        let service_obs = timing.service;
        builder = builder.cite(
            timing.duration,
            catalog::EDGE_BACKEND_ATTEMPT_DURATION,
            ms(timing.gateway_ms),
        );
        builder = builder.cite(service_obs, &service_obs.name, ms(timing.service_ms));
        builder = cite_attempt_connection(builder, attempt, timing.duration);
        setup_unknown |= !setup_known(attempt);
    }
    let summary = if compared.is_empty() {
        format!(
            "{} service server spans are linked to this gateway request, but no backend attempt span has a comparable service duration. Per-attempt timings are not subtracted.",
            services.len()
        )
    } else {
        format!(
            "Per-attempt gateway durations are compared with the matching service durations: {}. These residuals can include connection setup and transfer within each attempt; a retry reason identifies a retried attempt.",
            compared.join("; ")
        )
    };
    let mut parts = vec![summary];
    if !conflicting.is_empty() {
        parts.push(format!(
            "The service measured longer than the gateway attempt for {}, which is reported as conflicting evidence and not compared.",
            conflicting.join(", ")
        ));
    }
    if !skipped.is_empty() {
        parts.push(format!("Not compared: {}.", skipped.join("; ")));
    }
    if unlinked > 0 {
        parts.push(UNLINKED_SERVICE_NOTE.to_owned());
    }
    builder = builder.explanation(parts.join(" "));
    for gap in gaps {
        builder = builder.missing(&[gap.missing()]);
    }
    if unlinked > 0 {
        builder = builder.missing(&["an attempt span for every linked service"]);
    }
    if setup_unknown {
        builder = builder.missing(&["gateway connection setup timing"]);
    }
    for service in services {
        if let Some(first) = service.observations.first() {
            builder = builder.cite(first, "alloy.server_span", "linked");
        }
    }
    out.push(builder.build());
}

/// R003: gateway backend time minus service time, when comparable.
fn rule_unattributed_interval(index: &Index<'_>, thresholds: &Thresholds, out: &mut Vec<Finding>) {
    const RULE: &str = R003;
    const VERSION: u32 = R003_VERSION;
    for view in index.edge.values() {
        let Some(edge_span) = view.span else {
            continue;
        };
        let Some(ttfb) = view.named(catalog::EDGE_BACKEND_TIME_TO_HEADERS) else {
            continue;
        };
        // Edge's "unknown" backend time ends the comparison unless the
        // gateway's attempt spans carry their own durations.
        let timed_attempts = index
            .attempts_under(edge_span)
            .iter()
            .any(|attempt| attempt.attempt_duration().is_some());
        let edge_ms = ttfb.duration_ms();
        if edge_ms.is_none() && !timed_attempts {
            continue;
        }
        let services = index.services_under(edge_span);
        if services.is_empty() {
            continue;
        }
        if services.len() > 1 {
            if timed_attempts {
                compare_attempts(index, edge_span, ttfb, &services, out);
                continue;
            }
            let Some(edge_ms) = edge_ms else {
                continue;
            };
            let mut builder = FindingBuilder::new(
                "alloy.gateway.multiple_service_attempts",
                RULE,
                VERSION,
                "Several service requests share one gateway request",
            )
            .scope(SourceScope::GatewayToUpstream)
            .severity(Severity::Info)
            .owner(Owner::GatewayOperator)
            .confidence(Confidence::Likely)
            .cite(ttfb, "gateway.latency.backend_ttfb_ms", ms(edge_ms))
            .explanation(format!(
                "{} service server spans are linked to the same gateway span, directly or through gateway backend attempt spans, so these are probably separate attempts. Ferrum Edge v0.9.8 reuses one traceparent for every retry attempt; v0.9.9 and later export a span per attempt, but this report has no gateway backend attempt span with a duration for this request, so per-attempt timing cannot be compared. Gateway and service timings are not compared.",
                services.len()
            ))
            .does_not_prove(&["which attempt produced the final response"])
            .missing(&["per-attempt gateway spans or attempt identifiers"]);
            for service in &services {
                if let Some(first) = service.observations.first() {
                    builder = builder.cite(first, "alloy.server_span", "linked");
                }
            }
            out.push(builder.build());
            continue;
        }
        let Some(service) = services.first() else {
            continue;
        };
        let streamed = ttfb.attr("edge.response.streamed");
        // A buffered attempt whose end boundary is uncertain falls back to the
        // gateway's aggregate, which includes the body.
        let mut fallback = None;
        if let Some(attempt) = index.attempt_of(service, edge_span)
            && attempt.attempt_duration().is_some()
        {
            let gap = match attempt_timing(attempt, service, streamed) {
                Ok(timing) => {
                    compare_attempt(index, thresholds, ttfb, attempt, timing, out);
                    continue;
                }
                Err(gap) => gap,
            };
            // An unusable attempt duration, or no gateway aggregate, leaves
            // nothing to compare. Otherwise the aggregate comparison reports
            // an unknown buffering mode or service measurement as it does
            // without attempt spans.
            if edge_ms.is_none() || gap == AttemptGap::AttemptDuration {
                out.push(attempt_not_comparable(ttfb, attempt, service, gap));
                continue;
            }
            if gap == AttemptGap::BufferedEnd {
                fallback = Some(gap);
            }
        }
        let Some(edge_ms) = edge_ms else {
            continue;
        };
        let (service_obs, comparison) = match streamed {
            Some("true") => (
                service.named(catalog::ALLOY_TIME_TO_HEADERS),
                "service time-to-headers (streamed response)",
            ),
            Some("false") => (
                service.named(catalog::ALLOY_SERVER_DURATION),
                "service total duration (buffered response: the gateway measurement includes the body)",
            ),
            _ => (None, ""),
        };
        let Some(service_obs) = service_obs else {
            let mut builder = FindingBuilder::new(
                "alloy.gateway.timings_not_comparable",
                RULE,
                VERSION,
                "Gateway and service timings are not comparable",
            )
            .scope(SourceScope::GatewayToUpstream)
            .severity(Severity::Info)
            .owner(Owner::Unknown)
            .confidence(Confidence::Unknown)
            .cite(ttfb, "gateway.latency.backend_ttfb_ms", ms(edge_ms))
            .explanation(
                "The gateway's backend measurement boundaries could not be matched to a service measurement (unknown response buffering mode or missing service measurement), so no difference is computed.".into(),
            )
            .does_not_prove(&[
                "whether the gateway or service was fast or slow",
                "the size or cause of any gateway-to-service timing difference",
            ])
            .missing(&["gateway response buffering mode", "matching service measurement"]);
            if let Some(first) = service.observations.first() {
                builder = builder.cite(first, "alloy.server_span", "linked");
            }
            out.push(builder.build());
            continue;
        };
        let Some(service_ms) = service_obs.duration_ms() else {
            out.push(
                FindingBuilder::new(
                    "alloy.gateway.timings_not_comparable",
                    RULE,
                    VERSION,
                    "Gateway and service timings are not comparable",
                )
                .scope(SourceScope::GatewayToUpstream)
                .severity(Severity::Info)
                .owner(Owner::Unknown)
                .confidence(Confidence::Unknown)
                .cite(ttfb, "gateway.latency.backend_ttfb_ms", ms(edge_ms))
                .cite(service_obs, &service_obs.name, "not a usable duration")
                .explanation(
                    "The service measurement that matches the gateway's backend measurement boundaries has no usable duration (it is not measured, has an unrecognized kind or unit, or is negative), so no difference is computed.".into(),
                )
                .does_not_prove(&[
                    "whether the gateway or service was fast or slow",
                    "the size or cause of any gateway-to-service timing difference",
                ])
                .missing(&["a usable service measurement with matching boundaries"])
                .build(),
            );
            continue;
        };
        let residual = edge_ms - service_ms;
        if residual < 0.0 {
            out.push(
                FindingBuilder::new(
                    "alloy.evidence.service_exceeds_gateway",
                    "alloy.r006",
                    3,
                    "Service measured longer than the gateway's backend measurement",
                )
                .scope(SourceScope::GatewayToUpstream)
                .severity(Severity::Warning)
                .owner(Owner::Unknown)
                .confidence(Confidence::ConflictingEvidence)
                .cite(ttfb, "gateway.latency.backend_ttfb_ms", ms(edge_ms))
                .cite(service_obs, &service_obs.name, ms(service_ms))
                .explanation(format!(
                    "The service measured {} but the gateway measured only {} for the enclosing backend exchange. The difference ({}) is negative, which the declared boundaries do not allow; it is reported instead of being clamped to zero.",
                    ms(service_ms),
                    ms(edge_ms),
                    ms(residual)
                ))
                .alternatives(&[
                    "the measurements describe different requests or attempts",
                    "one producer's boundaries differ from its documentation",
                ])
                .does_not_prove(&[
                    "which measurement is inaccurate",
                    "whether clock skew or a misattributed parent span explains the difference",
                ])
                .build(),
            );
            continue;
        }
        if residual < thresholds.residual_min_ms
            || residual / edge_ms < thresholds.residual_min_fraction
        {
            continue;
        }
        // The residual depends on both measurements, so a confirmed claim needs
        // verified provenance for each of them plus the gateway's attempt.
        let attempt_known = ttfb.scope.attempt.is_some();
        let gateway_verified = index.verified(ttfb);
        let service_verified = index.verified(service_obs);
        let confirmed = attempt_known && gateway_verified && service_verified;
        let mut builder = FindingBuilder::new(
            "alloy.gateway.unattributed_interval",
            RULE,
            VERSION,
            "Large unattributed interval between gateway and service",
        )
        .scope(SourceScope::GatewayToUpstream)
        .severity(Severity::Warning)
        .owner(Owner::Unknown)
        .confidence(if confirmed {
            Confidence::Confirmed
        } else {
            Confidence::Likely
        })
        .cite(ttfb, "gateway.latency.backend_ttfb_ms", ms(edge_ms))
        .cite(service_obs, &service_obs.name, ms(service_ms))
        .explanation(format!(
            "The gateway measured {} from backend dispatch to response headers; the {comparison} was {}. {} ({:.0}%) is unattributed: neither producer measured it.",
            ms(edge_ms),
            ms(service_ms),
            ms(residual),
            residual / edge_ms * 100.0
        ))
        .alternatives(&[
            "connection establishment (DNS, TCP, TLS) by the gateway",
            "gateway retries and backoff for attempts that never reached the service",
            "request transfer and queuing before the request entered Alloy middleware (accept backlog, TLS, header parsing)",
            "an intermediary between gateway and service",
        ])
        .alternatives(&[if streamed == Some("true") {
            "transfer of the response headers back to the gateway"
        } else {
            "response body transfer and flow control back to the gateway"
        }])
        .does_not_prove(&[
            "network latency",
            "that the network is slow",
            "that the service was idle during the interval",
        ]);
        if fallback.is_some() {
            builder = builder.confirm_with(ATTEMPT_CONFIRM_WITH);
        } else {
            builder = builder.confirm_with(&[
                "gateway connection-pool reuse and connect timing from this request's gateway backend attempt span (Ferrum Edge v0.9.8 records neither)",
                "gateway retry logs (\"Retrying backend request\") for this request",
            ]);
        }
        if !confirmed {
            if !attempt_known {
                builder = builder.missing(&["gateway attempt identity"]);
            }
            builder = builder.missing(&["gateway connection setup timing"]);
            if !gateway_verified {
                builder = builder.missing(&["verified gateway provenance for the backend timing"]);
            }
            if !service_verified {
                builder = builder.missing(&["verified service provenance for the service timing"]);
            }
        }
        if let Some(gap) = fallback {
            builder = builder.missing(&[gap.missing()]);
        }
        out.push(builder.build());
    }
}

/// R005: response headers were fast but the body kept streaming.
fn rule_streaming(index: &Index<'_>, thresholds: &Thresholds, out: &mut Vec<Finding>) {
    const RULE: &str = "alloy.r005";
    const VERSION: u32 = 2;
    for view in index.service.values() {
        let (Some(head), Some(body)) = (
            view.named(catalog::ALLOY_TIME_TO_HEADERS),
            view.named(catalog::ALLOY_BODY_DURATION),
        ) else {
            continue;
        };
        let (Some(head_ms), Some(body_ms)) = (head.duration_ms(), body.duration_ms()) else {
            continue;
        };
        if body_ms < thresholds.streaming_min_ms || body_ms < head_ms * 2.0 {
            continue;
        }
        let outcome = body.attr("body.outcome").unwrap_or("unknown");
        out.push(
            FindingBuilder::new(
                "alloy.response.streaming_dominates",
                RULE,
                VERSION,
                "Most of the request was spent streaming the response body",
            )
            .scope(SourceScope::ResponseDelivery)
            .severity(Severity::Info)
            .owner(Owner::ApiOwner)
            .confidence(if index.verified(head) && index.verified(body) {
                Confidence::Confirmed
            } else {
                Confidence::Likely
            })
            .cite(head, "alloy.server.time_to_headers", ms(head_ms))
            .cite(body, "alloy.server.body_duration", format!("{} (outcome {outcome})", ms(body_ms)))
            .explanation(format!(
                "The service produced response headers after {} and the body stream then lasted {} (outcome: {outcome}).",
                ms(head_ms),
                ms(body_ms)
            ))
            .does_not_prove(&[
                "when the client received the bytes (Alloy observes frames handed to Hyper, not delivery)",
                "that the handler was slow; long-lived streams (SSE, downloads) are expected to last",
            ])
            .build(),
        );
    }
}

/// R008: the response body did not complete from the service's view.
fn rule_body_incomplete(index: &Index<'_>, out: &mut Vec<Finding>) {
    const RULE: &str = "alloy.r008";
    const VERSION: u32 = 2;
    for view in index.service.values() {
        let Some(body) = view.named(catalog::ALLOY_BODY_DURATION) else {
            continue;
        };
        let outcome = body.attr("body.outcome").unwrap_or("unknown");
        if !matches!(outcome, "cancelled" | "error") {
            continue;
        }
        let when = body.duration_ms().map_or_else(
            || "at an unknown time".to_owned(),
            |v| format!("after {}", ms(v)),
        );
        out.push(
            FindingBuilder::new(
                "alloy.response.body_incomplete",
                RULE,
                VERSION,
                "Response body did not complete",
            )
            .scope(SourceScope::ResponseDelivery)
            .severity(Severity::Warning)
            .owner(Owner::Unknown)
            .confidence(if index.verified(body) {
                Confidence::Confirmed
            } else {
                Confidence::Likely
            })
            .cite(body, "alloy.response.body.outcome", outcome)
            .explanation(format!(
                "The service's response body ended with outcome {outcome:?} {when}: it was {} before the final frame.",
                if outcome == "cancelled" { "dropped" } else { "terminated by an error" }
            ))
            .alternatives(&[
                "the client disconnected",
                "the gateway abandoned the upstream exchange (for example a read timeout)",
                "the connection was reset",
                "the service shut down while streaming",
                "the body stream itself failed",
            ])
            .does_not_prove(&[
                "which peer ended the exchange",
                "that the service crashed",
            ])
            .confirm_with(&[
                "gateway telemetry for the same request (gateway.client.disconnected, gateway.body.error_class)",
            ])
            .build(),
        );
    }
}

/// R006: negative measured values are inconsistent evidence.
fn rule_negative_values(index: &Index<'_>, out: &mut Vec<Finding>) {
    for observation in &index.report.observations {
        if observation.kind != ObservationKind::Measurement
            || observation.availability != Availability::Measured
        {
            continue;
        }
        // Only a known unit says what the value measures, and every known unit
        // measures a quantity that cannot be negative.
        let quantity = match observation.unit {
            Some(Unit::Microseconds | Unit::Milliseconds | Unit::Seconds) => "duration",
            Some(Unit::Bytes) => "size",
            Some(Unit::Count) => "count",
            _ => continue,
        };
        let Some(value) = observation.value else {
            continue;
        };
        if value >= 0.0 || !value.is_finite() {
            continue;
        }
        out.push(
            FindingBuilder::new(
                "alloy.evidence.negative_measurement",
                "alloy.r006",
                3,
                "A measurement reported a negative value",
            )
            .scope(SourceScope::Unknown)
            .severity(Severity::Warning)
            .owner(Owner::Unknown)
            .confidence(Confidence::ConflictingEvidence)
            .cite(observation, &observation.name, format!("{value}"))
            .explanation(format!(
                "{} reported {value}, but a measured {quantity} cannot be negative. The value is not clamped to zero and is excluded from comparisons.",
                observation.name
            ))
            .does_not_prove(&[
                "why the producer reported a negative value",
                "whether other measurements from the same producer are accurate",
            ])
            .build(),
        );
    }
}

/// R004: telemetry is too incomplete to localize the delay.
fn rule_incomplete(index: &Index<'_>, out: &mut Vec<Finding>) {
    const RULE: &str = "alloy.r004";
    const VERSION: u32 = 4;
    let degraded: Vec<&Observation> = index
        .report
        .observations
        .iter()
        .filter(|o| {
            matches!(
                o.availability,
                Availability::NotSampled | Availability::Dropped | Availability::ExportPending
            )
        })
        .collect();
    let mut budget = MAX_DEGRADED_CITATIONS_PER_RUN;

    // Gateway requests with a measured backend exchange and no service child,
    // each with its time-to-headers and the degraded observations linked to it.
    let mut missing: BTreeMap<SpanKey<'_>, (&Observation, Vec<&Observation>)> = index
        .edge
        .values()
        .filter_map(|view| {
            let edge_span = view
                .key()
                .filter(|key| !index.services_by_parent.contains_key(key))?;
            let ttfb = view
                .named(catalog::EDGE_BACKEND_TIME_TO_HEADERS)
                .filter(|ttfb| ttfb.duration_ms().is_some())?;
            Some((edge_span, (ttfb, Vec::new())))
        })
        .collect();
    let requests = missing.len();

    // Each degraded observation belongs to the nearest gateway span in its
    // lineage within its own trace, which is walked once, so the cost is
    // linear in the report.
    let mut unlinked: Vec<&Observation> = Vec::new();
    // The trace of the only missing request, when exactly one is missing.
    let only_trace = match missing.keys().next() {
        Some(&(trace, _)) if requests == 1 => Some(trace),
        _ => None,
    };
    if requests > 0 {
        for observation in &degraded {
            let gateway = observation.span.as_ref().and_then(|span| {
                let trace = span.trace_id.as_str();
                let is_gateway = |id: &str| index.edge.contains_key(&(trace, id));
                index
                    .nearest_in_lineage(span, is_gateway)
                    .map(|id| (trace, id))
            });
            // With one missing request, evidence that links to no gateway span
            // can describe only that request, unless it is in another trace.
            let own_trace = observation.span.as_ref().map(|s| s.trace_id.as_str());
            let fits_only_request =
                only_trace.is_some() && (own_trace.is_none() || own_trace == only_trace);
            let cited = match gateway {
                // Evidence for a gateway request that has service telemetry
                // belongs to that request, not to this rule.
                Some(key) => missing.get_mut(&key).map(|(_, cited)| cited),
                None if fits_only_request => missing.values_mut().next().map(|(_, cited)| cited),
                None => Some(&mut unlinked),
            };
            if let Some(cited) = cited {
                cited.push(*observation);
            }
        }
    }

    for (ttfb, cited) in missing.values() {
        let builder = FindingBuilder::new(
            "alloy.telemetry.service_span_missing",
            RULE,
            VERSION,
            "No service telemetry is linked to this gateway request",
        )
        .scope(SourceScope::Unknown)
        .severity(Severity::Info)
        .owner(Owner::Unknown)
        .confidence(Confidence::Unknown)
        .cite(ttfb, "gateway.latency.backend_ttfb_ms", ttfb.duration_ms().map(ms).unwrap_or_default())
        .explanation(
            "The gateway recorded a backend exchange, but no service span has the gateway span, or one of its backend attempt spans, as its parent. A service span under an attempt span the gateway did not export cannot be linked either. The delay cannot be localized inside the service.".into(),
        )
        .alternatives(&[
            "the service is not instrumented or does not export traces",
            "the service did not sample or has not yet exported the span",
            "the service's trust policy re-rooted the trace",
            "a different service or intermediary answered",
            "the gateway's attempt span was not exported (for example, its export buffer was full)",
        ])
        .does_not_prove(&[
            "that the service was never reached",
            "packet loss or any other network fault",
        ])
        .missing(&["alloy.server span whose parent is the gateway span"]);
        out.push(builder.cite_degraded(cited, &mut budget).build());
    }

    // Evidence that links to no missing request (several are missing, or it
    // is in another trace) is cited once here rather than dropped or copied
    // into every request.
    if !unlinked.is_empty() {
        let requests_have = if requests == 1 {
            "One gateway request has".to_owned()
        } else {
            format!("{requests} gateway requests have")
        };
        let explanation = format!(
            "{requests_have} no linked service span. The unsampled, dropped, or unexported \
             observations cited here link to no gateway span in their trace, so they cannot be \
             attributed to a request."
        );
        let builder = FindingBuilder::new(
            "alloy.telemetry.degraded_evidence_unlinked",
            RULE,
            VERSION,
            "Degraded telemetry is not linked to a gateway request",
        )
        .scope(SourceScope::Unknown)
        .severity(Severity::Info)
        .owner(Owner::Unknown)
        .confidence(Confidence::Unknown)
        .explanation(explanation)
        .alternatives(&[
            "the observations carry no span",
            "the service's trust policy re-rooted the trace",
            "the observations describe a request that is not in this report",
        ])
        .does_not_prove(&[
            "which gateway request the observations describe",
            "that the service was never reached",
            "packet loss or any other network fault",
        ])
        .missing(&["a span linking each degraded observation to its gateway span"]);
        out.push(builder.cite_degraded(&unlinked, &mut budget).build());
    }

    let has_measurement = index
        .report
        .observations
        .iter()
        .any(|o| o.duration_ms().is_some());
    if !has_measurement {
        let builder = FindingBuilder::new(
            "alloy.telemetry.insufficient",
            RULE,
            VERSION,
            "Telemetry is insufficient to localize any delay",
        )
        .scope(SourceScope::Unknown)
        .severity(Severity::Info)
        .owner(Owner::Unknown)
        .confidence(Confidence::Unknown)
        .explanation(
            "The report has no usable measured durations, so no timing conclusion is possible."
                .into(),
        )
        .does_not_prove(&["that any component was slow or fast"])
        .missing(&["gateway backend timing", "service time-to-headers"]);
        out.push(builder.cite_degraded(&degraded, &mut budget).build());
    } else if index.edge.is_empty() && !index.service.is_empty() {
        out.push(
            FindingBuilder::new(
                "alloy.telemetry.gateway_evidence_missing",
                RULE,
                VERSION,
                "No gateway telemetry is present",
            )
            .scope(SourceScope::Unknown)
            .severity(Severity::Info)
            .owner(Owner::Unknown)
            .confidence(Confidence::Unknown)
            .explanation(
                "Only service telemetry is present. Time spent before the request reached the service, or after it left, cannot be localized.".into(),
            )
            .does_not_prove(&["that the gateway or network added no latency"])
            .missing(&["gateway span for the same trace"])
            .remediation(
                "Export gateway spans for the same trace (Ferrum Edge otel_tracing plugin) and include them in the report.",
                Owner::GatewayOperator,
            )
            .build(),
        );
    }
}

#[cfg(test)]
#[allow(clippy::panic, clippy::unwrap_used)]
mod tests {
    use super::{Index, SpanKey, Thresholds, analyze};
    use crate::model::DiagnosticReport;

    fn report_with_spans(service_count: usize, operation_count: usize) -> DiagnosticReport {
        let mut report: DiagnosticReport = serde_json::from_str(include_str!(
            "../../../contracts/fixtures/reports/db-operation-dominates.json"
        ))
        .unwrap();
        let service = report.observations[0].clone();
        let operation = report.observations[1].clone();
        report.observations.clear();

        for number in 0..service_count {
            let mut observation = service.clone();
            observation.id = format!("service-{number}");
            let span = observation.span.as_mut().unwrap();
            span.span_id = format!("{:016x}", number + 1);
            span.parent_span_id = None;
            report.observations.push(observation);
        }
        for number in 0..operation_count {
            let mut observation = operation.clone();
            observation.id = format!("operation-{number}");
            let span = observation.span.as_mut().unwrap();
            span.span_id = format!("{:016x}", number + service_count + 1);
            span.parent_span_id = Some(span.span_id.clone());
            report.observations.push(observation);
        }
        report
    }

    #[test]
    fn indexed_services_match_the_previous_scan_on_fixtures() {
        for fixture in [
            "db-operation-after-headers.json",
            "db-operation-dominates.json",
            "edge-rejected-before-upstream.json",
            "forged-verified-claim.json",
            "gateway-error-token.json",
            "service-exceeds-gateway.json",
            "service-span-missing.json",
            "unattributed-interval.json",
        ] {
            let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../contracts/fixtures/reports")
                .join(fixture);
            let bytes = std::fs::read(fixture_path).unwrap();
            let report: DiagnosticReport = serde_json::from_slice(&bytes).unwrap();
            let index = Index::build(&report);

            for edge in index.edge.values() {
                let Some(edge_span) = edge.span else {
                    continue;
                };
                let indexed = index
                    .services_under(edge_span)
                    .into_iter()
                    .map(|view| view.observations[0].id.as_str())
                    .collect::<Vec<_>>();
                let previous_scan = index
                    .service
                    .values()
                    .filter(|view| {
                        view.span.is_some_and(|service_span| {
                            service_span.trace_id == edge_span.trace_id
                                && service_span.parent_span_id.as_deref()
                                    == Some(edge_span.span_id.as_str())
                        })
                    })
                    .map(|view| view.observations[0].id.as_str())
                    .collect::<Vec<_>>();

                assert_eq!(indexed, previous_scan, "fixture {fixture}");
            }
        }
    }

    #[test]
    fn indexed_services_match_the_previous_scan_on_synthetic_span_graphs() {
        let mut report = report_with_spans(4, 0);
        let service_spans = [
            ("trace-one", "repeated-service", "shared-edge"),
            ("trace-two", "repeated-service", "shared-edge"),
            ("trace-one", "self-service", "self-service"),
            ("trace-three", "cross-trace-child", "shared-edge"),
        ];
        for (observation, (trace_id, span_id, parent_span_id)) in
            report.observations.iter_mut().zip(service_spans)
        {
            let span = observation.span.as_mut().unwrap();
            span.trace_id = trace_id.to_owned();
            span.span_id = span_id.to_owned();
            span.parent_span_id = Some(parent_span_id.to_owned());
        }

        let mut edge_report: DiagnosticReport = serde_json::from_str(include_str!(
            "../../../contracts/fixtures/reports/edge-rejected-before-upstream.json"
        ))
        .unwrap();
        let edge_template = edge_report.observations.remove(0);
        for (number, (trace_id, span_id)) in [
            ("trace-one", "shared-edge"),
            ("trace-two", "shared-edge"),
            ("trace-one", "self-service"),
            ("trace-three", "unrelated-edge"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut edge = edge_template.clone();
            edge.id = format!("edge-{number}");
            let span = edge.span.as_mut().unwrap();
            span.trace_id = trace_id.to_owned();
            span.span_id = span_id.to_owned();
            span.parent_span_id = None;
            report.observations.push(edge);
        }

        let index = Index::build(&report);
        for edge in index.edge.values() {
            let Some(edge_span) = edge.span else {
                continue;
            };
            let indexed = index
                .services_under(edge_span)
                .into_iter()
                .map(|view| view.observations[0].id.as_str())
                .collect::<Vec<_>>();
            let previous_scan = index
                .service
                .values()
                .filter(|view| {
                    view.span.is_some_and(|service_span| {
                        service_span.trace_id == edge_span.trace_id
                            && service_span.parent_span_id.as_deref()
                                == Some(edge_span.span_id.as_str())
                    })
                })
                .map(|view| view.observations[0].id.as_str())
                .collect::<Vec<_>>();

            assert_eq!(indexed, previous_scan);
        }
    }

    #[test]
    fn service_parent_lookups_are_bounded_at_raised_maximum_cardinality() {
        use crate::parse::{Limits, check_report};

        const EDGE_COUNT: usize = 5_000;

        let mut report = report_with_spans(EDGE_COUNT, 0);
        let mut edge_report: DiagnosticReport = serde_json::from_str(include_str!(
            "../../../contracts/fixtures/reports/edge-rejected-before-upstream.json"
        ))
        .unwrap();
        let edge_template = edge_report.observations.remove(0);
        for number in 0..EDGE_COUNT {
            let edge_span_id = format!("{:016x}", number + EDGE_COUNT + 1);
            let edge_trace_id = report.observations[number]
                .span
                .as_ref()
                .unwrap()
                .trace_id
                .clone();
            report.observations[number]
                .span
                .as_mut()
                .unwrap()
                .parent_span_id = Some(edge_span_id.clone());

            let mut edge = edge_template.clone();
            edge.id = format!("edge-{number}");
            let span = edge.span.as_mut().unwrap();
            span.trace_id = edge_trace_id;
            span.span_id = edge_span_id;
            span.parent_span_id = None;
            report.observations.push(edge);
        }
        let limits = Limits {
            max_bytes: 16 * 1024 * 1024,
            max_observations: EDGE_COUNT * 2,
            ..Limits::default()
        };
        check_report(&report, &limits).unwrap();

        let index = Index::build(&report);
        let mut parent_lookups = 0;
        let linked_services = index
            .edge
            .values()
            .filter_map(|view| view.span)
            .map(|span| {
                index
                    .services_by_parent
                    .get(&(span.trace_id.as_str(), span.span_id.as_str()))
                    .into_iter()
                    .flatten()
                    .inspect(|_| parent_lookups += 1)
                    .filter_map(|key| index.service.get(key))
                    .count()
            })
            .sum::<usize>();

        assert_eq!(report.observations.len(), limits.max_observations);
        assert_eq!(linked_services, EDGE_COUNT);
        assert_eq!(parent_lookups, EDGE_COUNT);
    }

    #[test]
    fn multiple_service_attempts_cite_every_observation_at_raised_limit() {
        use crate::parse::{Limits, check_report};

        const MAX_OBSERVATIONS: usize = 10_000;
        const SERVICE_COUNT: usize = MAX_OBSERVATIONS - 1;

        let mut report = report_with_spans(SERVICE_COUNT, 0);
        let edge_span_id = "ffffffffffffffff";
        for service in &mut report.observations {
            service.span.as_mut().unwrap().parent_span_id = Some(edge_span_id.to_owned());
        }
        let service_trace_id = report.observations[0]
            .span
            .as_ref()
            .unwrap()
            .trace_id
            .clone();

        let mut edge_report: DiagnosticReport = serde_json::from_str(include_str!(
            "../../../contracts/fixtures/reports/unattributed-interval.json"
        ))
        .unwrap();
        let mut edge = edge_report.observations.remove(0);
        let edge_span = edge.span.as_mut().unwrap();
        edge_span.trace_id = service_trace_id;
        edge_span.span_id = edge_span_id.to_owned();
        let edge_id = edge.id.clone();
        report.observations.push(edge);

        let limits = Limits {
            max_bytes: 16 * 1024 * 1024,
            max_observations: MAX_OBSERVATIONS,
            ..Limits::default()
        };
        check_report(&report, &limits).unwrap();

        let findings = analyze(&report, &Thresholds::default())
            .into_iter()
            .filter(|finding| {
                finding.rule_id == "alloy.r003"
                    && finding.code == "alloy.gateway.multiple_service_attempts"
            })
            .collect::<Vec<_>>();

        assert_eq!(findings.len(), 1);
        let citations = &findings[0].supporting_observations;
        assert_eq!(citations.len(), SERVICE_COUNT + 1);
        assert!(citations.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(citations.contains(&edge_id));
    }

    #[test]
    fn operation_ancestry_work_is_linear_for_unrelated_self_parented_spans() {
        const SERVICE_COUNT: usize = 2_500;
        const OPERATION_COUNT: usize = 2_500;

        let report = report_with_spans(SERVICE_COUNT, OPERATION_COUNT);
        assert_eq!(report.observations.len(), 5_000);
        let index = Index::build(&report);
        let mut parent_lookups = 0;
        let candidates = index.operations_by_service_ancestor(|| parent_lookups += 1);

        assert!(candidates.is_empty());
        assert_eq!(parent_lookups, OPERATION_COUNT);
        assert!(parent_lookups <= OPERATION_COUNT * 64);
    }

    #[test]
    fn operation_ancestry_stops_after_64_parent_hops() {
        let mut report = report_with_spans(66, 1);
        for number in 1..66 {
            let parent_id = report.observations[number - 1]
                .span
                .as_ref()
                .unwrap()
                .span_id
                .clone();
            report.observations[number]
                .span
                .as_mut()
                .unwrap()
                .parent_span_id = Some(parent_id);
        }
        let last_service_id = report.observations[65]
            .span
            .as_ref()
            .unwrap()
            .span_id
            .clone();
        report.observations[66]
            .span
            .as_mut()
            .unwrap()
            .parent_span_id = Some(last_service_id);

        let index = Index::build(&report);
        let mut parent_lookups = 0;
        let candidates = index.operations_by_service_ancestor(|| parent_lookups += 1);

        assert_eq!(parent_lookups, 64);
        assert_eq!(candidates.values().map(Vec::len).sum::<usize>(), 64);
    }

    #[test]
    fn operation_ancestry_preserves_valid_service_descendants() {
        let mut report = report_with_spans(1, 1);
        let service_span = report.observations[0]
            .span
            .as_ref()
            .unwrap()
            .span_id
            .clone();
        let trace_id = report.observations[0]
            .span
            .as_ref()
            .unwrap()
            .trace_id
            .clone();
        let operation_span = report.observations[1].span.as_mut().unwrap();
        operation_span.parent_span_id = Some(service_span.clone());
        let index = Index::build(&report);
        let candidates = index.operations_by_service_ancestor(|| {});
        let service_key: SpanKey<'_> = (&trace_id, &service_span);

        assert_eq!(candidates.get(&service_key).map(Vec::len), Some(1));
    }

    #[test]
    fn operation_ancestry_stops_before_repeating_a_two_node_cycle() {
        let mut report = report_with_spans(1, 1);
        let trace_id = report.observations[0]
            .span
            .as_ref()
            .unwrap()
            .trace_id
            .clone();
        let cycle_a = "cycle-a";
        let cycle_b = "cycle-b";
        report.observations[0].span.as_mut().unwrap().span_id = cycle_b.to_owned();
        report.observations[0].span.as_mut().unwrap().parent_span_id = Some(cycle_a.to_owned());
        report.observations[1].span.as_mut().unwrap().parent_span_id = Some(cycle_a.to_owned());
        let mut intermediate = report.observations[1].clone();
        intermediate.id = "cycle-a-link".into();
        intermediate.name = "unrelated.alloy.span".into();
        let intermediate_span = intermediate.span.as_mut().unwrap();
        intermediate_span.span_id = cycle_a.to_owned();
        intermediate_span.parent_span_id = Some(cycle_b.to_owned());
        report.observations.push(intermediate);

        let index = Index::build(&report);
        let mut parent_lookups = 0;
        let candidates = index.operations_by_service_ancestor(|| parent_lookups += 1);
        let service_key: SpanKey<'_> = (&trace_id, cycle_b);

        assert_eq!(candidates.get(&service_key).map(Vec::len), Some(1));
        assert_eq!(parent_lookups, 3);
    }

    #[test]
    fn self_parented_service_is_returned_once() {
        let mut report = report_with_spans(1, 1);
        let service_span = report.observations[0]
            .span
            .as_ref()
            .unwrap()
            .span_id
            .clone();
        let trace_id = report.observations[0]
            .span
            .as_ref()
            .unwrap()
            .trace_id
            .clone();
        report.observations[0].span.as_mut().unwrap().parent_span_id = Some(service_span.clone());
        report.observations[1].span.as_mut().unwrap().parent_span_id = Some(service_span.clone());

        let index = Index::build(&report);
        let candidates = index.operations_by_service_ancestor(|| {});
        let service_key: SpanKey<'_> = (&trace_id, &service_span);

        assert_eq!(candidates.get(&service_key).map(Vec::len), Some(1));
    }

    #[test]
    fn operation_ancestry_follows_a_multi_hop_alloy_descendant() {
        let mut report = report_with_spans(1, 1);
        let service_span = report.observations[0]
            .span
            .as_ref()
            .unwrap()
            .span_id
            .clone();
        let trace_id = report.observations[0]
            .span
            .as_ref()
            .unwrap()
            .trace_id
            .clone();
        let intermediate_id = "intermediate-alloy-span";
        let operation_span = report.observations[1].span.as_mut().unwrap();
        operation_span.parent_span_id = Some(intermediate_id.to_owned());
        let mut intermediate = report.observations[1].clone();
        intermediate.id = "intermediate-observation".into();
        intermediate.name = "unrelated.alloy.span".into();
        let intermediate_span = intermediate.span.as_mut().unwrap();
        intermediate_span.span_id = intermediate_id.to_owned();
        intermediate_span.parent_span_id = Some(service_span.clone());
        report.observations.push(intermediate);

        let index = Index::build(&report);
        let candidates = index.operations_by_service_ancestor(|| {});
        let service_key: SpanKey<'_> = (&trace_id, &service_span);

        assert_eq!(candidates.get(&service_key).map(Vec::len), Some(1));
    }

    #[test]
    fn operation_under_nested_services_is_indexed_for_each_service() {
        let mut report = report_with_spans(2, 1);
        let outer_span = report.observations[0]
            .span
            .as_ref()
            .unwrap()
            .span_id
            .clone();
        let inner_span = report.observations[1]
            .span
            .as_mut()
            .unwrap()
            .span_id
            .clone();
        let trace_id = report.observations[0]
            .span
            .as_ref()
            .unwrap()
            .trace_id
            .clone();
        report.observations[1].span.as_mut().unwrap().parent_span_id = Some(outer_span.clone());
        report.observations[2].span.as_mut().unwrap().parent_span_id = Some(inner_span.clone());

        let index = Index::build(&report);
        let candidates = index.operations_by_service_ancestor(|| {});
        let outer_key: SpanKey<'_> = (&trace_id, &outer_span);
        let inner_key: SpanKey<'_> = (&trace_id, &inner_span);

        assert_eq!(candidates.get(&outer_key).map(Vec::len), Some(1));
        assert_eq!(candidates.get(&inner_key).map(Vec::len), Some(1));
    }

    #[test]
    fn multi_hop_ancestry_keeps_r002_analysis_findings_unchanged() {
        let mut direct = report_with_spans(1, 1);
        let service_span = direct.observations[0]
            .span
            .as_ref()
            .unwrap()
            .span_id
            .clone();
        direct.observations[1].span.as_mut().unwrap().parent_span_id = Some(service_span.clone());
        let mut indirect = direct.clone();
        let intermediate_id = "intermediate-alloy-span";
        indirect.observations[1]
            .span
            .as_mut()
            .unwrap()
            .parent_span_id = Some(intermediate_id.to_owned());
        let mut intermediate = indirect.observations[1].clone();
        intermediate.id = "intermediate-observation".into();
        intermediate.name = "unrelated.alloy.span".into();
        let intermediate_span = intermediate.span.as_mut().unwrap();
        intermediate_span.span_id = intermediate_id.to_owned();
        intermediate_span.parent_span_id = Some(service_span);
        indirect.observations.push(intermediate);

        let r002 = |report: &DiagnosticReport| {
            analyze(report, &Thresholds::default())
                .into_iter()
                .filter(|finding| finding.rule_id == "alloy.r002")
                .map(|finding| {
                    (
                        finding.code,
                        finding.supporting_observations,
                        finding.confidence,
                    )
                })
                .collect::<Vec<_>>()
        };

        assert_eq!(r002(&direct), r002(&indirect));
        assert_eq!(r002(&direct).len(), 1);
    }
}
