//! The OpenAPI documentation UI (feature `openapi-ui`): the same access
//! policy as the OpenAPI document, strict response headers, a page that loads
//! nothing from another origin, and embedded assets that match the vendored
//! files' manifest.

#![cfg(feature = "openapi-ui")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use axum::Router;
use axum::routing::get;
use ferrum_alloy::AlloyApp;
use ferrum_alloy::config::AlloyConfig;
use support::{Reply, TOKEN, config, fetch, fetch_with, start};

/// The page and every asset beneath it, at the default `openapi.ui_path`.
const UI_PATHS: [&str; 6] = [
    "/docs",
    "/docs/swagger-ui.css",
    "/docs/swagger-ui-bundle.js",
    "/docs/swagger-ui-bundle.js.LICENSE.txt",
    "/docs/THIRD-PARTY-NOTICES.txt",
    "/docs/swagger-initializer.js",
];

fn document() -> ferrum_alloy::utoipa::openapi::OpenApi {
    ferrum_alloy::utoipa::openapi::OpenApiBuilder::new()
        .info(
            ferrum_alloy::utoipa::openapi::InfoBuilder::new()
                .title("docs-ui")
                .version("1")
                .build(),
        )
        .build()
}

fn app() -> AlloyApp {
    let router = Router::new().route("/orders", get(|| async { "orders" }));
    AlloyApp::new("docs-ui").router(router).openapi(&document())
}

fn ui_config() -> AlloyConfig {
    let mut cfg = config();
    cfg.openapi.ui = true;
    cfg
}

async fn with_token(url: &str) -> Reply {
    let bearer = format!("Bearer {TOKEN}");
    fetch_with(url, &[("authorization", &bearer)]).await
}

#[tokio::test]
async fn ui_requires_the_management_token_and_stays_off_the_public_listener() {
    let server = start(app(), ui_config()).await;
    for path in UI_PATHS {
        let url = server.management_url(path);
        let anonymous = fetch(&url).await;
        assert_eq!(anonymous.status, 401, "{path}");
        assert_eq!(anonymous.headers["www-authenticate"], "Bearer", "{path}");
        let wrong = fetch_with(&url, &[("authorization", "Bearer not-the-token")]).await;
        assert_eq!(wrong.status, 401, "{path}");
        assert_eq!(with_token(&url).await.status, 200, "{path}");
        assert_eq!(
            fetch(&server.url(path)).await.status,
            404,
            "{path} is not on the public listener"
        );
    }
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn ui_is_public_only_on_explicit_opt_in() {
    let mut cfg = ui_config();
    cfg.openapi.public = true;
    let server = start(app(), cfg).await;
    for path in UI_PATHS {
        assert_eq!(fetch(&server.url(path)).await.status, 200, "{path}");
        assert_eq!(
            fetch(&server.management_url(path)).await.status,
            401,
            "{path} still needs the token on the management listener"
        );
    }
    let page = fetch(&server.url("/docs")).await.text();
    assert!(page.contains(r#"data-document="/openapi.json""#), "{page}");
    assert_eq!(fetch(&server.url("/openapi.json")).await.status, 200);
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn ui_is_off_unless_configured_and_needs_a_document() {
    let mut cfg = config();
    cfg.openapi.public = true;
    let server = start(app(), cfg).await;
    let docs = server.management_url("/docs");
    assert_eq!(with_token(&docs).await.status, 404);
    assert_eq!(fetch(&server.url("/docs")).await.status, 404);
    server.shutdown().await.unwrap();

    let router = Router::new().route("/orders", get(|| async { "orders" }));
    let server = start(AlloyApp::new("docs-ui").router(router), ui_config()).await;
    let docs = server.management_url("/docs");
    assert_eq!(
        with_token(&docs).await.status,
        404,
        "no registered document, no UI"
    );
    server.shutdown().await.unwrap();

    let mut cfg = ui_config();
    cfg.openapi.serve = false;
    let server = start(app(), cfg).await;
    let docs = server.management_url("/docs");
    assert_eq!(with_token(&docs).await.status, 404);
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn ui_responses_are_locked_down() {
    let server = start(app(), ui_config()).await;
    let content_types: [&str; UI_PATHS.len()] = [
        "text/html; charset=utf-8",
        "text/css; charset=utf-8",
        "text/javascript; charset=utf-8",
        "text/plain; charset=utf-8",
        "text/plain; charset=utf-8",
        "text/javascript; charset=utf-8",
    ];
    for (path, content_type) in UI_PATHS.into_iter().zip(content_types) {
        let reply = with_token(&server.management_url(path)).await;
        assert_eq!(reply.status, 200, "{path}");
        let header = |name: &str| {
            reply.headers[name]
                .to_str()
                .unwrap_or_else(|_| panic!("{path}: {name}"))
                .to_owned()
        };
        assert_eq!(header("content-type"), content_type, "{path}");
        assert_eq!(header("cache-control"), "no-store", "{path}");
        assert_eq!(header("x-content-type-options"), "nosniff", "{path}");
        assert_eq!(header("referrer-policy"), "no-referrer", "{path}");
        assert_eq!(header("x-frame-options"), "DENY", "{path}");
        assert_eq!(header("cross-origin-resource-policy"), "same-origin");
        let policy = header("content-security-policy");
        let directives: Vec<&str> = policy.split(';').map(str::trim).collect();
        for directive in [
            "default-src 'none'",
            "script-src 'self'",
            "style-src 'self'",
            "img-src 'self' data:",
            "connect-src 'self'",
            "base-uri 'none'",
            "form-action 'none'",
            "frame-ancestors 'none'",
        ] {
            assert!(directives.contains(&directive), "{path}: {policy}");
        }
        assert!(!policy.contains("unsafe"), "{path}: {policy}");
    }

    let page = with_token(&server.management_url("/docs")).await.text();
    assert!(page.contains(r#"data-document="/openapi.json""#), "{page}");
    for absent in ["http:", "https:", "//", "style="] {
        assert!(!page.contains(absent), "{absent} in {page}");
    }
    let scripts: Vec<&str> = page.split("<script").skip(1).collect();
    assert_eq!(scripts.len(), 2, "{page}");
    for script in scripts {
        assert!(script.starts_with(r#" src="/docs/swagger-"#), "{page}");
    }
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn ui_follows_the_configured_paths() {
    let mut cfg = ui_config();
    cfg.openapi.ui_path = "/api/docs".into();
    cfg.openapi.path = "/api/spec.json".into();
    let server = start(app(), cfg).await;
    let page = with_token(&server.management_url("/api/docs")).await;
    assert_eq!(page.status, 200);
    let page = page.text();
    assert!(page.contains(r#"data-document="/api/spec.json""#), "{page}");
    assert!(
        page.contains(r#"src="/api/docs/swagger-ui-bundle.js""#),
        "{page}"
    );
    let asset = server.management_url("/api/docs/swagger-initializer.js");
    assert_eq!(with_token(&asset).await.status, 200);
    let document = with_token(&server.management_url("/api/spec.json")).await;
    assert_eq!(document.json()["info"]["title"], "docs-ui");
    let docs = server.management_url("/docs");
    assert_eq!(with_token(&docs).await.status, 404);
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn the_initializer_loads_only_the_same_origin_document() {
    let server = start(app(), ui_config()).await;
    let url = server.management_url("/docs/swagger-initializer.js");
    let script = with_token(&url).await.text();
    for required in [
        r#"getAttribute("data-document")"#,
        "documentUrl.origin !== window.location.origin",
        "queryConfigEnabled: false",
        "validatorUrl: null",
        "supportedSubmitMethods: []",
    ] {
        assert!(script.contains(required), "{required} in {script}");
    }
    server.shutdown().await.unwrap();
}

fn assets_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/swagger-ui/5.33.0")
}

fn sha256_hex(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `SHA256SUMS`: file name to lowercase hex SHA-256.
fn manifest() -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(assets_dir().join("SHA256SUMS")).unwrap();
    text.lines()
        .map(|line| {
            let (hash, name) = line.split_once("  ").expect("`<sha256>  <name>`");
            assert_eq!(hash.len(), 64, "{line}");
            (name.to_owned(), hash.to_owned())
        })
        .collect()
}

/// `THIRD-PARTY-NOTICES.txt` is Alloy's own supplement to the vendored notices,
/// so it is beside the hash-pinned directory and not in its manifest.
fn notices_path() -> PathBuf {
    assets_dir().with_file_name("THIRD-PARTY-NOTICES.txt")
}

/// Words of a license that its text in the notices must have.
fn license_words(id: &str) -> &'static [&'static str] {
    match id {
        "Apache-2.0" => {
            &["Apache-2.0: the full text is in the last section, \"Apache License 2.0\"."]
        }
        "MIT" => &[
            "Permission is hereby granted, free of charge",
            "WITHOUT WARRANTY OF ANY KIND",
        ],
        "BSD-2-Clause" => &[
            "in source and binary forms, with or without modification",
            "POSSIBILITY OF SUCH DAMAGE",
        ],
        "BSD-3-Clause" => &[
            "in source and binary forms, with or without modification",
            "endorse or promote products",
            "POSSIBILITY OF SUCH DAMAGE",
        ],
        "ISC" | "0BSD" => &[
            "Permission to use, copy, modify, and",
            "PERFORMANCE OF THIS SOFTWARE",
        ],
        "Unlicense" => &[
            "free and unencumbered software",
            "WITHOUT WARRANTY OF ANY KIND",
        ],
        "CC-BY-SA-4.0" => &[
            "Entypo+ icons by Daniel Bruce",
            "https://creativecommons.org/licenses/by-sa/4.0/legalcode",
        ],
        _ => &["a license that this test does not know"],
    }
}

/// `text` on one line, so that line breaks do not matter.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The number of packages that the notices list, or what is wrong with them.
fn check_notices(text: &str) -> Result<usize, String> {
    let rule = "=".repeat(80);
    let section = |text: &str, title: &str| {
        text.split_once(&format!("\n{title}\n{rule}\n"))
            .map(|(before, after)| (before.to_owned(), after.to_owned()))
            .ok_or(format!("no section {title}"))
    };
    let (_, rest) = section(text, "Packages")?;
    let (packages, rest) = section(&rest, "Notices")?;
    let (notices, apache) = section(&rest, "Apache License 2.0")?;
    let vendored = std::fs::read_to_string(assets_dir().join("LICENSE")).unwrap();
    let terms = |text: &str| {
        let text = one_line(text);
        let end = "END OF TERMS AND CONDITIONS";
        text.split_once(end).map(|(terms, _)| terms.to_owned())
    };
    if terms(&apache).is_none() || terms(&apache) != terms(&vendored) {
        return Err("the Apache License 2.0 is not complete".to_owned());
    }

    // A block is a line of dashes, the packages, `License: <license>`, a line of
    // dashes, and the text.
    let dashes = format!("{}\n", "-".repeat(80));
    let parts: Vec<&str> = notices.split(dashes.as_str()).skip(1).collect();
    let mut blocks = BTreeMap::new();
    for block in parts.chunks(2) {
        let [header, body] = block else {
            return Err("a block has no text".to_owned());
        };
        let (names, license) = header
            .trim_end()
            .rsplit_once("\nLicense: ")
            .ok_or(format!("no license: {header}"))?;
        for name in names.lines() {
            if blocks.insert(name, (license, one_line(body))).is_some() {
                return Err(format!("{name} has two notices"));
            }
        }
    }

    let declared: Vec<&str> = env!("CARGO_PKG_LICENSE").split(" AND ").collect();
    let (mut rows, mut listed) = (0, BTreeMap::new());
    for line in packages.lines().filter(|line| !line.is_empty()) {
        // `<name and version>  <license>  <file>`, aligned with spaces.
        let columns: Vec<&str> = line.split("  ").filter(|c| !c.is_empty()).collect();
        let [package, license, file] = columns[..] else {
            return Err(format!("not three columns: {line}"));
        };
        let (package, license, file) = (package.trim(), license.trim(), file.trim());
        if !manifest().contains_key(file) {
            return Err(format!("{file} is not vendored"));
        }
        let (noticed, body) = blocks
            .get(package)
            .ok_or(format!("{package} has no notice"))?;
        if *noticed != license {
            return Err(format!("{package}: {license} is listed, {noticed} noticed"));
        }
        for term in license.split(" AND ") {
            // The crate's license expression covers it; a choice needs one side.
            let covered = term.split(" OR ").any(|id| {
                declared.contains(&id) && license_words(id).iter().all(|words| body.contains(words))
            });
            if !covered {
                return Err(format!("{package}: {term} has no text or is not declared"));
            }
        }
        listed.insert(package, ());
        rows += 1;
    }
    if let Some(name) = blocks.keys().find(|name| !listed.contains_key(*name)) {
        return Err(format!("{name} has a notice but is not listed"));
    }
    Ok(rows)
}

#[test]
fn the_third_party_notices_cover_every_listed_package() {
    let text = std::fs::read_to_string(notices_path()).unwrap();
    let version = assets_dir().file_name().unwrap().to_owned();
    assert_eq!(
        text.lines().next().unwrap(),
        format!(
            "Third-party notices for the bundled Swagger UI {}",
            version.to_str().unwrap()
        ),
        "the notices are for the vendored version"
    );
    let rows = check_notices(&text).unwrap();
    assert!(rows > 100, "{rows} packages");
}

#[test]
fn a_missing_third_party_notice_is_found() {
    let text = std::fs::read_to_string(notices_path()).unwrap();
    let dashes = format!("{}\n", "-".repeat(80));
    // Other notices name the first two packages too.
    for name in ["graphql-js", "json-schema-ref-parser", "Entypo+ icons"] {
        let start = text.find(&format!("{dashes}{name}\nLicense: ")).unwrap();
        let body = start + dashes.len() + text[start + dashes.len()..].find(&dashes).unwrap();
        let body = body + dashes.len();
        let end = body + text[body..].find(&format!("\n{dashes}")).unwrap() + 1;
        let without = |from: usize| format!("{}{}", &text[..from], &text[end..]);
        let error = check_notices(&without(start)).unwrap_err();
        assert_eq!(error, format!("{name} has no notice"));
        let error = check_notices(&without(body)).unwrap_err();
        assert!(error.starts_with(&format!("{name}: ")), "{error}");
    }
    let changed = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        check_notices(&text.replacen(from, to, 1)).unwrap_err()
    };
    let error = changed(
        "\ngraphql-js\nLicense: MIT\n",
        "\ngraphql-js\nLicense: ISC\n",
    );
    assert_eq!(error, "graphql-js: MIT is listed, ISC noticed");
    let error = changed("Grant of Patent License", "Grant");
    assert_eq!(error, "the Apache License 2.0 is not complete");
}

#[tokio::test]
async fn openapi_ui_assets_match_the_manifest() {
    let manifest = manifest();
    let listed: Vec<&str> = manifest.keys().map(String::as_str).collect();
    assert_eq!(
        listed,
        [
            "LICENSE",
            "NOTICE",
            "swagger-ui-bundle.js",
            "swagger-ui-bundle.js.LICENSE.txt",
            "swagger-ui.css",
        ],
        "the license, notices, and every embedded file are pinned"
    );
    let mut present: Vec<String> = std::fs::read_dir(assets_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != "SHA256SUMS" && name != "README.md")
        .collect();
    present.sort();
    assert_eq!(present, listed, "every vendored file is in the manifest");
    for (name, hash) in &manifest {
        let bytes = std::fs::read(assets_dir().join(name)).unwrap();
        assert_eq!(&sha256_hex(&bytes), hash, "{name} on disk");
    }

    // The served bytes are the embedded ones.
    let server = start(app(), ui_config()).await;
    for name in [
        "swagger-ui.css",
        "swagger-ui-bundle.js",
        "swagger-ui-bundle.js.LICENSE.txt",
    ] {
        let reply = with_token(&server.management_url(&format!("/docs/{name}"))).await;
        assert_eq!(reply.status, 200, "{name}");
        assert_eq!(&sha256_hex(&reply.body), &manifest[name], "{name} served");
    }
    let notices = with_token(&server.management_url("/docs/THIRD-PARTY-NOTICES.txt")).await;
    assert_eq!(notices.status, 200);
    assert_eq!(
        sha256_hex(&notices.body),
        sha256_hex(&std::fs::read(notices_path()).unwrap()),
        "the notices are served unmodified"
    );
    server.shutdown().await.unwrap();
}
