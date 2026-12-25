//! CLI errors and exit codes.

use std::process::ExitCode;

/// A CLI failure.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CliError {
    /// Filesystem or process I/O failed.
    #[error("{0}")]
    Io(String),
    /// Input is invalid (configuration, manifest, report, name, path).
    #[error("{0}")]
    Invalid(String),
    /// A `--check` found drift.
    #[error("{0}")]
    Drift(String),
    /// A failure whose text repeats what the caller gave for an option,
    /// such as a path, with the reason that does not.
    #[error("{error}")]
    Because {
        /// The failure, as written to stderr.
        error: Box<CliError>,
        /// What JSON output says instead.
        reason: String,
    },
}

impl CliError {
    /// Attaches the reason JSON output gives instead of this error's text.
    pub(crate) fn because(self, reason: impl std::fmt::Display) -> Self {
        Self::Because {
            error: Box::new(self),
            reason: reason.to_string(),
        }
    }

    /// Names the option at fault in the reason JSON output gives.
    pub(crate) fn option(self, option: &str) -> Self {
        match self {
            Self::Because { error, reason } => error.because(format!("{option}: {reason}")),
            // Without a reason of its own, the text may repeat the value.
            error => error.because(format!("{option}: failed; see stderr")),
        }
    }

    /// The reason for JSON output, which goes to stdout.
    pub(crate) fn json_reason(&self) -> String {
        match self {
            Self::Because { reason, .. } => reason.clone(),
            error => error.to_string(),
        }
    }

    pub(crate) fn exit_code(&self) -> ExitCode {
        match self {
            Self::Io(_) => ExitCode::from(1),
            Self::Invalid(_) => ExitCode::from(3),
            Self::Drift(_) => ExitCode::from(4),
            Self::Because { error, .. } => error.exit_code(),
        }
    }
}

/// Exit code for invalid input.
pub(crate) const INVALID: u8 = 3;
