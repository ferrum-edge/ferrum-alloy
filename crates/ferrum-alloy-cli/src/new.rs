//! `ferrum-alloy new`: generates a standalone project from embedded
//! templates.
//!
//! Safety rules: the name is validated (no shell evaluation ever happens),
//! the target must not exist or must be an empty real directory (never a
//! symlink), every file is created with `create_new` so nothing is
//! overwritten, and nothing is downloaded. Cargo fetches dependencies when
//! the user builds the project.

use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};

use crate::error::CliError;
use crate::output::{printable, shown};

/// Optional integrations for a new project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub(crate) enum Integration {
    /// utoipa OpenAPI documentation, an `openapi` bin, and a parity test.
    Openapi,
    /// OpenTelemetry OTLP export (disabled until configured).
    Otel,
    /// Ferrum Edge adapter.
    Edge,
    /// rustls TLS termination.
    Tls,
    /// PostgreSQL pool, readiness check, and a separate migration step.
    Postgres,
    /// JWT bearer verification from `alloy.toml` with an `Authorize` policy.
    Jwt,
    /// Instrumented outbound HTTP client with explicit timeouts.
    HttpClient,
}

impl Integration {
    fn feature(self) -> &'static str {
        match self {
            Self::Openapi => "openapi",
            Self::Otel => "otel",
            Self::Edge => "edge",
            Self::Tls => "tls",
            Self::Postgres => "postgres",
            Self::Jwt => "jwt",
            Self::HttpClient => "http-client",
        }
    }
}

/// Arguments for `new`.
#[derive(Debug, Args)]
pub(crate) struct NewArgs {
    /// Project (crate) name: lowercase letters, digits, and `-`.
    pub(crate) name: String,
    /// Target directory (default: `./<name>`). Must not exist or be empty.
    #[arg(long)]
    pub(crate) path: Option<PathBuf>,
    /// Optional integrations.
    #[arg(long, value_enum, value_delimiter = ',')]
    pub(crate) with: Vec<Integration>,
    /// Depend on a local Ferrum Alloy checkout (path to `crates/ferrum-alloy`).
    #[arg(
        long,
        conflicts_with_all = ["alloy_git", "alloy_branch", "alloy_tag", "alloy_rev"]
    )]
    pub(crate) alloy_path: Option<PathBuf>,
    /// Git repository for the Ferrum Alloy dependency.
    #[arg(long, default_value = "https://github.com/ferrum-edge/ferrum-alloy")]
    pub(crate) alloy_git: String,
    /// Git branch of the dependency (defaults to `main`).
    #[arg(long, conflicts_with_all = ["alloy_path", "alloy_tag", "alloy_rev"])]
    pub(crate) alloy_branch: Option<String>,
    /// Git tag of the dependency.
    #[arg(long, conflicts_with_all = ["alloy_path", "alloy_branch", "alloy_rev"])]
    pub(crate) alloy_tag: Option<String>,
    /// Git commit ID (7–40 hexadecimal characters) of the dependency.
    #[arg(long, conflicts_with_all = ["alloy_path", "alloy_branch", "alloy_tag"])]
    pub(crate) alloy_rev: Option<String>,
}

const BASE: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        include_str!("../templates/base/Cargo.toml.tmpl"),
    ),
    (
        "src/main.rs",
        include_str!("../templates/base/src/main.rs.tmpl"),
    ),
    (
        "src/lib.rs",
        include_str!("../templates/base/src/lib.rs.tmpl"),
    ),
    (
        "tests/api.rs",
        include_str!("../templates/base/tests/api.rs.tmpl"),
    ),
    (
        "alloy.toml",
        include_str!("../templates/base/alloy.toml.tmpl"),
    ),
    (
        "ferrum-service.toml",
        include_str!("../templates/base/ferrum-service.toml.tmpl"),
    ),
    (
        "README.md",
        include_str!("../templates/base/README.md.tmpl"),
    ),
    (
        ".gitignore",
        include_str!("../templates/base/gitignore.tmpl"),
    ),
    (
        ".github/workflows/ci.yml",
        include_str!("../templates/base/.github/workflows/ci.yml.tmpl"),
    ),
];

const OPENAPI: &[(&str, &str)] = &[
    (
        "src/lib.rs",
        include_str!("../templates/openapi/src/lib.rs.tmpl"),
    ),
    (
        "src/bin/openapi.rs",
        include_str!("../templates/openapi/src/bin/openapi.rs.tmpl"),
    ),
    (
        "tests/openapi.rs",
        include_str!("../templates/openapi/tests/openapi.rs.tmpl"),
    ),
];

const POSTGRES: &[(&str, &str)] = &[
    (
        "src/db.rs",
        include_str!("../templates/postgres/src/db.rs.tmpl"),
    ),
    (
        "tests/db.rs",
        include_str!("../templates/postgres/tests/db.rs.tmpl"),
    ),
    (
        "migrations/0001_create_notes.sql",
        include_str!("../templates/postgres/migrations/0001_create_notes.sql.tmpl"),
    ),
];

const JWT: &[(&str, &str)] = &[
    (
        "src/auth.rs",
        include_str!("../templates/jwt/src/auth.rs.tmpl"),
    ),
    (
        "tests/auth.rs",
        include_str!("../templates/jwt/tests/auth.rs.tmpl"),
    ),
];

const HTTP_CLIENT: &[(&str, &str)] = &[
    (
        "src/upstream.rs",
        include_str!("../templates/http-client/src/upstream.rs.tmpl"),
    ),
    (
        "tests/upstream.rs",
        include_str!("../templates/http-client/tests/upstream.rs.tmpl"),
    ),
    (
        "tests/upstream_logs.rs",
        include_str!("../templates/http-client/tests/upstream_logs.rs.tmpl"),
    ),
];

/// A `postgres`, `jwt`, or `http-client` starter: the module and files it
/// adds, and the fragments it inserts into shared files.
struct Starter {
    integration: Integration,
    /// Module in the generated crate. `STARTERS` is sorted by it, which is
    /// the order rustfmt keeps `mod` declarations and `use` lists in.
    module: &'static str,
    /// Other modules its generated code imports by their bare name. Like
    /// `module`, a project crate of that name makes the import ambiguous.
    imported_modules: &'static [&'static str],
    files: &'static [(&'static str, &'static str)],
    dependencies: &'static str,
    dev_dependencies: &'static str,
    main_doc: &'static str,
    main_use: &'static str,
    main_resources: &'static str,
    main_route: &'static str,
    main_readiness: &'static str,
    alloy: &'static str,
    readme: &'static str,
    ci_services: &'static str,
}

const JWT_STARTER: Starter = Starter {
    integration: Integration::Jwt,
    module: "auth",
    imported_modules: &["header"],
    files: JWT,
    dependencies: "",
    dev_dependencies: include_str!("../templates/jwt/fragments/dev-dependencies.toml.tmpl"),
    main_doc: "",
    main_use: "",
    main_resources: include_str!("../templates/jwt/fragments/main_resources.rs.tmpl"),
    main_route: include_str!("../templates/jwt/fragments/main_route.rs.tmpl"),
    main_readiness: "",
    alloy: include_str!("../templates/jwt/fragments/alloy.toml.tmpl"),
    readme: include_str!("../templates/jwt/fragments/README.md.tmpl"),
    ci_services: "",
};

const POSTGRES_STARTER: Starter = Starter {
    integration: Integration::Postgres,
    module: "db",
    imported_modules: &["postgres"],
    files: POSTGRES,
    dependencies: include_str!("../templates/postgres/fragments/dependencies.toml.tmpl"),
    dev_dependencies: "",
    main_doc: include_str!("../templates/postgres/fragments/main_doc.rs.tmpl"),
    main_use: "use ferrum_alloy::postgres;\n",
    main_resources: include_str!("../templates/postgres/fragments/main_resources.rs.tmpl"),
    main_route: include_str!("../templates/postgres/fragments/main_route.rs.tmpl"),
    main_readiness: include_str!("../templates/postgres/fragments/main_readiness.rs.tmpl"),
    alloy: include_str!("../templates/postgres/fragments/alloy.toml.tmpl"),
    readme: include_str!("../templates/postgres/fragments/README.md.tmpl"),
    ci_services: include_str!("../templates/postgres/fragments/ci_services.yml.tmpl"),
};

const HTTP_CLIENT_STARTER: Starter = Starter {
    integration: Integration::HttpClient,
    module: "upstream",
    imported_modules: &[],
    files: HTTP_CLIENT,
    dependencies: include_str!("../templates/http-client/fragments/dependencies.toml.tmpl"),
    dev_dependencies: "",
    main_doc: "",
    main_use: "use ferrum_alloy::http_client::AlloyClient;\n",
    main_resources: include_str!("../templates/http-client/fragments/main_resources.rs.tmpl"),
    main_route: include_str!("../templates/http-client/fragments/main_route.rs.tmpl"),
    main_readiness: "",
    alloy: include_str!("../templates/http-client/fragments/alloy.toml.tmpl"),
    readme: include_str!("../templates/http-client/fragments/README.md.tmpl"),
    ci_services: "",
};

const STARTERS: &[Starter] = &[JWT_STARTER, POSTGRES_STARTER, HTTP_CLIENT_STARTER];

/// `src/main.rs` when any starter is chosen.
const STARTER_MAIN: &str = include_str!("../templates/starters/src/main.rs.tmpl");
const STARTER_DEPENDENCIES: &str =
    include_str!("../templates/starters/fragments/dependencies.toml.tmpl");
const STARTER_DEV_DEPENDENCIES: &str =
    include_str!("../templates/starters/fragments/dev-dependencies.toml.tmpl");
const STARTER_OPENAPI_DOCUMENT: &str =
    include_str!("../templates/starters/fragments/openapi_document.rs.tmpl");
const STARTER_OPENAPI_README: &str =
    include_str!("../templates/starters/fragments/README-openapi.md.tmpl");
const OPENAPI_README: &str = include_str!("../templates/openapi/fragments/README.md.tmpl");
const OPENAPI_AGENTS: &str =
    include_str!("../templates/openapi/fragments/ferrum-service.toml.tmpl");

/// Replacement text for the chosen starters; empty when there are none.
#[derive(Default)]
struct StarterText {
    dependencies: String,
    dev_dependencies: String,
    modules: String,
    main_doc: String,
    main_uses: String,
    main_modules: String,
    main_resources: String,
    main_routes: String,
    main_readiness: String,
    alloy: String,
    readme: String,
    ci_services: String,
    ci_test_args: &'static str,
}

fn starter_text(chosen: &[&Starter]) -> StarterText {
    let mut text = StarterText::default();
    if chosen.is_empty() {
        return text;
    }
    text.dependencies.push_str(STARTER_DEPENDENCIES);
    text.dev_dependencies.push_str(STARTER_DEV_DEPENDENCIES);
    let modules: Vec<&str> = chosen.iter().map(|s| s.module).collect();
    text.main_modules = match modules.as_slice() {
        [single] => (*single).to_owned(),
        _ => format!("{{{}}}", modules.join(", ")),
    };
    text.main_uses.push_str("use ferrum_alloy::AlloyApp;\n");
    // rustfmt order: `http_client` before `postgres`.
    let mut uses: Vec<&str> = chosen.iter().map(|s| s.main_use).collect();
    uses.sort_unstable();
    text.main_uses.extend(uses);
    // The database comes first, so that `cargo run -- migrate` needs no
    // other resource.
    let mut resources: Vec<&Starter> = chosen.to_vec();
    resources.sort_by_key(|s| s.integration != Integration::Postgres);
    let resources: Vec<&str> = resources.iter().map(|s| s.main_resources).collect();
    text.main_resources = resources.join("\n");
    for starter in chosen {
        text.dependencies.push_str(starter.dependencies);
        text.dev_dependencies.push_str(starter.dev_dependencies);
        text.modules.push_str("pub mod ");
        text.modules.push_str(starter.module);
        text.modules.push_str(";\n");
        text.main_doc.push_str(starter.main_doc.trim_end());
        text.main_routes.push_str(starter.main_route);
        text.main_readiness.push_str(starter.main_readiness);
        text.alloy.push_str(starter.alloy);
        text.readme.push_str(starter.readme);
        text.ci_services.push_str(starter.ci_services);
    }
    text.modules.push('\n');
    if !text.ci_services.is_empty() {
        text.ci_test_args = " -- --include-ignored";
    }
    text
}

/// Windows reserved device names (project names are lowercase-only, and
/// Windows compares case-insensitively, with or without an extension).
const WINDOWS_DEVICE_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

const RESERVED: &[&str] = &[
    "test",
    "core",
    "std",
    "alloc",
    "proc-macro",
    "proc_macro",
    "self",
    "super",
    "crate",
    "build",
    // Cargo's build directory names: Cargo refuses a binary target named
    // `build`, `deps`, `examples`, or `incremental`, and the generated main
    // binary takes the project name, so the manifest would not load (#390).
    "deps",
    "examples",
    "incremental",
    "ferrum-alloy",
    "axum",
    "tokio",
    "serde",
    "tower",
    "http",
    "utoipa",
    "utoipa-axum",
    "sqlx",
    "reqwest",
    "tracing",
    "tracing-subscriber",
    "jsonwebtoken",
    "rcgen",
];

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "dyn", "else", "enum", "extern", "false",
    "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "static", "struct", "trait", "true", "type", "unsafe", "use", "where", "while",
    "gen", "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof",
    "unsized", "virtual", "yield", "try",
];

/// Validates a project name.
pub(crate) fn validate_name(name: &str) -> Result<(), CliError> {
    let bytes = name.as_bytes();
    let well_formed = !bytes.is_empty()
        && bytes.len() <= 63
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        && !name.ends_with('-')
        && !name.contains("--");
    if !well_formed {
        return Err(CliError::Invalid(format!(
            "invalid project name {name:?}: use 1-63 lowercase letters, digits, and single '-', starting with a letter"
        )));
    }
    let crate_name = name.replace('-', "_");
    if WINDOWS_DEVICE_NAMES.contains(&name) {
        return Err(CliError::Invalid(format!(
            "project name {name:?} is a reserved Windows device name"
        )));
    }
    if RESERVED.contains(&name) || KEYWORDS.contains(&crate_name.as_str()) {
        return Err(CliError::Invalid(format!(
            "project name {name:?} is reserved"
        )));
    }
    Ok(())
}

fn toml_string(value: &str) -> String {
    toml::Value::String(value.to_owned()).to_string()
}

/// Validates `--alloy-git` by parsing it. The value is written verbatim
/// into the generated `Cargo.toml`, so credentials are refused here
/// rather than baked into the project. Errors never echo the value.
fn validate_alloy_git(value: &str) -> Result<(), CliError> {
    let invalid = |message: &str| CliError::Invalid(message.into());
    if value.contains(char::is_whitespace) {
        return Err(invalid("--alloy-git must be an https URL"));
    }
    let parsed =
        reqwest::Url::parse(value).map_err(|_| invalid("--alloy-git must be an https URL"))?;
    if parsed.scheme() != "https" || parsed.host().is_none() {
        return Err(invalid("--alloy-git must be an https URL"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(invalid(
            "--alloy-git must not contain credentials; they would be written into the generated Cargo.toml",
        ));
    }
    if parsed.fragment().is_some() {
        return Err(invalid("--alloy-git must not contain a fragment"));
    }
    Ok(())
}

fn validate_git_selector(option: &str, value: &str) -> Result<(), CliError> {
    if value.is_empty() || value.chars().any(char::is_whitespace) {
        return Err(CliError::Invalid(format!(
            "{option} must be a non-empty Git ref without whitespace"
        )));
    }
    Ok(())
}

/// Renders every file for `args`, returning `(relative path, content)`.
pub(crate) fn render(args: &NewArgs) -> Result<Vec<(String, String)>, CliError> {
    validate_name(&args.name)?;
    let mut with = args.with.clone();
    with.sort();
    with.dedup();
    let features: Vec<String> = with.iter().map(|i| toml_string(i.feature())).collect();
    let features = if features.is_empty() {
        String::new()
    } else {
        format!(", features = [{}]", features.join(", "))
    };
    let alloy_dependency = match &args.alloy_path {
        Some(path) => {
            let path = crate::absolute(path)?;
            if !path.join("Cargo.toml").is_file() {
                return Err(CliError::Invalid(format!(
                    "--alloy-path {} does not contain a Cargo.toml (point it at crates/ferrum-alloy)",
                    shown(&path)
                )));
            }
            format!(
                "ferrum-alloy = {{ path = {}{features} }}",
                toml_string(&path.to_string_lossy())
            )
        }
        None => {
            validate_alloy_git(&args.alloy_git)?;
            let (key, value) = if let Some(branch) = &args.alloy_branch {
                validate_git_selector("--alloy-branch", branch)?;
                ("branch", branch.as_str())
            } else if let Some(tag) = &args.alloy_tag {
                validate_git_selector("--alloy-tag", tag)?;
                ("tag", tag.as_str())
            } else if let Some(rev) = &args.alloy_rev {
                if !(7..=40).contains(&rev.len())
                    || !rev.bytes().all(|byte| byte.is_ascii_hexdigit())
                {
                    return Err(CliError::Invalid(
                        concat!(
                            "--alloy-rev must be a 7–40 character hexadecimal commit ID; ",
                            "use --alloy-branch or --alloy-tag for named refs"
                        )
                        .into(),
                    ));
                }
                ("rev", rev.as_str())
            } else {
                ("branch", "main")
            };
            format!(
                "# Git dependency on Ferrum Alloy; pin a commit with --alloy-rev.\nferrum-alloy = {{ git = {}, {key} = {}{features} }}",
                toml_string(&args.alloy_git),
                toml_string(value)
            )
        }
    };
    let openapi = with.contains(&Integration::Openapi);
    let crate_name = args.name.replace('-', "_");
    let chosen: Vec<&Starter> = STARTERS
        .iter()
        .filter(|s| with.contains(&s.integration))
        .collect();
    let starters = starter_text(&chosen);
    let openapi_dependencies = if openapi {
        "utoipa = { version = \"6\", features = [\"macros\"] }\nutoipa-axum = \"0.3\"\n"
    } else {
        ""
    };
    let extra_dependencies = format!("{openapi_dependencies}{}", starters.dependencies);
    // `src/bin/openapi.rs` is a second binary, so `cargo run` needs a default.
    let default_run = if openapi {
        "default-run = \"{{name}}\"\n"
    } else {
        ""
    };
    let (openapi_document, openapi_registration, openapi_readme) = if openapi {
        (
            STARTER_OPENAPI_DOCUMENT,
            ".openapi(&document)",
            STARTER_OPENAPI_README,
        )
    } else {
        ("", "", "")
    };
    let readme_starters = if chosen.is_empty() {
        String::new()
    } else {
        format!("{}{openapi_readme}", starters.readme)
    };
    // Order matters: template-derived values first (they may themselves
    // contain `{{name}}`/`{{crate_name}}`), operator-derived values last,
    // in one pass each, so operator text (the `--alloy-git` URL, a git
    // selector, `--alloy-path`) is inserted once and never re-scanned: a
    // value containing a placeholder's text is written literally and the
    // unreplaced-placeholder check below reports it, instead of silently
    // expanding it into an unrelated part of the project.
    let replacements = [
        ("{{default_run}}", default_run),
        ("{{extra_dependencies}}", extra_dependencies.as_str()),
        (
            "{{extra_dev_dependencies}}",
            starters.dev_dependencies.as_str(),
        ),
        ("{{starter_modules}}", starters.modules.as_str()),
        ("{{alloy_starters}}", starters.alloy.as_str()),
        ("{{readme_starters}}", readme_starters.as_str()),
        ("{{ci_services}}", starters.ci_services.as_str()),
        ("{{ci_test_args}}", starters.ci_test_args),
        ("{{main_doc}}", starters.main_doc.as_str()),
        ("{{main_uses}}", starters.main_uses.as_str()),
        ("{{main_modules}}", starters.main_modules.as_str()),
        ("{{main_resources}}", starters.main_resources.as_str()),
        ("{{main_routes}}", starters.main_routes.as_str()),
        ("{{main_openapi_document}}", openapi_document),
        ("{{main_openapi_registration}}", openapi_registration),
        ("{{main_readiness}}", starters.main_readiness.as_str()),
        (
            "{{openapi_registration}}",
            if openapi {
                "        .openapi(&{{crate_name}}::openapi())\n"
            } else {
                ""
            },
        ),
        (
            "{{readme_openapi}}",
            if openapi { OPENAPI_README } else { "" },
        ),
        (
            "{{manifest_agents}}",
            if openapi { OPENAPI_AGENTS } else { "" },
        ),
        ("{{name}}", args.name.as_str()),
        ("{{crate_name}}", crate_name.as_str()),
        ("{{alloy_dependency}}", alloy_dependency.as_str()),
    ];
    let mut sources: Vec<(&str, &str)> = BASE.to_vec();
    if openapi {
        sources.extend_from_slice(OPENAPI);
    }
    if !chosen.is_empty() {
        sources.push(("src/main.rs", STARTER_MAIN));
    }
    for starter in &chosen {
        sources.extend_from_slice(starter.files);
    }
    // The main binary takes the project name, so a generated `src/bin/`
    // binary with the same name is a duplicate target Cargo refuses (#390).
    if let Some(path) = sources.iter().map(|(path, _)| *path).find(|path| {
        path.strip_prefix("src/bin/")
            .and_then(|file| file.strip_suffix(".rs"))
            == Some(args.name.as_str())
    }) {
        return Err(CliError::Invalid(format!(
            "project name {:?} is also the name of the {path} binary that the chosen integrations generate, and Cargo refuses two binaries with one name; choose another project name",
            args.name
        )));
    }
    let mut files: Vec<(String, String)> = Vec::new();
    for (path, template) in &sources {
        let mut content = (*template).to_owned();
        for (placeholder, value) in &replacements {
            content = content.replace(placeholder, value);
        }
        if let Some(existing) = files.iter_mut().find(|(p, _)| p == path) {
            existing.1 = content;
        } else {
            files.push(((*path).to_owned(), content));
        }
    }
    for (path, content) in &files {
        if content.contains("{{") {
            return Err(CliError::Io(format!(
                "internal template error: unreplaced placeholder in {path}"
            )));
        }
    }
    let cargo_toml = files.iter().find(|(path, _)| path == "Cargo.toml");
    let cargo_toml = cargo_toml.map_or("", |(_, content)| content.as_str());
    check_name_collisions(&args.name, cargo_toml, &chosen)?;
    Ok(files)
}

/// Refuses a project whose crate name is also a name its own generated code
/// uses for something else: a dependency (rustc then finds two crates of that
/// name, E0464) or an imported module (the import becomes ambiguous). Both
/// depend on the chosen integrations, so other combinations keep the name.
fn check_name_collisions(
    name: &str,
    cargo_toml: &str,
    chosen: &[&Starter],
) -> Result<(), CliError> {
    let crate_name = name.replace('-', "_");
    let manifest: toml::Table = cargo_toml
        .parse()
        .map_err(|e| CliError::Io(format!("internal template error: Cargo.toml: {e}")))?;
    let dependency = ["dependencies", "dev-dependencies"]
        .iter()
        .filter_map(|table| manifest.get(*table)?.as_table())
        .flat_map(toml::Table::keys)
        .find(|key| key.replace('-', "_") == crate_name);
    if let Some(dependency) = dependency {
        return Err(CliError::Invalid(format!(
            "project name {name:?} is also the name of the generated project's dependency {dependency}, and its code could not tell the two crates apart; choose another project name"
        )));
    }
    if chosen.iter().any(|starter| {
        starter.module == crate_name || starter.imported_modules.contains(&crate_name.as_str())
    }) {
        return Err(CliError::Invalid(format!(
            "project name {name:?} is also the name of a module that the chosen integrations' code imports, and its code could not tell the two apart; choose another project name"
        )));
    }
    Ok(())
}

/// Runs `new`.
pub(crate) fn run(args: NewArgs) -> Result<(), CliError> {
    let files = render(&args)?;
    let target = crate::absolute(
        &args
            .path
            .clone()
            .unwrap_or_else(|| PathBuf::from(&args.name)),
    )?;
    let mut output = crate::fsout::OutputDir::empty_tree(&target, false)?;
    let target = output.path().to_path_buf();
    for (relative, content) in &files {
        output
            .write_new(Path::new(relative), content.as_bytes())
            .map_err(|error| {
                CliError::Io(format!(
                    "{error}; a partial project tree may remain at {}; remove it before re-running",
                    shown(&target)
                ))
            })?;
    }
    let next = match crate::copyable(&target) {
        Some(target) => format!("Next:\n  cd {target}"),
        None => format!(
            "Next, in that directory (no cd command: {}):",
            crate::NOT_COPYABLE
        ),
    };
    crate::print(&printable(&format!(
        "Created {} in {}\n\n{next}\n  cargo test\n  cargo run\n",
        args.name,
        shown(&target)
    )))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn args() -> NewArgs {
        NewArgs {
            name: "demo-api".into(),
            path: None,
            with: Vec::new(),
            alloy_path: None,
            alloy_git: "https://github.com/ferrum-edge/ferrum-alloy".into(),
            alloy_branch: None,
            alloy_tag: None,
            alloy_rev: None,
        }
    }

    #[test]
    fn windows_device_names_are_refused() {
        for name in ["con", "prn", "aux", "nul", "com1", "com9", "lpt3"] {
            let error = validate_name(name).unwrap_err().to_string();
            assert!(error.contains("Windows device name"), "{name}: {error}");
        }
        validate_name("console-api").unwrap();
        validate_name("com10").unwrap();
    }

    /// Names Cargo cannot load as the generated project's binary are
    /// refused before anything is written (#390).
    #[test]
    fn names_cargo_refuses_as_targets_are_refused() {
        for name in ["build", "deps", "examples", "incremental"] {
            let error = validate_name(name).unwrap_err().to_string();
            assert!(error.contains("is reserved"), "{name}: {error}");
        }
        let mut new = args();
        new.name = "openapi".into();
        render(&new).unwrap();
        new.with = vec![Integration::Openapi];
        let error = render(&new).unwrap_err().to_string();
        assert!(
            error.contains("src/bin/openapi.rs") && error.contains("choose another project name"),
            "{error}"
        );
        new.name = "orders-api".into();
        render(&new).unwrap();
    }

    const EVERY: [Integration; 7] = [
        Integration::Openapi,
        Integration::Otel,
        Integration::Edge,
        Integration::Tls,
        Integration::Postgres,
        Integration::Jwt,
        Integration::HttpClient,
    ];

    /// Every combination of integrations, the empty one included.
    fn combinations() -> impl Iterator<Item = Vec<Integration>> {
        (0..1u32 << EVERY.len()).map(|bits| {
            let chosen = EVERY.iter().enumerate();
            chosen
                .filter(|(index, _)| bits & (1 << index) != 0)
                .map(|(_, integration)| *integration)
                .collect()
        })
    }

    /// The names a file's `use` items bring into scope. The templates
    /// neither rename lowercase imports nor nest braces.
    fn imported(source: &str) -> Vec<String> {
        let mut names = Vec::new();
        for item in source.split("\nuse ").skip(1) {
            let item = item.split(';').next().unwrap();
            let (parent, leaves) = item.rsplit_once("::").unwrap();
            let (parent, leaves) = match item.split_once("::{") {
                Some((parent, leaves)) => (parent, leaves.trim_end_matches('}')),
                None => (parent, leaves),
            };
            for leaf in leaves.split(',').map(str::trim).filter(|l| !l.is_empty()) {
                let name = match leaf {
                    "self" => parent.rsplit("::").next().unwrap(),
                    leaf => leaf,
                };
                names.push(name.to_owned());
            }
        }
        names
    }

    /// In every combination, a project may not take the name of one of its
    /// dependencies or of a module its code imports: neither compiles (#428).
    #[test]
    fn names_the_generated_code_uses_are_refused_in_every_combination() {
        // Imported functions and macros. They live in other namespaces, so a
        // crate of the same name does not clash with them.
        const NOT_MODULES: &[&str] = &["encode", "get", "json", "load_from", "post", "routes"];
        let mut new = args();
        for with in combinations() {
            new.name = "demo-api".into();
            new.with = with;
            let files = render(&new).unwrap();
            let mut taken = std::collections::BTreeSet::new();
            for (path, content) in &files {
                if path == "Cargo.toml" {
                    let manifest: toml::Table = content.parse().unwrap();
                    for table in ["dependencies", "dev-dependencies"] {
                        taken.extend(manifest[table].as_table().unwrap().keys().cloned());
                    }
                } else if path.ends_with(".rs") {
                    let source = format!("\n{content}");
                    taken.extend(imported(&source).into_iter().filter(|name| {
                        name.starts_with(|c: char| c.is_ascii_lowercase())
                            && !NOT_MODULES.contains(&name.as_str())
                    }));
                }
            }
            for name in taken {
                new.name = name.replace('_', "-");
                assert!(render(&new).is_err(), "{:?} accepts {name}", new.with);
            }
        }
    }

    #[test]
    fn name_collisions_follow_the_chosen_integrations() {
        let mut new = args();
        for (name, with) in [
            ("serde-json", None),
            ("http-body-util", None),
            ("url", Some(Integration::HttpClient)),
            ("auth", Some(Integration::Jwt)),
            ("header", Some(Integration::Jwt)),
            ("db", Some(Integration::Postgres)),
            ("postgres", Some(Integration::Postgres)),
            ("upstream", Some(Integration::HttpClient)),
        ] {
            new.name = name.into();
            new.with = with.into_iter().collect();
            let error = render(&new).unwrap_err();
            assert!(matches!(error, CliError::Invalid(_)), "{name}: {error}");
            assert!(error.to_string().contains(name), "{name}: {error}");
            if with.is_some() {
                new.with = Vec::new();
                render(&new).unwrap();
            }
        }
    }

    #[test]
    fn credentialed_alloy_git_is_refused_without_echoing_it() {
        let mut new = args();
        new.alloy_git = "https://user:hunter2secret@example.com/ferrum-alloy.git".into();
        let error = render(&new).unwrap_err().to_string();
        assert!(error.contains("must not contain credentials"), "{error}");
        assert!(!error.contains("hunter2secret"), "{error}");
        for bad in [
            "http://github.com/ferrum-edge/ferrum-alloy",
            "https://",
            "not a url",
            "https://github.com/ferrum-edge/ferrum-alloy#fragment",
        ] {
            new.alloy_git = bad.into();
            assert!(render(&new).is_err(), "{bad} must be refused");
        }
    }

    /// Operator text is substituted once, never re-scanned: a selector
    /// containing a placeholder's text fails the unreplaced-placeholder
    /// check instead of expanding into an unrelated file.
    #[test]
    fn operator_values_are_not_reexpanded_as_placeholders() {
        let mut new = args();
        new.alloy_branch = Some("{{ci_services}}".into());
        let error = render(&new).unwrap_err().to_string();
        assert!(
            error.contains("unreplaced placeholder"),
            "the operator value stayed literal and was reported: {error}"
        );
    }

    #[test]
    fn base_render_still_expands_chained_placeholders() {
        // Every integration at once exercises every fragment chain
        // (fragments carry `{{name}}`/`{{crate_name}}` themselves).
        let mut full = args();
        full.with = vec![
            Integration::Openapi,
            Integration::Otel,
            Integration::Edge,
            Integration::Tls,
            Integration::Postgres,
            Integration::Jwt,
            Integration::HttpClient,
        ];
        let files = render(&full).unwrap();
        assert!(
            files.iter().all(|(_, content)| !content.contains("{{")),
            "chained placeholders still expand in one ordered pass"
        );
        let files = render(&args()).unwrap();
        let cargo = &files
            .iter()
            .find(|(path, _)| path == "Cargo.toml")
            .unwrap()
            .1;
        assert!(cargo.contains("name = \"demo-api\""), "{cargo}");
        assert!(
            cargo.contains("git = \"https://github.com/ferrum-edge/ferrum-alloy\""),
            "{cargo}"
        );
        assert!(files.iter().all(|(_, content)| !content.contains("{{")));
    }
}
