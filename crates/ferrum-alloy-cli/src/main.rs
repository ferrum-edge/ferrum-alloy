//! `ferrum-alloy`: project starters, configuration checks, artifact export,
//! and diagnosis.
//!
//! Exit codes: `0` success, `1` unexpected failure, `2` usage error,
//! `3` invalid input (configuration, manifest, report), `4` a `--check`
//! found drift.
//!
//! With `--format json`, every exit prints one JSON document on stdout. A
//! failure that has no document of its own prints `{"errors": [...]}` there,
//! besides its text on stderr.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use clap::{Parser, Subcommand, ValueEnum};

mod check;
mod diagnose;
mod edge;
mod edge_lookup;
mod error;
mod fsout;
mod input;
mod live;
mod loopback;
mod new;
mod openapi;
mod output;

use error::CliError;

#[derive(Debug, Parser)]
#[command(name = "ferrum-alloy", version, about = "Ferrum Alloy tooling", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// Output format.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum Format {
    /// Human-readable text.
    #[default]
    Human,
    /// Machine-readable JSON.
    Json,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create a new Alloy project in an empty directory.
    New(new::NewArgs),
    /// Validate an Alloy configuration file (and the current environment).
    Check(check::CheckArgs),
    /// OpenAPI artifacts.
    Openapi {
        #[command(subcommand)]
        command: openapi::OpenapiCommand,
    },
    /// Ferrum Edge artifacts.
    Edge {
        #[command(subcommand)]
        command: edge::EdgeCommand,
    },
    /// Explain a diagnostic report, an OTLP/JSON trace export, or a live
    /// report fetched from a running service.
    Diagnose(diagnose::DiagnoseArgs),
    /// Print tool and contract versions.
    Version {
        /// Output format.
        #[arg(long, value_enum, default_value_t)]
        format: Format,
    },
}

/// Set once anything was written to stdout, so that a failure afterwards
/// never adds a second JSON document.
static PRINTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn print(text: &str) -> Result<(), CliError> {
    PRINTED.store(true, Ordering::Relaxed);
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .map_err(|e| CliError::Io(format!("write stdout: {e}")))
}

pub(crate) fn eprint(text: &str) {
    // Errors may include paths or parser diagnostics derived from user input.
    let safe = output::printable(text);
    let _ = std::io::stderr().lock().write_all(safe.as_bytes());
}

/// Quotes a path for the copy-paste commands the CLI prints, when it
/// contains anything the platform shell would split or expand. Plain
/// paths print unchanged. The quoting follows the shell the binary
/// runs under: POSIX single quotes off Windows, `CommandLineToArgvW`
/// double quotes on Windows (what Command Prompt and PowerShell pass
/// to the command being run).
pub(crate) fn shell_quote(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        quote_windows(&text)
    } else {
        quote_posix(&text)
    }
}

fn quote_posix(text: &str) -> String {
    let plain = !text.is_empty()
        && text.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'_' | b'-' | b'.' | b'/' | b':' | b'@' | b'+' | b'=' | b','
                )
        });
    if plain {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

fn quote_windows(text: &str) -> String {
    let plain = !text.is_empty()
        && text.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'_' | b'-' | b'.' | b'/' | b'\\' | b':' | b'@' | b'+' | b'=' | b','
                )
        });
    if plain {
        return text.to_owned();
    }
    // Double backslashes only where they precede a quote or the
    // closing quote, and escape embedded quotes, per
    // `CommandLineToArgvW` parsing.
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    let mut backslashes = 0usize;
    for ch in text.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                quoted.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            _ => {
                quoted.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
                quoted.push(ch);
            }
        }
    }
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted.push('"');
    quoted
}

fn version(format: Format) -> Result<(), CliError> {
    let info = serde_json::json!({
        "ferrum_alloy_cli": env!("CARGO_PKG_VERSION"),
        "diagnostic_report_schema": format!(
            "{} {}.{}",
            ferrum_alloy_diagnostics::model::SCHEMA_NAME,
            ferrum_alloy_diagnostics::model::SCHEMA_MAJOR,
            ferrum_alloy_diagnostics::model::SCHEMA_MINOR
        ),
        "service_manifest_schema": format!("{} {}.x", ferrum_alloy_edge::manifest::MANIFEST_SCHEMA, ferrum_alloy_edge::manifest::MANIFEST_MAJOR),
        "edge_contract": {
            "release": ferrum_alloy_edge::contract::EDGE_RELEASE,
            "source_commit": ferrum_alloy_edge::contract::EDGE_SOURCE_COMMIT,
        },
    });
    match format {
        Format::Json => print(&format!("{info:#}\n")),
        Format::Human => print(&format!(
            "ferrum-alloy {}\ndiagnostic report schema: {}\nservice manifest schema: {}\nEdge contract: {} ({})\n",
            env!("CARGO_PKG_VERSION"),
            info["diagnostic_report_schema"]
                .as_str()
                .unwrap_or_default(),
            info["service_manifest_schema"].as_str().unwrap_or_default(),
            ferrum_alloy_edge::contract::EDGE_RELEASE,
            ferrum_alloy_edge::contract::EDGE_SOURCE_COMMIT,
        )),
    }
}

fn run(cli: Cli) -> Result<ExitCode, CliError> {
    match cli.command {
        Command::New(args) => new::run(args).map(|()| ExitCode::SUCCESS),
        Command::Check(args) => check::run(args),
        Command::Openapi { command } => openapi::run(command),
        Command::Edge { command } => edge::run(command).map(|()| ExitCode::SUCCESS),
        Command::Diagnose(args) => diagnose::run(args),
        Command::Version { format } => version(format).map(|()| ExitCode::SUCCESS),
    }
}

/// Whether the arguments ask for JSON output. Read from the raw arguments,
/// because rejected ones have no parsed form. Only these subcommands have a
/// JSON format; `edge export --format` names other kinds of output.
fn wants_json(args: &[OsString]) -> bool {
    let mut args = args.iter().skip(1).map(|arg| arg.to_str());
    if !matches!(
        args.next().flatten(),
        Some("check" | "diagnose" | "version")
    ) {
        return false;
    }
    let mut after_flag = false;
    for arg in args {
        match arg {
            Some("--") => return false,
            Some("--format=json") => return true,
            Some("json") if after_flag => return true,
            _ => after_flag = arg == Some("--format"),
        }
    }
    false
}

/// The JSON document of a failure that has printed none.
fn print_json_error(message: &str) {
    if PRINTED.load(Ordering::Relaxed) {
        return;
    }
    let value = serde_json::json!({ "errors": [output::printable(message)] });
    // Nothing is left to report a failed write with; stderr has the error.
    let _ = print(&format!("{value:#}\n"));
}

/// Reports arguments clap rejected, or prints the help or version it was
/// asked for, exactly as `clap::Error::exit` does, plus the JSON document.
fn usage_error(error: &clap::Error, json: bool) -> ExitCode {
    let code = error.exit_code();
    if json && error.use_stderr() {
        // The first paragraph is the error; usage and tips follow it.
        let text = error.render().to_string();
        let text = text.split("\n\n").next().unwrap_or_default().trim();
        let text = text.strip_prefix("error: ").unwrap_or(text);
        let redactor = edge_lookup::CredentialRedactor::from_env();
        print_json_error(&redactor.redact(text));
    }
    let _ = error.print();
    ExitCode::from(u8::try_from(code).unwrap_or(2))
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().collect();
    let json = wants_json(&args);
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) => return usage_error(&error, json),
    };
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            if json {
                print_json_error(&error.to_string());
            }
            eprint(&format!("error: {error}\n"));
            error.exit_code()
        }
    }
}

/// Resolves `path` relative to the current directory.
pub(crate) fn absolute(path: &std::path::Path) -> Result<PathBuf, CliError> {
    if path.is_absolute() {
        return Ok(path.to_owned());
    }
    std::env::current_dir()
        .map(|dir| dir.join(path))
        .map_err(|e| CliError::Io(format!("current directory: {e}")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{quote_posix, quote_windows};

    #[test]
    fn posix_quoting_wraps_only_what_needs_it() {
        assert_eq!(quote_posix("orders-api"), "orders-api");
        assert_eq!(quote_posix("my svc"), "'my svc'");
        assert_eq!(quote_posix("it's"), "'it'\\''s'");
        assert_eq!(quote_posix("$HOME/x"), "'$HOME/x'");
    }

    #[test]
    fn windows_quoting_uses_double_quotes() {
        assert_eq!(quote_windows(r"C:\work\svc"), r"C:\work\svc");
        assert_eq!(quote_windows(r"C:\my svc"), r#""C:\my svc""#);
        assert_eq!(quote_windows(r"C:\my svc\"), r#""C:\my svc\\""#);
        assert_eq!(quote_windows(r#"a"b"#), r#""a\"b""#);
    }
}
