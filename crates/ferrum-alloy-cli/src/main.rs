//! `ferrum-alloy`: project starters, configuration checks, artifact export,
//! and diagnosis.
//!
//! Exit codes: `0` success, `1` unexpected failure, `2` usage error,
//! `3` invalid input (configuration, manifest, report), `4` a `--check`
//! found drift.
//!
//! With `--format json`, every exit prints one JSON document on stdout. A
//! failure that has no document of its own prints `{"errors": [...]}` there,
//! besides its text on stderr, naming options but not what was given for them.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};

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
fn shell_quote(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        quote_windows(&text)
    } else {
        quote_posix(&text)
    }
}

/// [`shell_quote`] for a command to copy, or `None` when the path has
/// characters that messages replace: the command would name another path.
pub(crate) fn copyable(path: &std::path::Path) -> Option<String> {
    let text = path.to_str()?;
    let unchanged = output::printable(&output::one_line(text)) == text;
    unchanged.then(|| shell_quote(path))
}

/// Why a message leaves out the command that [`copyable`] refused.
pub(crate) const NOT_COPYABLE: &str = "the path has control or other unprintable characters";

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

/// Whether the arguments, up to any `--`, ask for JSON output. Read from the
/// raw arguments, because rejected ones have no parsed form and may precede
/// the subcommand. Only these subcommands have a JSON format; `edge export
/// --format` names other kinds of output.
fn wants_json(args: &[OsString]) -> bool {
    let args: Vec<&str> = args
        .iter()
        .skip(1)
        .map(|arg| arg.to_str().unwrap_or_default())
        .take_while(|arg| *arg != "--")
        .collect();
    let cli = Cli::command();
    let subcommand = args
        .iter()
        .find(|arg| **arg == "help" || cli.find_subcommand(arg).is_some());
    matches!(subcommand, Some(&("check" | "diagnose" | "version")))
        && (args.contains(&"--format=json")
            || args.windows(2).any(|pair| pair == ["--format", "json"]))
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

/// Describes rejected arguments for the JSON document: the kind of problem,
/// the options it concerns, and the valid choices. Never the rejected text,
/// which may be a credential given in the wrong place.
fn usage_reason(error: &clap::Error) -> String {
    let kind = error.kind();
    let mut reason = kind.as_str().unwrap_or("invalid arguments").to_owned();
    let mut add = |label: &str, context: ContextKind| {
        let names = match error.get(context) {
            Some(ContextValue::String(name)) => name.clone(),
            Some(ContextValue::Strings(names)) if !names.is_empty() => names.join(", "),
            _ => return,
        };
        reason.push_str(label);
        reason.push_str(&names);
    };
    // For an unknown argument, this context is what the caller typed; for
    // every other kind it is the option as the command declares it.
    if kind != ErrorKind::UnknownArgument {
        add(": ", ContextKind::InvalidArg);
        if error.get(ContextKind::PriorArg) == error.get(ContextKind::InvalidArg) {
            add("; given more than once: ", ContextKind::PriorArg);
        } else {
            add("; conflicts with: ", ContextKind::PriorArg);
        }
    }
    add("; valid values: ", ContextKind::ValidValue);
    add("; valid subcommands: ", ContextKind::ValidSubcommand);
    reason.push_str("; see --help");
    reason
}

/// Prints `error` with clap's own formatting, but without the control and
/// format characters of the arguments it repeats. Clap's formatting is
/// escape sequences too, so the finished text cannot be filtered: clap
/// reports the printable form of the same arguments instead.
fn print_usage_error(error: &clap::Error, args: &[OsString]) {
    let mut changed = false;
    let safe: Vec<String> = args
        .iter()
        .map(|arg| {
            let typed = arg.to_string_lossy();
            let safe = output::printable(&output::one_line(&typed));
            changed |= safe != typed;
            safe
        })
        .collect();
    if !changed {
        let _ = error.print();
        return;
    }
    match Cli::try_parse_from(safe) {
        Err(safe) if safe.kind() == error.kind() => {
            let _ = safe.print();
        }
        // The printable form fails differently, for example because it is
        // valid UTF-8: name the original problem without any typed text.
        _ => eprint(&format!("error: {}\n", usage_reason(error))),
    }
}

/// Reports arguments clap rejected, or prints the help or version it was
/// asked for, as `clap::Error::exit` does, plus the JSON document.
fn usage_error(error: &clap::Error, args: &[OsString], json: bool) -> ExitCode {
    if json && error.use_stderr() {
        print_json_error(&usage_reason(error));
    }
    print_usage_error(error, args);
    ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(2))
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().collect();
    let json = wants_json(&args);
    let cli = match Cli::try_parse_from(&args) {
        Ok(cli) => cli,
        Err(error) => return usage_error(&error, &args, json),
    };
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            if json {
                print_json_error(&error.json_reason());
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
