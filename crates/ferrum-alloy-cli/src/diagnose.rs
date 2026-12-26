//! `ferrum-alloy diagnose`: explains supplied evidence.
//!
//! Deterministic rules only, and no external AI service. The only network
//! access is `--url` (a service report) and `--edge-admin-url` (one G01
//! record). Reports are always read untrusted: a file with `parse_offline`,
//! a `--url` response with `parse_fetched`, which differ only in the
//! provenance note and the verification warning. Only an admin
//! record bound to a separate explicit client observation can authenticate
//! a gateway record finding (ADR 0009).
//!
//! An OTLP export is held to the same report limits, with or without
//! `--write-report`: rules only ever run on reports the parser accepts, so
//! a trace the parser would refuse fails instead of being analyzed.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Args;
use ferrum_alloy_diagnostics::edge_record;
use ferrum_alloy_diagnostics::model::{
    Collection, CollectionMethod, DiagnosticReport, Producer, ProducerKind, Verification,
};
use ferrum_alloy_diagnostics::otlp::{self, ImportLimits};
use ferrum_alloy_diagnostics::parse::{
    FETCHED_LIVE_EXPORT_NOTE, Limits, OFFLINE_LIVE_EXPORT_NOTE, parse_fetched, parse_offline,
};
use ferrum_alloy_diagnostics::render::render_text;
use ferrum_alloy_diagnostics::rules::{Thresholds, analyze};

use crate::Format;
use crate::edge_lookup::CredentialRedactor;
use crate::error::CliError;
use crate::input::{invalid, read_regular_file_bounded};
use crate::output::{one_line, printable, shown};

/// Arguments for `diagnose`.
#[derive(Debug, Args)]
#[command(group = clap::ArgGroup::new("source").args(["input", "otlp", "url"]))]
#[command(group = clap::ArgGroup::new("evidence").required(true).multiple(true).args(["input", "otlp", "url", "edge_observation"]))]
pub(crate) struct DiagnoseArgs {
    /// A `ferrum.diagnostic_report` v1 JSON file.
    #[arg(long)]
    input: Option<PathBuf>,
    /// An OTLP/JSON trace export (OpenTelemetry Collector `file` exporter).
    #[arg(long)]
    otlp: Option<PathBuf>,
    /// Trace to analyze in an OTLP export with several traces.
    #[arg(long, requires = "otlp")]
    trace_id: Option<String>,
    /// List the traces in an OTLP export and exit.
    #[arg(long, requires = "otlp")]
    list_traces: bool,
    /// Fetch the live report of one request from a running service: the base
    /// URL of its management listener, for example `http://127.0.0.1:9090`.
    /// The credential comes from `FERRUM_ALLOY_DIAGNOSTICS_TOKEN` or
    /// `--token-file`, never from an argument.
    #[arg(long, requires = "request_id")]
    url: Option<String>,
    /// The request id to fetch with `--url`.
    #[arg(long, requires = "url")]
    request_id: Option<String>,
    /// A file holding the credential for `--url`, instead of
    /// `FERRUM_ALLOY_DIAGNOSTICS_TOKEN`.
    #[arg(long, requires = "url")]
    token_file: Option<PathBuf>,
    /// Edge admin base URL for an authenticated G01 lookup. Uses only
    /// FERRUM_ALLOY_EDGE_DIAGNOSTICS_TOKEN (diagnostics:read plus ns).
    #[arg(long, requires = "edge_observation", conflicts_with = "list_traces")]
    edge_admin_url: Option<String>,
    /// Explicit trusted client capture JSON, separate from any service report:
    /// reference, namespace, status, gateway_error (null if absent), protocol,
    /// request_started_at and response_received_at (RFC 3339, at most 300s apart).
    #[arg(long, requires = "edge_admin_url")]
    edge_observation: Option<PathBuf>,
    /// Whole-request timeout in milliseconds (1 to 120000). Edge lookups
    /// additionally cap it at 5000 and connection setup at 2000.
    #[arg(long, default_value_t = 10_000)]
    timeout_ms: u64,
    /// Write the assembled report (with findings) to this file, pretty-printed,
    /// or compact when only compact JSON fits the report size limit. Nothing
    /// is written when `diagnose --input` would reject it.
    #[arg(long)]
    write_report: Option<PathBuf>,
    /// Output format.
    #[arg(long, value_enum, default_value_t)]
    format: Format,
}

/// Reads the file given for `option`.
fn read(option: &str, path: &Path, max: usize) -> Result<Vec<u8>, CliError> {
    let max = u64::try_from(max).unwrap_or(u64::MAX);
    read_regular_file_bounded(path, max).map_err(|e| invalid(path, e).option(option))
}

/// Keeps a saved fetched report within the room the offline note needed.
/// The fetched note is no longer than the offline note, but redaction
/// replaces each occurrence of a credential with a ten-byte marker, so a
/// short credential that occurs in the fetched note more often than in the
/// offline note would make the saved copy longer than it was when fetched
/// reports carried the offline note, and a report near the byte limit could
/// no longer be saved. In that case the saved copy leaves out the note that
/// this run's `--url` parse appended, at `index` (printed output keeps it);
/// rereading the file adds the offline note. Notes the report already
/// carried are never removed.
fn fit_fetched_note(
    report: &mut serde_json::Value,
    index: Option<usize>,
    redactor: &CredentialRedactor,
) {
    let Some(index) = index else { return };
    if redactor.redact(FETCHED_LIVE_EXPORT_NOTE).len()
        <= redactor.redact(OFFLINE_LIVE_EXPORT_NOTE).len()
    {
        return;
    }
    if let Some(notes) = report
        .pointer_mut("/collection/notes")
        .and_then(serde_json::Value::as_array_mut)
        && notes
            .get(index)
            .is_some_and(|note| note == FETCHED_LIVE_EXPORT_NOTE)
    {
        notes.remove(index);
    }
}

/// The bytes `--write-report` writes: pretty-printed JSON, or compact JSON
/// when the pretty form would not fit within `limits.max_bytes`.
fn report_bytes(report: &impl serde::Serialize, limits: &Limits) -> Result<Vec<u8>, CliError> {
    let encode = |e: serde_json::Error| CliError::Io(e.to_string());
    let mut json = serde_json::to_vec_pretty(report).map_err(encode)?;
    if json.len() >= limits.max_bytes {
        json = serde_json::to_vec(report).map_err(encode)?;
    }
    json.push(b'\n');
    Ok(json)
}

/// This command as the collector of the reports it assembles.
fn cli_collector() -> Producer {
    let mut collector = Producer::new(ProducerKind::Collector, "ferrum-alloy-cli");
    collector.version = Some(env!("CARGO_PKG_VERSION").into());
    collector
}

/// Runs `diagnose`.
pub(crate) fn run(args: DiagnoseArgs) -> Result<ExitCode, CliError> {
    let mut redactor = CredentialRedactor::from_env();
    // Resolve the service credential before any fetch or output so the
    // redactor covers it, including when it comes from `--token-file`.
    let (service_token, warning) = if args.url.is_some() {
        match crate::live::token(args.token_file.as_deref()) {
            Ok(found) => found,
            Err(error) => return Err(redactor.redact_error(error)),
        }
    } else {
        (None, None)
    };
    if let Some(token) = &service_token {
        redactor.add_credential(token);
    }
    // The warning names the credential file's path, so it is printed only
    // once the credential it holds can be redacted from it.
    if let Some(warning) = warning {
        let message = redactor.redact_with_fallback(&warning.with_path, &warning.without_path);
        if !message.is_empty() {
            crate::eprint(&format!("warning: {}\n", one_line(&message)));
        }
    }
    run_redacted(args, &redactor, service_token).map_err(|error| redactor.redact_error(error))
}

fn run_redacted(
    args: DiagnoseArgs,
    redactor: &CredentialRedactor,
    service_token: Option<String>,
) -> Result<ExitCode, CliError> {
    let limits = Limits::default();
    if !(1..=120_000).contains(&args.timeout_ms) {
        return Err(CliError::Invalid(
            "--timeout-ms must be within 1..=120000".into(),
        ));
    }
    let observation = args
        .edge_observation
        .as_deref()
        .map(|path| {
            let bytes = read("--edge-observation", path, edge_record::MAX_RECORD_BYTES)?;
            edge_record::parse_observation(&bytes).map_err(|e| CliError::Invalid(e.to_string()))
        })
        .transpose()?;
    // The index of the note this run's `--url` parse appended, if any.
    let (mut report, warnings, claimed, fetched_note) = if let Some(path) = &args.input {
        let bytes = read("--input", path, limits.max_bytes)?;
        let parsed = parse_offline(&bytes, &limits).map_err(|e| {
            CliError::Invalid(format!("{}: {e}", shown(path)))
                .because(e)
                .option("--input")
        })?;
        (
            parsed.report,
            parsed.warnings,
            Some(parsed.claimed_verification),
            None,
        )
    } else if let Some(path) = &args.otlp {
        let import_limits = ImportLimits::default();
        let bytes = read("--otlp", path, import_limits.max_bytes)?;
        let text = String::from_utf8(bytes).map_err(|_| {
            CliError::Invalid(format!("{} is not UTF-8", shown(path)))
                .because("not UTF-8")
                .option("--otlp")
        })?;
        if args.list_traces {
            let ids = otlp::trace_ids(&text, &import_limits)
                .map_err(|e| CliError::Invalid(e.to_string()))?;
            let out = match args.format {
                Format::Json => {
                    let mut value = serde_json::json!({ "trace_ids": ids });
                    redactor.redact_json(&mut value);
                    format!("{value:#}\n")
                }
                Format::Human => ids
                    .iter()
                    .map(|id| format!("{}\n", redactor.redact(id)))
                    .collect(),
            };
            crate::print(&out)?;
            return Ok(ExitCode::SUCCESS);
        }
        let collector = cli_collector();
        // Strict even without --write-report; see the module documentation.
        let report = otlp::import(&text, args.trace_id.as_deref(), collector, &import_limits)
            .map_err(|e| {
                let error = CliError::Invalid(e.to_string());
                match e {
                    otlp::ImportError::NoSpans(Some(_)) => error
                        .because("no spans found for this trace")
                        .option("--trace-id"),
                    _ => error,
                }
            })?;
        (report, Vec::new(), None, None)
    } else if let Some(base) = &args.url {
        let Some(request_id) = args.request_id.as_deref() else {
            return Err(CliError::Invalid("--url requires --request-id".into()));
        };
        let token = &service_token;
        let url = crate::live::report_url(base, request_id, token.is_some())?;
        let timeout = Duration::from_millis(args.timeout_ms);
        let bytes = crate::live::fetch(url, token.as_deref(), timeout, limits.max_bytes)?;
        let parsed = parse_fetched(&bytes, &limits)
            .map_err(|e| CliError::Invalid(format!("the live report: {e}")))?;
        // `parse_fetched` appends the note last, for `live_export` only.
        let collection = &parsed.report.collection;
        let fetched_note = (collection.method == CollectionMethod::LiveExport)
            .then(|| collection.notes.len().checked_sub(1))
            .flatten();
        (
            parsed.report,
            parsed.warnings,
            Some(parsed.claimed_verification),
            fetched_note,
        )
    } else if observation.is_some() {
        let report = DiagnosticReport::new(Collection::new(
            cli_collector(),
            CollectionMethod::OfflineImport,
            Verification::Unverified,
        ));
        (report, Vec::new(), None, None)
    } else {
        return Err(CliError::Invalid("pass --input, --otlp, or --url".into()));
    };

    let lookup = match (args.edge_admin_url.as_deref(), observation.as_ref()) {
        (Some(base), Some(observation)) => Some(crate::edge_lookup::fetch(
            base,
            observation,
            Duration::from_millis(args.timeout_ms),
        )?),
        _ => None,
    };
    let mut findings = analyze(&report, &Thresholds::default());
    if let Some(lookup) = &lookup {
        findings.push(lookup.finding());
        ferrum_alloy_diagnostics::rules::sort_findings(&mut findings);
    }
    report.findings = findings;
    if let Some(path) = &args.write_report {
        let json = if redactor.is_empty() {
            report_bytes(&report, &limits)?
        } else {
            let mut value =
                serde_json::to_value(&report).map_err(|e| CliError::Io(e.to_string()))?;
            fit_fetched_note(&mut value, fetched_note, redactor);
            redactor.redact_json(&mut value);
            report_bytes(&value, &limits)?
        };
        // Findings and pretty printing add bytes after the report was
        // checked: never write a file that `diagnose --input` would reject.
        if let Err(e) = parse_offline(&json, &limits) {
            let reason = format!("`diagnose --input` would reject the report: {e}");
            return Err(
                CliError::Invalid(format!("not writing {}: {reason}", shown(path)))
                    .because(format!("not writing: {reason}"))
                    .option("--write-report"),
            );
        }
        crate::fsout::write_atomically(path, &json, crate::fsout::NewFileMode::Private)
            .map_err(|error| error.option("--write-report"))?;
    }
    match args.format {
        Format::Human => {
            let text = render_text(&report, &report.findings, &warnings);
            let text = redactor.redact(&text);
            crate::print(&printable(&text))?;
        }
        Format::Json => {
            let mut value = serde_json::json!({
                "claimed_verification": claimed.map(|v| v.as_str().to_owned()),
                "warnings": warnings.iter().map(|w| serde_json::json!({ "path": w.path, "message": w.message })).collect::<Vec<_>>(),
                "report": report,
            });
            redactor.redact_json(&mut value);
            crate::print(&format!("{value:#}\n"))?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use ferrum_alloy_diagnostics::model::{Collection, CollectionMethod, Verification};

    use super::*;

    #[test]
    fn a_saved_fetched_report_never_needs_more_room_than_the_offline_note() {
        let report = |note: &str| serde_json::json!({ "collection": { "notes": ["kept", note] } });
        let saved_len = |value: &serde_json::Value, redactor: &CredentialRedactor| {
            let mut value = value.clone();
            fit_fetched_note(&mut value, Some(1), redactor);
            redactor.redact_json(&mut value);
            serde_json::to_vec(&value).unwrap().len()
        };
        for credential in [
            "fetched",
            "service",
            "the",
            "e",
            "offline",
            "file",
            "read from an offline file",
            "the live-export claim was not verified",
            "fetched from the service; the li",
            "a-long-unrelated-service-credential",
        ] {
            let redactor = CredentialRedactor::new(credential);
            let fetched = saved_len(&report(FETCHED_LIVE_EXPORT_NOTE), &redactor);
            let offline = saved_len(&report(OFFLINE_LIVE_EXPORT_NOTE), &redactor);
            assert!(fetched <= offline, "{credential}: {fetched} > {offline}");
        }
        // The note stays when redaction does not lengthen it past the
        // offline note, and is dropped (only it) when it would.
        let mut value = report(FETCHED_LIVE_EXPORT_NOTE);
        fit_fetched_note(&mut value, Some(1), &CredentialRedactor::new("unrelated"));
        assert_eq!(value["collection"]["notes"][1], FETCHED_LIVE_EXPORT_NOTE);
        // A matching note the report already carried (not appended by this
        // run's `--url` parse, or at another index) is kept.
        let fetched = CredentialRedactor::new("fetched");
        fit_fetched_note(&mut value, None, &fetched);
        fit_fetched_note(&mut value, Some(0), &fetched);
        assert_eq!(value["collection"]["notes"][1], FETCHED_LIVE_EXPORT_NOTE);
        fit_fetched_note(&mut value, Some(1), &fetched);
        assert_eq!(value["collection"]["notes"], serde_json::json!(["kept"]));
    }

    #[test]
    fn written_reports_fall_back_to_compact_json_to_fit_the_limit() {
        let mut collection = Collection::new(
            Producer::new(ProducerKind::Collector, "ferrum-alloy-cli"),
            CollectionMethod::OtlpFileImport,
            Verification::Unverified,
        );
        collection.notes = vec!["compact when pretty does not fit".into()];
        let report = DiagnosticReport::new(collection);
        let pretty = serde_json::to_vec_pretty(&report).unwrap();
        let compact = serde_json::to_vec(&report).unwrap();
        assert!(compact.len() < pretty.len());
        // The pretty form plus its newline fits exactly, then by one byte less.
        for (max_bytes, form) in [(pretty.len() + 1, &pretty), (pretty.len(), &compact)] {
            let mut limits = Limits::default();
            limits.max_bytes = max_bytes;
            let mut expected = form.clone();
            expected.push(b'\n');
            assert_eq!(report_bytes(&report, &limits).unwrap(), expected);
        }
    }
}
