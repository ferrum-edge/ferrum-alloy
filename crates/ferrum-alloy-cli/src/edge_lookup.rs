//! Authenticated Edge G01 lookup. No deserialized report or record can
//! construct [`AuthenticatedLookup`]; only a successful GET on the validated
//! admin channel does so. ADR 0009 defines the limited claim it supports.

use std::io::Read as _;
use std::time::Duration;

use ferrum_alloy_diagnostics::edge_record::{self, BoundRecord, ClientObservation};
use ferrum_alloy_diagnostics::model::{Confidence, Finding};
use reqwest::Url;
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderValue};

use crate::error::CliError;
use crate::output::one_line;

const TOKEN_ENV: &str = ferrum_alloy::config::EDGE_DIAGNOSTICS_TOKEN_ENV;
const SERVICE_TOKEN_ENV: &str = ferrum_alloy::config::DIAGNOSTICS_TOKEN_ENV;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(5);

/// Private authority: never serialized or populated from input flags.
pub(crate) struct AuthenticatedLookup {
    record: BoundRecord,
}

impl AuthenticatedLookup {
    pub(crate) fn finding(&self) -> Finding {
        let mut finding = self.record.finding();
        finding
            .missing_evidence
            .retain(|v| v != "authenticated admin lookup");
        finding.confirm_with.clear();
        finding
            .does_not_prove
            .retain(|v| v != "The record alone does not authenticate its producer or transport.");
        finding.explanation.push_str(
            " This invocation fetched it from the explicitly selected admin listener over verified TLS or direct literal-loopback HTTP. Authentication applies only to this bound record, not the accompanying service report.",
        );
        if self.record.known_vocabulary() {
            finding.confidence = Confidence::Confirmed;
        }
        finding
    }
}

/// Output protection is independent of credential validation and lookup success.
/// Even a rejected credential can have been reflected in an input or path.
pub(crate) struct CredentialRedactor {
    credentials: Vec<String>,
}

impl CredentialRedactor {
    /// Every credential this command may send: the Edge admin token and the
    /// service diagnostics token. A credential read from `--token-file` is
    /// added with [`Self::add_credential`] once resolved.
    pub(crate) fn from_env() -> Self {
        let mut redactor = Self {
            credentials: Vec::new(),
        };
        for name in [TOKEN_ENV, SERVICE_TOKEN_ENV] {
            let raw = std::env::var_os(name).unwrap_or_default();
            redactor.add_credential(&raw.to_string_lossy());
        }
        redactor
    }

    #[cfg(test)]
    pub(crate) fn new(raw: &str) -> Self {
        let mut redactor = Self {
            credentials: Vec::new(),
        };
        redactor.add_credential(raw);
        redactor
    }

    /// Adds one credential (and the forms errors may reflect it in).
    pub(crate) fn add_credential(&mut self, raw: &str) {
        for token in [raw, raw.trim()] {
            if !token.is_empty() {
                self.credentials.push(token.to_owned());
                // Parser errors may Debug-format even an invalid credential.
                let quoted = format!("{token:?}");
                self.credentials
                    .push(quoted[1..quoted.len() - 1].to_owned());
            }
        }
        self.credentials
            .sort_by_key(|token| std::cmp::Reverse(token.len()));
        self.credentials.dedup();
    }

    fn contains_credential(&self, text: &str) -> bool {
        self.credentials.iter().any(|token| text.contains(token))
    }

    /// Whether a JSON number carries a credential: its text contains
    /// one, or it equals a credential read as a number (a reflection
    /// may drop leading zeros or use exponent form, so text alone is
    /// not enough for numeric credentials).
    fn credential_matches_number(&self, number: &serde_json::Number) -> bool {
        if self.contains_credential(&number.to_string()) {
            return true;
        }
        let Some(value) = number.as_f64() else {
            return false;
        };
        self.credentials.iter().any(|token| {
            token
                .parse::<f64>()
                .is_ok_and(|parsed| parsed.is_finite() && parsed == value)
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.credentials.is_empty()
    }

    /// Scrub reflected credentials even if another input repeats them.
    pub(crate) fn redact(&self, text: &str) -> String {
        for marker in ["[REDACTED]", "[]"] {
            let mut redacted = text.to_owned();
            for token in &self.credentials {
                redacted = redacted.replace(token, marker);
            }
            // A short or invalid credential may occur in the marker itself.
            if !self.contains_credential(&redacted) {
                return redacted;
            }
        }
        // Neither marker can safely represent this credential.
        String::new()
    }

    /// Scrub a message for people, which shows the line breaks of a path
    /// escaped. JSON output and saved reports never do, so [`Self::redact`]
    /// does not look for that spelling.
    fn redact_message(&self, text: &str) -> String {
        let escaped = self.credentials.iter().map(|token| one_line(token));
        let mut credentials: Vec<String> = escaped.chain(self.credentials.clone()).collect();
        credentials.sort_by_key(|token| std::cmp::Reverse(token.len()));
        Self { credentials }.redact(text)
    }

    /// Scrub credentials from a warning that carries a structured path-free
    /// fallback. When neither redaction marker can safely remove every
    /// registered credential from `text`, returns `fallback` if it is non-empty
    /// and contains no registered credential (or its debug-escaped form);
    /// otherwise falls back to a credential-free generic notice.
    pub(crate) fn redact_with_fallback(&self, text: &str, fallback: &str) -> String {
        for marker in ["[REDACTED]", "[]"] {
            let mut redacted = text.to_owned();
            for token in &self.credentials {
                redacted = redacted.replace(token, marker);
            }
            if !self.contains_credential(&redacted) {
                return redacted;
            }
        }
        if !fallback.is_empty() && !self.contains_credential(fallback) {
            return fallback.to_owned();
        }
        let generic = "secret file permissions are too permissive; restrict it so only the service account (or root) can change it";
        if !self.contains_credential(generic) {
            generic.to_owned()
        } else {
            String::new()
        }
    }

    pub(crate) fn redact_error(&self, error: CliError) -> CliError {
        match error {
            CliError::Io(text) => CliError::Io(self.redact(&text)),
            CliError::Invalid(text) => CliError::Invalid(self.redact(&text)),
            CliError::Drift(text) => CliError::Drift(self.redact(&text)),
            // JSON output gives the reason, so the text is only for people.
            CliError::Because { error, reason } => {
                let text = self.redact_message(&error.to_string());
                let error = match *error {
                    CliError::Io(_) => CliError::Io(text),
                    CliError::Drift(_) => CliError::Drift(text),
                    CliError::Invalid(_) => CliError::Invalid(text),
                    nested @ CliError::Because { .. } => self.redact_error(nested),
                };
                error.because(self.redact(&reason))
            }
        }
    }

    /// Redact strings before serialization, preserving JSON syntax. Remove
    /// credential-bearing keys instead of renaming them: a renamed key could
    /// collide with safe data or recreate the credential through a suffix.
    /// Without a registered credential nothing can match, so the value is
    /// not walked. Every credential source is resolved before any output.
    pub(crate) fn redact_json(&self, value: &mut serde_json::Value) {
        if self.is_empty() {
            return;
        }
        match value {
            serde_json::Value::String(text) => *text = self.redact(text),
            // An all-digit credential can be reflected as a JSON number
            // instead of a string; replace the number rather than
            // retyping it, so the output stays valid JSON of the same
            // shape.
            serde_json::Value::Number(number) => {
                if self.credential_matches_number(number) {
                    *number = serde_json::Number::from(0);
                }
            }
            serde_json::Value::Array(values) => {
                for value in values {
                    self.redact_json(value);
                }
            }
            serde_json::Value::Object(values) => {
                values.retain(|key, _| !self.contains_credential(key));
                for value in values.values_mut() {
                    self.redact_json(value);
                }
            }
            _ => {}
        }
    }
}

/// Validate the base and reference before constructing the request target.
/// HTTP must use a canonical literal loopback address
/// ([`crate::loopback::is_canonical_loopback`]); DNS localhost is refused.
fn lookup_url(base: &str, reference: &str) -> Result<Url, CliError> {
    let invalid = |message: &str| CliError::Invalid(message.to_owned());
    if !ferrum_alloy_diagnostics::catalog::is_edge_diagnostic_ref(reference) {
        return Err(invalid("malformed Edge diagnostic reference"));
    }
    let mut url = Url::parse(base).map_err(|_| invalid("invalid --edge-admin-url"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("--edge-admin-url must not contain credentials"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid(
            "--edge-admin-url must not contain a query or fragment",
        ));
    }
    if url.host_str().is_none() || !matches!(url.scheme(), "https" | "http") {
        return Err(invalid(
            "--edge-admin-url must use https or literal-loopback http",
        ));
    }
    if url.scheme() == "http" && !crate::loopback::is_canonical_loopback(base, &url) {
        return Err(invalid(
            "plain HTTP Edge lookup requires a canonical literal loopback IP; use https",
        ));
    }
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&format!("{path}/diagnostics/v1/refs/{reference}"));
    Ok(url)
}

/// The token is read only from the explicit CLI environment variable. Its
/// scope and namespace are enforced by Edge, not by decoding unverified JWTs.
fn credential() -> Result<String, CliError> {
    let raw = std::env::var(TOKEN_ENV).map_err(|_| {
        CliError::Invalid(format!(
            "set {TOKEN_ENV} to a diagnostics:read credential with an ns claim"
        ))
    })?;
    let token = raw.trim();
    if token.is_empty()
        || token.len() > 16 * 1024
        || !token.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
        })
    {
        return Err(CliError::Invalid(
            "invalid Edge diagnostics credential".into(),
        ));
    }
    Ok(token.to_owned())
}

/// One bounded GET. Errors never include the URL, credential, headers, body,
/// server-supplied error text, or reqwest's request debug representation.
pub(crate) fn fetch(
    base: &str,
    observation: &ClientObservation,
    timeout: Duration,
) -> Result<AuthenticatedLookup, CliError> {
    let url = lookup_url(base, observation.reference())?;
    let credential = credential()?;
    let mut authorization = HeaderValue::from_str(&format!("Bearer {credential}"))
        .map_err(|_| CliError::Invalid("invalid Edge diagnostics credential".into()))?;
    authorization.set_sensitive(true);
    let timeout = timeout.min(TOTAL_TIMEOUT);
    let tls = crate::live::tls(url.scheme() == "https")
        .map_err(|_| CliError::Io("could not initialize Edge lookup TLS".into()))?;
    let client = reqwest::blocking::Client::builder()
        .tls_backend_preconfigured(tls)
        .connect_timeout(CONNECT_TIMEOUT.min(timeout))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .no_proxy()
        .build()
        .map_err(|_| CliError::Io("could not initialize Edge lookup client".into()))?;
    let response = client
        .get(url)
        // In reqwest's blocking client, the client timeout also applies to
        // each read. The request timeout enforces the whole body deadline.
        .timeout(timeout)
        .header(ACCEPT, "application/json")
        .header(AUTHORIZATION, authorization)
        .send()
        .map_err(|_| CliError::Io("Edge lookup failed or timed out".into()))?;
    match response.status().as_u16() {
        200 => {}
        401 | 403 => {
            return Err(CliError::Io(
                "Edge refused the diagnostics:read credential or namespace".into(),
            ));
        }
        404 => {
            return Err(CliError::Io(
                "Edge reference unresolved: unknown, expired, evicted, disabled, another namespace, or another replica".into(),
            ));
        }
        429 => return Err(CliError::Io("Edge lookup rate-limited; retry later".into())),
        status => {
            return Err(CliError::Io(format!(
                "Edge lookup answered HTTP {status}; expected 200"
            )));
        }
    }
    let mut body = Vec::new();
    response
        .take((edge_record::MAX_RECORD_BYTES + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| CliError::Io("Edge record read failed or timed out".into()))?;
    let record = edge_record::bind_record(&body, observation)
        .map_err(|e| CliError::Invalid(e.to_string()))?;
    Ok(AuthenticatedLookup { record })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const REF: &str = "fd1_3f9c2a7e5b1d4c8a9e0f6b2d7c4a1e5f";

    #[test]
    fn redaction_covers_a_path_shown_on_one_line() {
        let credential = "pri\"\nvate";
        let redactor = CredentialRedactor::new(credential);
        let shown = crate::output::shown(std::path::Path::new(credential));
        let error = CliError::Io(format!("{shown}: gone")).because(&shown);
        let error = redactor.redact_error(error);
        assert_eq!(error.to_string(), "[REDACTED]: gone");
        // JSON output is not escaped this way, so this text is another value.
        assert_eq!(error.json_reason(), shown);
    }

    #[test]
    fn redaction_preserves_safe_keys_and_does_not_recreate_credentials() {
        let redactor = CredentialRedactor::new("private");
        let mut value = serde_json::json!({
            "schema": "ferrum.diagnostic_report",
            "x-[REDACTED]": "safe data",
            "x-private": "discard this key",
            "nested": [{
                "private": "discard this nested key",
                "safe": "a private value",
            }],
        });
        redactor.redact_json(&mut value);
        assert_eq!(
            value,
            serde_json::json!({
                "schema": "ferrum.diagnostic_report",
                "x-[REDACTED]": "safe data",
                "nested": [{ "safe": "a [REDACTED] value" }],
            })
        );

        for token in ["R", "REDACTED", "[]", "\"quoted\"", " line\nbreak "] {
            let redactor = CredentialRedactor::new(token);
            let text = format!("reflected {token} and {token:?}");
            let redacted = redactor.redact(&text);
            assert!(!redactor.contains_credential(&redacted));
        }

        let redactor = CredentialRedactor::new("true");
        let mut value = serde_json::json!({ "boolean": true, "string": "true" });
        redactor.redact_json(&mut value);
        assert_eq!(value["boolean"], true);
        assert_eq!(value["string"], "[REDACTED]");
    }

    /// An all-digit credential reflected as a JSON number (not a
    /// string) is redacted too, including exponent spellings, while
    /// unrelated numbers keep their value and type.
    #[test]
    fn numeric_credentials_are_redacted_from_json_numbers() {
        let redactor = CredentialRedactor::new("738492615073849261");
        let mut value: serde_json::Value = serde_json::from_str(
            r#"{"exact":738492615073849261,"exponent":7.38492615073849261e17,"safe":42,"nested":[738492615073849261]}"#,
        )
        .unwrap();
        redactor.redact_json(&mut value);
        assert_eq!(value["exact"], 0);
        assert_eq!(value["exponent"], 0);
        assert_eq!(value["safe"], 42);
        assert_eq!(value["nested"][0], 0);
        assert!(!value.to_string().contains("738492615073849261"));
    }

    #[test]
    fn added_credentials_are_redacted_like_env_credentials() {
        let mut redactor = CredentialRedactor::new("edge-secret");
        redactor.add_credential("service-secret\n");
        assert_eq!(
            redactor.redact("edge-secret then service-secret"),
            "[REDACTED] then [REDACTED]"
        );
        let mut value = serde_json::json!({ "reflected": "service-secret" });
        redactor.redact_json(&mut value);
        assert_eq!(value["reflected"], "[REDACTED]");
    }

    #[test]
    fn targets_are_validated_before_building_the_lookup_path() {
        for base in [
            "https://admin.example/base/",
            "http://127.0.0.1:9090",
            "http://[::1]:9090",
        ] {
            assert!(lookup_url(base, REF).is_ok(), "{base}");
        }
        for base in [
            "http://localhost:9090",
            "http://192.0.2.1:9090",
            "http://[::ffff:127.0.0.1]:9090",
            "http://127.1:9090",
            "http://2130706433:9090",
            "http://user:secret@127.0.0.1:9090",
            "https://admin.example/?secret=1",
            "https://admin.example/#secret",
            "ftp://127.0.0.1",
        ] {
            assert!(lookup_url(base, REF).is_err(), "{base}");
        }
        for reference in [
            "../metrics",
            "fd1_short",
            "fd1_x?credential=secret",
            "FD1_AAAAA",
        ] {
            assert!(lookup_url("http://127.0.0.1", reference).is_err());
        }
        let url = lookup_url("https://admin.example/base/", REF).unwrap();
        assert_eq!(url.path(), format!("/base/diagnostics/v1/refs/{REF}"));
    }
}
