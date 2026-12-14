//! `ferrum-alloy edge export`: reviewable gateway configuration.
//!
//! Produces files only. It never contacts a gateway or admin API.

use std::path::{Path, PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use ferrum_alloy_edge::export;
use ferrum_alloy_edge::manifest::ServiceManifest;

use crate::error::CliError;
use crate::input::{ReadError, read_regular_file_bounded};

/// Output kinds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum EdgeFormat {
    /// One Ferrum Edge file-mode document (`FERRUM_MODE=file`).
    #[default]
    EdgeFile,
    /// A GitForgeOps `resources/<namespace>/...` tree.
    Gitforgeops,
}

/// `edge` subcommands.
#[derive(Debug, Subcommand)]
pub(crate) enum EdgeCommand {
    /// Generate gateway configuration from a service manifest.
    Export(ExportArgs),
}

/// Arguments for `edge export`.
#[derive(Debug, Args)]
pub(crate) struct ExportArgs {
    /// Service manifest (shared `ferrum.service_manifest` v1).
    #[arg(long, default_value = "ferrum-service.toml")]
    manifest: PathBuf,
    /// Output kind.
    #[arg(long, value_enum, default_value_t)]
    format: EdgeFormat,
    /// Output file (edge-file; default stdout) or directory (gitforgeops,
    /// must not exist or be empty).
    #[arg(long)]
    output: Option<PathBuf>,
    /// Replace an existing edge-file output.
    #[arg(long)]
    force: bool,
}

const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

pub(crate) fn read_manifest(path: &Path) -> Result<ServiceManifest, CliError> {
    let bytes = match read_regular_file_bounded(path, MAX_MANIFEST_BYTES) {
        Ok(bytes) => bytes,
        Err(ReadError::Io(e)) => {
            return Err(CliError::Invalid(format!("{}: {e}", path.display())));
        }
        Err(_) => {
            return Err(CliError::Invalid(format!(
                "{} must be a regular file of at most {MAX_MANIFEST_BYTES} bytes",
                path.display()
            )));
        }
    };
    let text = String::from_utf8(bytes)
        .map_err(|_| CliError::Invalid(format!("{} is not UTF-8", path.display())))?;
    ServiceManifest::from_toml(&text).map_err(|e| CliError::Invalid(e.to_string()))
}

/// Runs an `edge` subcommand.
pub(crate) fn run(command: EdgeCommand) -> Result<(), CliError> {
    let EdgeCommand::Export(args) = command;
    let manifest = read_manifest(&args.manifest)?;
    // Refuse before any output file or directory is touched.
    let resources = export::resources(&manifest).map_err(|e| CliError::Invalid(e.to_string()))?;
    match args.format {
        EdgeFormat::EdgeFile => {
            let yaml = export::file_mode_yaml(&resources);
            match &args.output {
                Some(path) => {
                    if args.force {
                        crate::fsout::write_atomically(
                            path,
                            yaml.as_bytes(),
                            crate::fsout::NewFileMode::Umask,
                        )?;
                    } else {
                        let (mut output, name) = crate::fsout::OutputDir::for_file(path)?;
                        output
                            .write_new(Path::new(&name), yaml.as_bytes())
                            .map_err(|error| {
                                if error.kind() == std::io::ErrorKind::AlreadyExists {
                                    CliError::Invalid(format!(
                                        "{} exists; pass --force to replace it",
                                        path.display()
                                    ))
                                } else {
                                    CliError::Io(error.to_string())
                                }
                            })?;
                    }
                    crate::eprint(&format!(
                        "wrote {} (validate with: ferrum-edge validate -m file -c {})\n",
                        path.display(),
                        crate::shell_quote(path)
                    ));
                    Ok(())
                }
                None => crate::print(&yaml),
            }
        }
        EdgeFormat::Gitforgeops => {
            let root = args.output.ok_or_else(|| {
                CliError::Invalid("--output DIR is required for --format gitforgeops".into())
            })?;
            // Plan every path before the tree is created, so a clash fails
            // without leaving a partial tree. Compared case-insensitively,
            // as on the default macOS and Windows filesystems.
            let files = export::gitforgeops_files(&resources, &manifest.gateway.namespace);
            let mut planned = std::collections::HashSet::new();
            for file in &files {
                if !planned.insert(file.path.to_ascii_lowercase()) {
                    return Err(CliError::Invalid(format!(
                        "two generated resources would be written to {}; nothing was written",
                        file.path
                    )));
                }
            }
            let mut output = crate::fsout::OutputDir::empty_tree(&root, true)?;
            let root = output.path().to_path_buf();
            for file in files {
                let path = root.join(&file.path);
                output
                    .write_new(Path::new(&file.path), file.content.as_bytes())
                    .map_err(|error| {
                        CliError::Io(format!(
                            "{error}; a partial output tree may remain at {}; remove it before re-running",
                            root.display()
                        ))
                    })?;
                crate::eprint(&format!("wrote {}\n", path.display()));
            }
            // The tree holds broker placeholders, not the endpoint itself:
            // name each slot so the operator can seed it before planning.
            for slot in export::gitforgeops_broker_slots(&resources, &manifest.gateway.namespace) {
                crate::eprint(&format!(
                    "seed GitForgeOps broker slot {} with {} from {} ({} holds {})\n",
                    slot.slot,
                    slot.manifest_key,
                    one_line(&args.manifest.display().to_string()),
                    slot.file,
                    export::GITFORGEOPS_REQUIRED_PLACEHOLDER,
                ));
            }
            Ok(())
        }
    }
}

/// `text` with line breaks escaped, so one instruction stays on one line.
fn one_line(text: &str) -> String {
    text.replace('\r', "\\r").replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn instructions_stay_on_one_line() {
        assert_eq!(super::one_line("a\nb\r\nc.toml"), "a\\nb\\r\\nc.toml");
        assert_eq!(super::one_line("plain.toml"), "plain.toml");
    }
}
