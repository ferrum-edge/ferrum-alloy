//! `ferrum-alloy diagnose --url`: fetches one live report from a running
//! service's management listener (ADR 0008).
//!
//! It runs only when invoked with `--url`. It sends one `GET` directly to
//! the service (no proxy), follows no redirects, bounds the connection time,
//! the whole request, and the response size, and writes nothing anywhere,
//! gateways included. The credential comes from
//! `FERRUM_ALLOY_DIAGNOSTICS_TOKEN` or a file, never from an argument, and
//! goes over plain `http` only to a canonical literal loopback address
//! (`crate::loopback`), the rule the Edge lookup applies too.

use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ferrum_alloy::telemetry::RequestId;
use reqwest::StatusCode;
use reqwest::Url;
use reqwest::header::{ACCEPT, RETRY_AFTER};

use crate::error::CliError;
use crate::input::invalid;
use crate::output::shown;

/// Environment variable holding the credential for `--url`. Service
/// configuration knows it as the command's own and ignores it.
pub(crate) const TOKEN_ENV: &str = ferrum_alloy::config::DIAGNOSTICS_TOKEN_ENV;

/// Largest credential file read.
const MAX_TOKEN_FILE_BYTES: u64 = 16 * 1024;

/// The service answers every refusal with the same `404`.
const NOT_FOUND: &str =
    "no report for this request id and credential: unknown, evicted, or another tenant's";

/// Longest time to set up the connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Permission warning for a credential file, carrying both the path-bearing
/// message and the structured path-free fallback for redaction marker
/// collisions.
pub(crate) struct PermissionWarning {
    pub(crate) with_path: String,
    pub(crate) without_path: String,
}

/// The credential: read from `token_file` when given, otherwise from
/// [`TOKEN_ENV`], with the permission warning of the file it read, if any.
/// Errors never repeat it. The caller prints the warning only after it can
/// redact the credential from it.
pub(crate) fn token(
    token_file: Option<&Path>,
) -> Result<(Option<String>, Option<PermissionWarning>), CliError> {
    let mut warning = None;
    let raw = match token_file {
        Some(path) => {
            let secret = ferrum_alloy::files::read_secret_file_bounded(path, MAX_TOKEN_FILE_BYTES)
                .map_err(|e| invalid(path, e).option("--token-file"))?;
            let without_path = secret
                .permission_warning_without_path()
                .unwrap_or_default()
                .to_owned();
            warning = secret
                .permission_warning
                .map(|with_path| PermissionWarning {
                    with_path,
                    without_path,
                });
            std::str::from_utf8(&secret.bytes)
                .map_err(|_| {
                    CliError::Invalid(format!("{} is not UTF-8", shown(path)))
                        .because("not UTF-8")
                        .option("--token-file")
                })?
                .to_owned()
        }
        None => match std::env::var(TOKEN_ENV) {
            Ok(value) => value,
            Err(std::env::VarError::NotPresent) => return Ok((None, None)),
            Err(std::env::VarError::NotUnicode(_)) => {
                return Err(CliError::Invalid(format!("{TOKEN_ENV} is not UTF-8")));
            }
        },
    };
    let token = raw.trim();
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(CliError::Invalid(
            "the diagnostics credential must be non-empty printable ASCII without spaces".into(),
        ));
    }
    Ok((Some(token.to_owned()), warning))
}

/// The report URL of `request_id` under the management listener at `base`.
pub(crate) fn report_url(base: &str, request_id: &str, has_token: bool) -> Result<Url, CliError> {
    let mut url = Url::parse(base).map_err(|e| CliError::Invalid(format!("--url: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(CliError::Invalid("--url must use http or https".into()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(CliError::Invalid(format!(
            "--url must not contain credentials; use {TOKEN_ENV} or --token-file"
        )));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(CliError::Invalid(
            "--url must not have a query or fragment".into(),
        ));
    }
    // The same rule as the Edge lookup: a canonical literal loopback IP.
    if has_token && url.scheme() == "http" && !crate::loopback::is_canonical_loopback(base, &url) {
        return Err(CliError::Invalid(
            "the credential is sent over plain http only to a canonical literal loopback address; use https".into(),
        ));
    }
    if RequestId::parse(request_id).is_none() {
        return Err(CliError::Invalid(
            "--request-id must be 1 to 256 characters of [A-Za-z0-9._-], and not `.` or `..`"
                .into(),
        ));
    }
    let base_path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&format!("{base_path}/diagnostics/v1/requests/{request_id}"));
    Ok(url)
}

/// TLS for `https`: rustls with the `ring` provider passed explicitly and the
/// platform trust store. Nothing is installed globally.
pub(crate) fn tls(require_roots: bool) -> Result<rustls::ClientConfig, CliError> {
    use rustls_platform_verifier::BuilderVerifierExt;
    // rustls deprecated the ring provider (no post-quantum key exchange);
    // the crypto stack stays on ring, see deny.toml.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| CliError::Io(format!("TLS configuration: {e}")))?;
    match builder.clone().with_platform_verifier() {
        Ok(builder) => Ok(builder.with_no_client_auth()),
        Err(error) if require_roots => Err(CliError::Io(format!(
            "--url uses https but the platform trust store is unavailable: {error}"
        ))),
        Err(_) => Ok(builder
            .with_root_certificates(rustls::RootCertStore::empty())
            .with_no_client_auth()),
    }
}

/// Fetches the report at `url`: its body when the service answers `200`,
/// at most `max_bytes` long.
pub(crate) fn fetch(
    url: Url,
    token: Option<&str>,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Vec<u8>, CliError> {
    let client = reqwest::blocking::Client::builder()
        .tls_backend_preconfigured(tls(url.scheme() == "https")?)
        .connect_timeout(CONNECT_TIMEOUT.min(timeout))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|e| CliError::Io(format!("HTTP client: {e}")))?;
    let mut request = client.get(url).header(ACCEPT, "application/json");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request
        // The blocking client timeout also applies separately to each body
        // read. Keep a request-level timeout as the complete-operation deadline.
        .timeout(timeout)
        .send()
        .map_err(|e| {
            let failed = "fetching the report failed";
            let error = CliError::Io(format!("{failed}: {}", with_causes(&e)));
            error
                .because(format!("{failed}: {}", with_causes(&e.without_url())))
                .option("--url")
        })?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::NOT_FOUND => return Err(CliError::Io(NOT_FOUND.into())),
        StatusCode::TOO_MANY_REQUESTS => {
            let retry = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .filter(|value| value.len() <= 6 && value.bytes().all(|b| b.is_ascii_digit()))
                .unwrap_or("a few");
            return Err(CliError::Io(format!(
                "the service rate-limited the request; retry after {retry} seconds"
            )));
        }
        status => {
            return Err(CliError::Io(format!(
                "the service answered {status}; expected 200 with a report"
            )));
        }
    }
    let limit = u64::try_from(max_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut body = Vec::new();
    response
        .take(limit)
        .read_to_end(&mut body)
        .map_err(|e| CliError::Io(format!("reading the report failed: {}", with_causes(&e))))?;
    if body.len() > max_bytes {
        return Err(CliError::Invalid(format!(
            "the report is larger than {max_bytes} bytes"
        )));
    }
    Ok(body)
}

/// Most causes appended by [`with_causes`].
const MAX_CAUSES: usize = 8;

/// `error` followed by its `source()` chain, `: `-separated. reqwest's own
/// message for a failed send names only the URL ("error sending request
/// for url"); the reason, such as a TLS certificate the platform trust
/// store does not accept, a refused connection, or a timeout, is in the
/// chain. A cause whose text the message already contains is skipped,
/// since some layers repeat their source's text.
///
/// A TLS error is described with fixed text ([`describe_tls`]) and ends the
/// chain: rustls and webpki put peer-supplied certificate data (subject
/// alternative names, platform verifier messages) into their messages.
/// Control characters in any other text are escaped, so a cause cannot add
/// lines to the output.
fn with_causes(error: &(dyn std::error::Error + 'static)) -> String {
    let (mut text, tls) = describe(error);
    if tls {
        return text;
    }
    let mut source = error.source();
    for _ in 0..MAX_CAUSES {
        let Some(cause) = source else { break };
        let (cause_text, tls) = describe(cause);
        if !cause_text.is_empty() && !text.contains(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        if tls {
            break;
        }
        source = cause.source();
    }
    text
}

/// One error's own text, and whether it is a TLS error. `std::io::Error`
/// displays the error it wraps but skips it in `source()`, and the TLS
/// connector nests one `io::Error` in another, so a rustls error is looked
/// for through every `io::Error` layer.
fn describe(error: &(dyn std::error::Error + 'static)) -> (String, bool) {
    match tls_error(error) {
        Wrapped::Tls(tls) => (describe_tls(tls), true),
        Wrapped::Other => (single_line(&error.to_string()), false),
        // An `io::Error` displays what it wraps, which may be a TLS error
        // past the inspected depth: show nothing of it.
        Wrapped::TooDeep => ("connection error (details withheld)".into(), true),
    }
}

/// What an error is, looking through `io::Error` layers.
enum Wrapped<'a> {
    Tls(&'a rustls::Error),
    Other,
    TooDeep,
}

/// The rustls error that `error` is, or wraps in `io::Error` layers.
fn tls_error<'a>(error: &'a (dyn std::error::Error + 'static)) -> Wrapped<'a> {
    let mut current = error;
    for _ in 0..MAX_CAUSES {
        if let Some(tls) = current.downcast_ref::<rustls::Error>() {
            return Wrapped::Tls(tls);
        }
        match current
            .downcast_ref::<std::io::Error>()
            .and_then(std::io::Error::get_ref)
        {
            Some(inner) => current = inner,
            None => return Wrapped::Other,
        }
    }
    Wrapped::TooDeep
}

/// A TLS error without peer-supplied text. Certificate errors keep
/// rustls's variant name and add a hint for the common ones; other
/// variants whose messages are fixed keep them; anything that can carry
/// free text (a platform verifier's message, `General`, revocation-list
/// errors) is withheld.
fn describe_tls(error: &rustls::Error) -> String {
    use rustls::Error as E;
    match error {
        E::InvalidCertificate(certificate) => {
            format!(
                "invalid peer certificate: {}",
                certificate_reason(certificate)
            )
        }
        // Carries the server's ECH configurations.
        E::PeerIncompatible(rustls::PeerIncompatible::ServerRejectedEncryptedClientHello(_)) => {
            "peer is incompatible: ServerRejectedEncryptedClientHello".into()
        }
        E::AlertReceived(_)
        | E::InappropriateMessage { .. }
        | E::InappropriateHandshakeMessage { .. }
        | E::InvalidMessage(_)
        | E::NoCertificatesPresented
        | E::UnsupportedNameType
        | E::DecryptError
        | E::EncryptError
        | E::PeerIncompatible(_)
        | E::PeerMisbehaved(_)
        | E::HandshakeNotComplete
        | E::PeerSentOversizedRecord
        | E::NoApplicationProtocol
        | E::FailedToGetCurrentTime
        | E::FailedToGetRandomBytes => single_line(&error.to_string()),
        _ => "TLS error (details withheld)".into(),
    }
}

// `UnsupportedSignatureAlgorithm` is deprecated but still constructible.
#[allow(deprecated)]
fn certificate_reason(error: &rustls::CertificateError) -> String {
    use rustls::CertificateError as C;
    let reason = match error {
        C::UnknownIssuer => return format!("UnknownIssuer ({NO_CHAIN})"),
        C::NotValidForName | C::NotValidForNameContext { .. } => {
            "NotValidForName (it does not cover the host in the URL)"
        }
        C::Expired | C::ExpiredContext { .. } => "Expired",
        C::NotValidYet | C::NotValidYetContext { .. } => "NotValidYet",
        C::Revoked => "Revoked",
        C::UnknownRevocationStatus => "UnknownRevocationStatus",
        C::ExpiredRevocationList | C::ExpiredRevocationListContext { .. } => {
            "ExpiredRevocationList"
        }
        C::BadEncoding => "BadEncoding",
        C::BadSignature => "BadSignature",
        C::UnhandledCriticalExtension => "UnhandledCriticalExtension",
        C::UnsupportedSignatureAlgorithm
        | C::UnsupportedSignatureAlgorithmContext { .. }
        | C::UnsupportedSignatureAlgorithmForPublicKeyContext { .. } => {
            "UnsupportedSignatureAlgorithm"
        }
        C::InvalidPurpose | C::InvalidPurposeContext { .. } => "InvalidPurpose",
        C::InvalidOcspResponse => "InvalidOcspResponse",
        C::ApplicationVerificationFailure => "ApplicationVerificationFailure",
        C::Other(other) => return platform_reason(&other.to_string()),
        _ => WITHHELD,
    };
    reason.into()
}

/// Why a chain could not be built. Both causes give the same error: an
/// issuer this machine does not trust, or a trusted root that the leaf
/// reaches only through an intermediate the server did not send.
const NO_CHAIN: &str = "no chain to a root this machine trusts could be built: its issuer is \
                        not trusted here, or the server did not send a needed intermediate \
                        certificate";

const WITHHELD: &str =
    "rejected by the platform verifier (its message is withheld: it can quote the certificate)";

/// `errSecNotTrusted`: macOS found a chain to a root that its trust
/// settings do not trust, such as a private CA root the server sends.
const ERR_SEC_NOT_TRUSTED: i64 = -67_843;

/// `CERT_E_CHAINING` (`0x800B010A`): Windows could not build a chain to a
/// root it trusts, such as for a private CA's leaf sent without its issuer.
const CERT_E_CHAINING: i32 = 0x800B_010A_u32.cast_signed();

/// `CERT_E_UNTRUSTEDROOT` (`0x800B0109`): Windows built a chain to a root
/// it does not trust. The platform verifier maps it to `UnknownIssuer`
/// itself; it is matched here too in case that changes.
const CERT_E_UNTRUSTEDROOT: i32 = 0x800B_0109_u32.cast_signed();

/// `CERT_E_UNTRUSTEDTESTROOT` (`0x800B010D`): the chain ends in a test root
/// Windows does not trust.
const CERT_E_UNTRUSTEDTESTROOT: i32 = 0x800B_010D_u32.cast_signed();

/// The status code a platform verifier appends to a rejection it does not
/// map to a rustls error. Only the code is read: the description before
/// it can quote the certificate.
#[derive(Debug, PartialEq, Eq)]
enum PlatformStatus {
    /// Apple: `"{description}: {OSStatus}"`.
    Apple(i64),
    /// Windows: the `io::Error` text of an `HRESULT`,
    /// `"{description} (os error {code})"`.
    Windows(i32),
}

fn platform_status(message: &str) -> Option<PlatformStatus> {
    if let Some(code) = message
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" (os error "))
        .and_then(|(_, code)| code.parse::<i32>().ok())
    {
        return Some(PlatformStatus::Windows(code));
    }
    message
        .rsplit_once(": ")
        .and_then(|(_, code)| code.parse::<i64>().ok())
        .map(PlatformStatus::Apple)
}

/// A platform verifier rejection, from its message, without the message:
/// statuses that mean the chain is not trusted get a fixed description,
/// other statuses are reported by number, and a message without a status
/// is withheld.
fn platform_reason(message: &str) -> String {
    const NOT_TRUSTED: &str =
        "NotTrusted (it or its issuer is not trusted by this machine's trust settings)";
    const NUMBERED: &str = "(its message is withheld: it can quote the certificate)";
    match platform_status(message) {
        Some(PlatformStatus::Apple(ERR_SEC_NOT_TRUSTED)) => NOT_TRUSTED.into(),
        Some(PlatformStatus::Windows(CERT_E_CHAINING)) => {
            format!("NotTrusted ({NO_CHAIN}) [CERT_E_CHAINING]")
        }
        Some(PlatformStatus::Windows(CERT_E_UNTRUSTEDROOT)) => {
            format!("{NOT_TRUSTED} [CERT_E_UNTRUSTEDROOT]")
        }
        Some(PlatformStatus::Windows(CERT_E_UNTRUSTEDTESTROOT)) => {
            format!("{NOT_TRUSTED} [CERT_E_UNTRUSTEDTESTROOT]")
        }
        Some(PlatformStatus::Apple(code)) => {
            format!("rejected by the platform verifier with code {code} {NUMBERED}")
        }
        Some(PlatformStatus::Windows(code)) => format!(
            "rejected by the platform verifier with status 0x{:08X} {NUMBERED}",
            code.cast_unsigned()
        ),
        None => WITHHELD.into(),
    }
}

/// `text` with control characters escaped (`\n`, `\u{1b}`, ...).
fn single_line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() {
            line.extend(c.escape_default());
        } else {
            line.push(c);
        }
    }
    line
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn url(base: &str, token: bool) -> Result<String, String> {
        report_url(base, "req-1", token)
            .map(String::from)
            .map_err(|e| e.to_string())
    }

    #[test]
    fn report_urls_extend_the_management_base() {
        let expected = "http://127.0.0.1:9090/diagnostics/v1/requests/req-1";
        assert_eq!(url("http://127.0.0.1:9090", true).unwrap(), expected);
        assert_eq!(url("http://127.0.0.1:9090/", true).unwrap(), expected);
        let proxied = url("https://ops.example/svc/", true).unwrap();
        let expected = "https://ops.example/svc/diagnostics/v1/requests/req-1";
        assert_eq!(proxied, expected);
        assert!(url("http://[::1]:9090", true).is_ok());
        assert!(url("http://127.0.0.2:9090", true).is_ok());
        // Non-canonical spellings the parser normalizes to loopback are
        // refused with a credential, like the Edge lookup does (#279).
        for host in ["127.1", "2130706433", "0x7f.1", "[0:0:0:0:0:0:0:1]"] {
            let error = url(&format!("http://{host}:9090"), true).unwrap_err();
            assert!(
                error.contains("canonical literal loopback"),
                "{host}: {error}"
            );
            assert!(
                url(&format!("http://{host}:9090"), false).is_ok(),
                "{host}: no credential"
            );
        }
        assert!(url("https://localhost:9090", true).is_ok());
        // A DNS name never receives the credential over plain http (#181).
        for host in ["localhost", "LocalHost", "localhost.", "api.localhost"] {
            let error = url(&format!("http://{host}:9090"), true).unwrap_err();
            assert!(error.contains("loopback"), "{host}: {error}");
            assert!(
                url(&format!("http://{host}:9090"), false).is_ok(),
                "{host}: no credential"
            );
        }
    }

    #[test]
    fn unsafe_urls_and_ids_are_refused() {
        let error = url("http://10.0.0.8:9090", true).unwrap_err();
        assert!(error.contains("loopback"), "{error}");
        assert!(url("http://10.0.0.8:9090", false).is_ok(), "no credential");
        let error = url("http://user:pass@127.0.0.1:9090", false).unwrap_err();
        assert!(!error.contains("pass@"), "{error}");
        assert!(url("ftp://127.0.0.1", false).is_err());
        assert!(url("http://127.0.0.1:9090/?a=b", false).is_err());
        assert!(url("not a url", false).is_err());
        for bad_id in ["../metrics", ".", ".."] {
            assert!(
                report_url("http://127.0.0.1:9090", bad_id, false).is_err(),
                "{bad_id}"
            );
        }
        // Other dotted ids are ordinary path segments and stay addressable.
        for id in ["...", ".a", "a..b"] {
            let url = report_url("http://127.0.0.1:9090", id, false).unwrap();
            assert_eq!(url.path(), format!("/diagnostics/v1/requests/{id}"));
        }
    }

    #[derive(Debug)]
    struct Layer(&'static str, Option<Box<Layer>>);

    impl std::fmt::Display for Layer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.0)
        }
    }

    impl std::error::Error for Layer {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.1.as_deref().map(|layer| layer as _)
        }
    }

    fn chain(texts: &[&'static str]) -> Layer {
        texts
            .iter()
            .rev()
            .fold(None, |inner, text| Some(Layer(text, inner.map(Box::new))))
            .unwrap()
    }

    #[test]
    fn errors_name_their_cause() {
        let error = chain(&[
            "error sending request for url (https://127.0.0.1:9090/x)",
            "client error (Connect)",
            "invalid peer certificate: UnknownIssuer",
        ]);
        assert_eq!(
            with_causes(&error),
            "error sending request for url (https://127.0.0.1:9090/x): \
             client error (Connect): invalid peer certificate: UnknownIssuer"
        );
        // Repeated and empty texts are dropped; the chain is bounded.
        let error = chain(&["a: timed out", "timed out", "", "refused"]);
        assert_eq!(with_causes(&error), "a: timed out: refused");
        let deep: Vec<&'static str> = (0..20)
            .map(|n| &*Box::leak(format!("<{n}>").into_boxed_str()))
            .collect();
        let text = with_causes(&chain(&deep));
        assert!(
            text.ends_with(&format!("<{MAX_CAUSES}>")),
            "the chain is cut at the bound"
        );
    }

    /// An error displayed as its text whose source is an `io::Error`.
    #[derive(Debug)]
    struct Wrapper(&'static str, std::io::Error);

    impl std::fmt::Display for Wrapper {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.0)
        }
    }

    impl std::error::Error for Wrapper {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.1)
        }
    }

    /// The shape the TLS connector produces: the rustls error in an
    /// `InvalidData` `io::Error`, itself in an `Other` `io::Error`.
    fn tls_failure(error: rustls::Error) -> Wrapper {
        Wrapper(
            "client error (Connect)",
            std::io::Error::other(std::io::Error::new(std::io::ErrorKind::InvalidData, error)),
        )
    }

    #[test]
    fn tls_causes_never_carry_peer_certificate_text() {
        let peer = "x\nerror: forged line https://user:PEER-SECRET@example.test/";
        let mismatch =
            rustls::Error::InvalidCertificate(rustls::CertificateError::NotValidForNameContext {
                expected: rustls::pki_types::ServerName::try_from("service.test")
                    .unwrap()
                    .to_owned(),
                presented: vec![peer.into()],
            });
        // The raw message carries the peer's text, line feed included.
        assert!(mismatch.to_string().contains("PEER-SECRET"));
        let text = with_causes(&tls_failure(mismatch));
        assert_eq!(
            text,
            "client error (Connect): invalid peer certificate: NotValidForName \
             (it does not cover the host in the URL)"
        );

        let unknown = rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer);
        assert!(
            with_causes(&tls_failure(unknown)).ends_with(&format!(
                "invalid peer certificate: UnknownIssuer ({NO_CHAIN})"
            )),
            "UnknownIssuer names both causes"
        );
        assert!(
            NO_CHAIN.contains("not trusted") && NO_CHAIN.contains("intermediate"),
            "the chain text names both causes"
        );

        for withheld in [
            rustls::Error::General(peer.into()),
            rustls::Error::InvalidCertificate(rustls::CertificateError::Other(rustls::OtherError(
                std::sync::Arc::new(std::io::Error::other(peer)),
            ))),
        ] {
            let text = with_causes(&tls_failure(withheld));
            assert!(!text.contains("PEER-SECRET"), "free text is withheld");
            assert!(text.contains("withheld"), "says it was withheld");
        }

        // A platform verifier's message is withheld, keeping only a status
        // it appends; statuses meaning the chain is not trusted say so.
        let platform = |message: &str| {
            let other: Box<dyn std::error::Error + Send + Sync> = message.into();
            with_causes(&tls_failure(rustls::Error::InvalidCertificate(
                rustls::CertificateError::Other(rustls::OtherError(other.into())),
            )))
        };
        let not_trusted = "invalid peer certificate: NotTrusted \
                           (it or its issuer is not trusted by this machine's trust settings)";
        let text = platform("“PEER-SECRET” certificate is not trusted: -67843");
        assert!(text.ends_with(not_trusted), "macOS errSecNotTrusted");
        let text = platform("“PEER-SECRET” is odd: -67999");
        assert!(
            text.ends_with(
                "rejected by the platform verifier with code -67999 \
                 (its message is withheld: it can quote the certificate)"
            ),
            "another macOS status keeps its code"
        );
        assert!(
            !text.contains("PEER-SECRET"),
            "an Apple message is withheld"
        );
        let text = platform("PEER-SECRET: not a code");
        assert!(
            !text.contains("PEER-SECRET") && text.contains("withheld"),
            "a message without a code is withheld"
        );

        // Windows appends the `HRESULT` as `io::Error` does.
        let windows = |code: u32| {
            platform(&format!(
                "PEER-SECRET: some description. (os error {})",
                code.cast_signed()
            ))
        };
        let text = windows(0x800B_010A);
        assert!(
            text.ends_with(&format!(
                "invalid peer certificate: NotTrusted ({NO_CHAIN}) [CERT_E_CHAINING]"
            )),
            "CERT_E_CHAINING"
        );
        assert!(
            windows(0x800B_0109).ends_with(&format!("{not_trusted} [CERT_E_UNTRUSTEDROOT]")),
            "CERT_E_UNTRUSTEDROOT"
        );
        assert!(
            windows(0x800B_010D).ends_with(&format!("{not_trusted} [CERT_E_UNTRUSTEDTESTROOT]")),
            "CERT_E_UNTRUSTEDTESTROOT"
        );
        let text = windows(0x800B_0110);
        assert!(
            text.ends_with(
                "rejected by the platform verifier with status 0x800B0110 \
                 (its message is withheld: it can quote the certificate)"
            ),
            "another Windows status keeps its number"
        );
        assert!(
            !text.contains("PEER-SECRET"),
            "a Windows message is withheld"
        );
        // Text after the status is not a Windows status.
        let text = platform("PEER-SECRET (os error -2146762486) trailing");
        assert!(
            !text.contains("PEER-SECRET") && text.ends_with(WITHHELD),
            "a status must end the message"
        );

        // A rustls error at the top of the chain is described the same way.
        let top = rustls::Error::InvalidCertificate(rustls::CertificateError::Expired);
        assert_eq!(with_causes(&top), "invalid peer certificate: Expired");
    }

    #[test]
    fn io_wrappers_past_the_bound_are_withheld() {
        let tls = rustls::Error::General("PEER-SECRET".into());
        let mut error = std::io::Error::other(tls);
        for _ in 0..MAX_CAUSES {
            error = std::io::Error::other(error);
        }
        let text = with_causes(&Wrapper("client error (Connect)", error));
        assert_eq!(
            text,
            "client error (Connect): connection error (details withheld)"
        );
    }

    #[test]
    fn causes_cannot_add_lines() {
        let error = chain(&["sending failed", "bad\nerror: forged\r\u{1b}[2J"]);
        let text = with_causes(&error);
        assert_eq!(text, "sending failed: bad\\nerror: forged\\r\\u{1b}[2J");
        assert!(!text.chars().any(char::is_control), "no control characters");
    }
}
