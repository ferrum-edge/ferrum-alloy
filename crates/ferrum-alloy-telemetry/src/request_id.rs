//! Validated request (correlation) identifiers.
//!
//! The accepted alphabet and length match the Ferrum Edge `correlation_id`
//! plugin (v0.9.9 and v0.9.8): at most 256 bytes of `[A-Za-z0-9._-]`. An id accepted by
//! Edge is therefore preserved by Alloy, and an id Alloy generates is one Edge
//! would accept, with one exception: `.` and `..` are refused (and replaced),
//! because as a URL path segment they are dot segments that URL
//! normalization removes, so a diagnostic report retained under either id
//! could not be requested by URL (`/diagnostics/v1/requests/{request_id}`).
//! A request id is a correlation aid, never a credential.

use std::fmt;

use bytes::Bytes;
use http::HeaderValue;

use crate::trace_context::{fill_random, hex_digits};

/// Default request id header, matching Ferrum Edge's `correlation_id` default.
pub const DEFAULT_REQUEST_ID_HEADER: &str = "x-request-id";
/// Maximum accepted length in bytes.
pub const MAX_REQUEST_ID_BYTES: usize = 256;

/// A validated request id. Clones, and the header values the telemetry layer
/// makes from it, share its text.
// Always ASCII: `valid` admits nothing else, and generated ids are hex and
// hyphens.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct RequestId(Bytes);

impl RequestId {
    /// Validates an incoming value.
    pub fn parse(value: &str) -> Option<Self> {
        valid(value).then(|| Self(Bytes::copy_from_slice(value.as_bytes())))
    }

    /// Generates a new id in hyphenated UUIDv4 form.
    pub fn generate() -> Self {
        let mut bytes = [0u8; 16];
        fill_random(&mut bytes);
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let mut text = [b'-'; 36];
        let mut at = 0;
        for (index, &byte) in bytes.iter().enumerate() {
            if matches!(index, 4 | 6 | 8 | 10) {
                at += 1;
            }
            text[at..at + 2].copy_from_slice(&hex_digits(byte));
            at += 2;
        }
        // `from_owner` keeps the text and its reference count in a single
        // allocation. A `Bytes` made from a vector would allocate again when
        // it is first cloned.
        Self(Bytes::from_owner(text))
    }

    /// The id.
    pub fn as_str(&self) -> &str {
        // Never fails for ASCII text; without unsafe code it is checked again.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }

    /// The id as a header value that shares its text.
    pub(crate) fn header_value(&self) -> Option<HeaderValue> {
        HeaderValue::from_maybe_shared(self.0.clone()).ok()
    }

    /// Length of the text, for conservative retention accounting: clones
    /// share one allocation, and each reports all of it. This excludes the
    /// handle itself, the reference count, and allocator bookkeeping.
    pub fn allocation_bytes(&self) -> usize {
        self.0.len()
    }
}

impl fmt::Debug for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RequestId({})", self.as_str())
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

fn valid(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value.len() <= MAX_REQUEST_ID_BYTES
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// How the request id for a request was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RequestIdSource {
    /// A valid incoming id was accepted.
    Accepted,
    /// No incoming id; a new one was generated.
    Generated,
    /// The incoming id was invalid and was replaced.
    ReplacedInvalid,
    /// The incoming id came from an untrusted peer under a trusted-only
    /// policy and was replaced.
    ReplacedUntrusted,
}

impl RequestIdSource {
    /// Stable label.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Generated => "generated",
            Self::ReplacedInvalid => "replaced_invalid",
            Self::ReplacedUntrusted => "replaced_untrusted",
        }
    }
}
