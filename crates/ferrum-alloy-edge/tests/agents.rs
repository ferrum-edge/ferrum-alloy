//! AI-agent tool metadata (`x-ferrum-mcp`): stamping from the manifest's
//! `[agents]` section, default annotations, and the checks against Ferrum
//! Edge v0.9.9's admission rules and Alloy's agent-safety rules.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ferrum_alloy_edge::agents::{
    AgentToolError, MAX_PROBLEMS, MAX_TEXT_BYTES, MAX_TOOLS, X_FERRUM_MCP, default_annotations,
    fill_default_annotations, lint, prepare, stamp, warnings,
};
use ferrum_alloy_edge::manifest::ServiceManifest;
use serde_json::{Value, json};

const MANIFEST: &str = r#"
schema = "ferrum.service_manifest"
schema_version = "1.0"
[service]
name = "orders-api"
[api]
public_path = "/shop"
[upstream]
host = "orders.internal"
port = 8080
scheme = "http"
"#;

fn manifest_with(agents: &str) -> ServiceManifest {
    ServiceManifest::from_toml(&format!("{MANIFEST}{agents}")).unwrap()
}

fn operation(id: &str, extension: Value) -> Value {
    let mut operation = json!({
        "operationId": id,
        "summary": format!("The {id} operation."),
        "responses": { "200": { "description": "OK" } }
    });
    if !extension.is_null() {
        operation[X_FERRUM_MCP] = extension;
    }
    operation
}

/// Orders with a declared tool, an undeclared `GET`, and an undeclared
/// `DELETE`.
fn orders() -> Value {
    json!({
        "openapi": "3.1.0",
        "info": { "title": "orders-api", "version": "1" },
        "paths": {
            "/orders": {
                "get": operation("list_orders", json!({ "expose": true })),
            },
            "/orders/{id}": {
                "get": operation("get_order", Value::Null),
                "delete": operation("cancel_order", Value::Null),
            },
        }
    })
}

fn assert_problem(problems: &[String], expected: &str) {
    assert!(
        problems.iter().any(|problem| problem.contains(expected)),
        "no problem contains {expected:?}: {problems:#?}"
    );
}

#[test]
fn default_annotations_follow_the_method_like_edge() {
    let hints = |method| Value::Object(default_annotations(method).unwrap());
    assert_eq!(hints("get"), json!({ "readOnlyHint": true }));
    assert_eq!(
        hints("delete"),
        json!({ "readOnlyHint": false, "destructiveHint": true })
    );
    assert_eq!(
        hints("put"),
        json!({ "readOnlyHint": false, "idempotentHint": true })
    );
    assert_eq!(hints("post"), json!({ "readOnlyHint": false }));
    assert_eq!(hints("patch"), json!({ "readOnlyHint": false }));
    for method in ["head", "options", "trace"] {
        assert!(default_annotations(method).is_none(), "{method}");
    }
}

#[test]
fn exposed_operations_get_default_annotations_and_keep_their_own() {
    let mut document = json!({
        "paths": {
            "/a": {
                "get": { X_FERRUM_MCP: true },
                "put": {
                    X_FERRUM_MCP: { "expose": true, "annotations": { "idempotentHint": false } }
                },
                "delete": { X_FERRUM_MCP: { "expose": false } },
                "post": { X_FERRUM_MCP: { "description": "not exposed" } },
                "head": { X_FERRUM_MCP: true },
            }
        }
    });
    fill_default_annotations(&mut document);
    let item = &document["paths"]["/a"];
    assert_eq!(
        item["get"][X_FERRUM_MCP],
        json!({ "expose": true, "annotations": { "readOnlyHint": true } })
    );
    assert_eq!(
        item["put"][X_FERRUM_MCP]["annotations"],
        json!({ "idempotentHint": false, "readOnlyHint": false })
    );
    // Only operations exposed explicitly are filled in.
    assert_eq!(item["delete"][X_FERRUM_MCP], json!({ "expose": false }));
    assert_eq!(
        item["post"][X_FERRUM_MCP],
        json!({ "description": "not exposed" })
    );
    assert_eq!(item["head"][X_FERRUM_MCP], json!(true));
}

#[test]
fn referenced_path_items_get_default_annotations_too() {
    // Inline and locally referenced Path Items are filled consistently;
    // a target shared by two paths keeps its explicit hints.
    let mut document = json!({
        "paths": {
            "/inline": { "get": { X_FERRUM_MCP: true } },
            "/shared-a": { "$ref": "#/components/pathItems/Shared" },
            "/shared-b": { "$ref": "#/components/pathItems/Shared" }
        },
        "components": {
            "pathItems": {
                "Shared": {
                    "get": { X_FERRUM_MCP: true },
                    "delete": {
                        X_FERRUM_MCP: { "expose": true, "annotations": { "readOnlyHint": false } }
                    }
                }
            }
        }
    });
    fill_default_annotations(&mut document);
    assert_eq!(
        document["paths"]["/inline"]["get"][X_FERRUM_MCP],
        json!({ "expose": true, "annotations": { "readOnlyHint": true } })
    );
    let shared = &document["components"]["pathItems"]["Shared"];
    assert_eq!(
        shared["get"][X_FERRUM_MCP],
        json!({ "expose": true, "annotations": { "readOnlyHint": true } })
    );
    assert_eq!(
        shared["delete"][X_FERRUM_MCP]["annotations"],
        json!({ "readOnlyHint": false, "destructiveHint": true })
    );
}

#[test]
fn the_manifest_selects_only_declared_operations() {
    let enabled = manifest_with("[agents]\nenabled = true\n");
    let mut document = orders();
    stamp(&mut document, &enabled).unwrap();
    // The explicit include turns off Edge's default of publishing every GET,
    // so the undeclared `get_order` stays private.
    assert_eq!(
        document[X_FERRUM_MCP],
        json!({
            "enabled": true,
            "include": { "operations": ["list_orders"] },
            "namespace": "orders-api"
        })
    );
    assert!(lint(&document, Some("/shop")).is_empty());

    let mut document = orders();
    let agents =
        "[agents]\nenabled = true\nendpoint_path = \"/shop/agents\"\nnamespace = \"orders\"\n";
    stamp(&mut document, &manifest_with(agents)).unwrap();
    assert_eq!(document[X_FERRUM_MCP]["endpoint"]["path"], "/shop/agents");
    assert_eq!(document[X_FERRUM_MCP]["namespace"], "orders");

    let disabled = manifest_with("[agents]\nenabled = false\n");
    let mut document = orders();
    stamp(&mut document, &disabled).unwrap();
    assert_eq!(document[X_FERRUM_MCP], json!(false));

    // Without an [agents] section the document is left as the code wrote it.
    let mut document = orders();
    stamp(&mut document, &manifest_with("")).unwrap();
    assert_eq!(document, orders());
}

#[test]
fn stamping_refuses_a_second_source_and_an_empty_selection() {
    let enabled = manifest_with("[agents]\nenabled = true\n");
    let mut document = orders();
    document[X_FERRUM_MCP] = json!(true);
    let error = stamp(&mut document, &enabled).unwrap_err();
    assert!(error.0[0].contains("already sets"), "{error}");

    let mut document = orders();
    document["paths"]["/orders"]["get"][X_FERRUM_MCP] = json!({ "expose": false });
    let error = stamp(&mut document, &enabled).unwrap_err();
    assert!(error.0[0].contains("no operation"), "{error}");
}

#[test]
fn duplicate_operation_ids_are_refused_before_grants_are_derived() {
    // An exposed GET and an unexposed DELETE sharing one operationId, with
    // distinct tool names so the name-collision check cannot catch it: the
    // DELETE would inherit the GET's grant through the stamped include.
    let duplicate = || {
        json!({
            "openapi": "3.1.0",
            "info": { "title": "orders-api", "version": "1" },
            "paths": {
                "/orders": {
                    "get": operation("list_orders", json!({ "expose": true })),
                },
                "/orders/{id}": {
                    "delete": operation(
                        "list_orders",
                        json!({ "name": "cancel_order_tool" }),
                    ),
                },
            }
        })
    };
    let enabled = manifest_with("[agents]\nenabled = true\n");
    let mut document = duplicate();
    let error = prepare(&mut document, Some(&enabled)).unwrap_err();
    assert_problem(&error.0, "share operationId \"list_orders\"");

    // The hand-written-extension path (no manifest) is refused by lint.
    let mut document = duplicate();
    document[X_FERRUM_MCP] = json!({
        "enabled": true,
        "include": { "operations": ["list_orders"] },
        "namespace": "orders-api",
    });
    let problems = lint(&document, None);
    assert_problem(&problems, "share operationId \"list_orders\"");

    // An explicit hide on the second operation does not rescue the
    // duplicate: the id itself is the grant key.
    let mut document = duplicate();
    document["paths"]["/orders/{id}"]["delete"][X_FERRUM_MCP] =
        json!({ "expose": false, "name": "cancel_order_tool" });
    let error = prepare(&mut document, Some(&enabled)).unwrap_err();
    assert_problem(&error.0, "share operationId \"list_orders\"");

    // The same operation reached through an aliased Path Item is one
    // operation, not a duplicate. (Two paths aliasing one exposed
    // operation still collide on tool name, an existing separate check,
    // so the control uses a single aliased path.)
    let mut document = json!({
        "openapi": "3.1.0",
        "info": { "title": "orders-api", "version": "1" },
        "paths": {
            "/orders": { "$ref": "#/components/pathItems/orders" },
        },
        "components": {
            "pathItems": {
                "orders": { "get": operation("list_orders", json!({ "expose": true })) },
            },
        },
    });
    assert!(prepare(&mut document, Some(&enabled)).is_ok(), "{document}");
}

#[test]
fn prepare_stamps_fills_and_reports_every_problem() {
    let mut document = orders();
    let enabled = manifest_with("[agents]\nenabled = true\n");
    assert!(prepare(&mut document, Some(&enabled)).unwrap().is_empty());
    assert_eq!(
        document["paths"]["/orders"]["get"][X_FERRUM_MCP],
        json!({ "expose": true, "annotations": { "readOnlyHint": true } })
    );

    let mut document = orders();
    document[X_FERRUM_MCP] = json!(true);
    let list = &mut document["paths"]["/orders"]["get"];
    let list = list.as_object_mut().unwrap();
    list.remove("summary");
    list.remove("operationId");
    let error: AgentToolError = prepare(&mut document, None).unwrap_err();
    let rendered = error.to_string();
    assert!(
        rendered.starts_with("invalid AI-agent tool metadata (x-ferrum-mcp):\n  - "),
        "{rendered}"
    );
    assert_problem(
        &error.0,
        "paths./orders.get is exposed to agents but has no operationId",
    );
    assert_problem(
        &error.0,
        "paths./orders.get is exposed to agents but has no description",
    );

    // Without a document-level extension nothing is published, so only the
    // shapes are checked.
    document[X_FERRUM_MCP] = Value::Null;
    assert!(lint(&document, None).is_empty());
}

#[test]
fn edge_default_selection_publishes_every_get_and_is_checked() {
    // `x-ferrum-mcp: true` written by hand, as Edge reads it: every GET is
    // selected, and the DELETE is not.
    let mut document = orders();
    document[X_FERRUM_MCP] = json!(true);
    assert!(lint(&document, None).is_empty());
    let get = &mut document["paths"]["/orders/{id}"]["get"];
    get.as_object_mut().unwrap().remove("summary");
    assert_problem(
        &lint(&document, None),
        "paths./orders/{id}.get is exposed to agents but has no description",
    );
}

#[test]
fn state_changing_operations_need_an_explicit_opt_in() {
    let mut document = orders();
    document["paths"]["/orders/{id}"]["delete"]["tags"] = json!(["orders"]);
    document[X_FERRUM_MCP] = json!({ "include": { "tags": ["orders"] } });
    assert_problem(
        &lint(&document, None),
        "paths./orders/{id}.delete changes state and is selected only by tag",
    );

    // Naming the operation, or declaring it, is explicit.
    document[X_FERRUM_MCP] = json!({ "include": { "operations": ["cancel_order"] } });
    assert!(lint(&document, None).is_empty());
    document[X_FERRUM_MCP] = json!({ "include": { "tags": ["orders"] } });
    document["paths"]["/orders/{id}"]["delete"][X_FERRUM_MCP] = json!({ "expose": true });
    assert!(lint(&document, None).is_empty());
}

#[test]
fn head_options_and_trace_cannot_be_exposed() {
    let mut document = orders();
    let probe = operation("probe_orders", json!({ "expose": true }));
    document["paths"]["/orders"]["head"] = probe;
    document[X_FERRUM_MCP] = json!(true);
    assert_problem(
        &lint(&document, None),
        "paths./orders.head cannot be exposed to agents",
    );

    // Selected by a tag, too.
    let mut document = orders();
    let mut probe = operation("probe_orders", Value::Null);
    probe["tags"] = json!(["orders"]);
    document["paths"]["/orders"]["options"] = probe;
    document[X_FERRUM_MCP] = json!({ "include": { "tags": ["orders"] } });
    assert_problem(
        &lint(&document, None),
        "paths./orders.options cannot be exposed to agents",
    );
}

#[test]
fn annotations_may_only_state_more_risk() {
    let mut document = orders();
    document[X_FERRUM_MCP] = json!(true);
    let create = json!({ "expose": true, "annotations": { "readOnlyHint": true } });
    document["paths"]["/orders"]["post"] = operation("create_order", create);
    let cancel = json!({ "expose": true, "annotations": { "destructiveHint": false } });
    document["paths"]["/orders/{id}"]["delete"] = operation("cancel_order", cancel);
    let problems = lint(&document, None);
    assert_problem(
        &problems,
        "paths./orders.post changes state but claims `readOnlyHint: true`",
    );
    assert_problem(
        &problems,
        "paths./orders/{id}.delete is a DELETE but claims `destructiveHint: false`",
    );

    // Stating more risk than the default is always allowed.
    let get = json!({ "expose": true, "annotations": { "readOnlyHint": false } });
    document["paths"]["/orders"]["get"] = operation("list_orders", get);
    let create = json!({ "expose": true, "annotations": { "destructiveHint": true } });
    document["paths"]["/orders"]["post"] = operation("create_order", create);
    let cancel = json!({ "expose": true, "annotations": { "idempotentHint": true } });
    document["paths"]["/orders/{id}"]["delete"] = operation("cancel_order", cancel);
    assert!(lint(&document, None).is_empty());

    let title = "t".repeat(MAX_TEXT_BYTES + 1);
    let get = json!({ "expose": true, "annotations": { "title": title } });
    document["paths"]["/orders"]["get"] = operation("list_orders", get);
    assert_problem(&lint(&document, None), "is longer than 8192 bytes");
}

#[test]
fn a_selection_without_include_is_a_warning() {
    // Hand-written `x-ferrum-mcp: true` publishes every GET, including the
    // undeclared `get_order`: valid for Edge, so a warning, not a problem.
    let mut document = orders();
    document[X_FERRUM_MCP] = json!(true);
    assert!(lint(&document, None).is_empty());
    let found = warnings(&document);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("paths./orders/{id}.get"), "{found:?}");
    assert!(!found[0].contains("paths./orders.get"), "{found:?}");

    let mut stamped = orders();
    let enabled = manifest_with("[agents]\nenabled = true\n");
    assert!(prepare(&mut stamped, Some(&enabled)).unwrap().is_empty());
    document[X_FERRUM_MCP] = json!({ "include": { "tags": ["orders"] } });
    assert!(warnings(&document).is_empty());
    document[X_FERRUM_MCP] = json!(false);
    assert!(warnings(&document).is_empty());
}

#[test]
fn request_bodies_must_be_json() {
    let mut document = orders();
    document["components"] = json!({
        "requestBodies": {
            "Order": { "required": true, "content": { "application/vnd.order+json": {} } },
            "Upload": { "content": { "multipart/form-data": {} } }
        }
    });
    document["paths"]["/orders"]["post"] = operation("create_order", json!({ "expose": true }));
    let body = &mut document["paths"]["/orders"]["post"]["requestBody"];
    *body = json!({ "$ref": "#/components/requestBodies/Order" });
    document[X_FERRUM_MCP] = json!(true);
    assert!(lint(&document, None).is_empty(), "+json is JSON");

    let body = &mut document["paths"]["/orders"]["post"]["requestBody"];
    *body = json!({ "$ref": "#/components/requestBodies/Upload" });
    assert_problem(
        &lint(&document, None),
        "paths./orders.post takes a request body with no JSON media type",
    );
    let body = &mut document["paths"]["/orders"]["post"]["requestBody"];
    *body = json!({ "$ref": "#/components/requestBodies/Missing" });
    assert_problem(&lint(&document, None), "does not resolve");
}

#[test]
fn selection_is_bounded() {
    let mut paths = serde_json::Map::new();
    for index in 0..=MAX_TOOLS {
        let get = operation(&format!("r{index}"), Value::Null);
        paths.insert(format!("/r{index}"), json!({ "get": get }));
    }
    let mut document = json!({ "paths": paths, X_FERRUM_MCP: true });
    assert_problem(&lint(&document, None), "selects 257 operations");

    document[X_FERRUM_MCP] = json!({ "include": { "operations": ["none_of_these"] } });
    assert_problem(&lint(&document, None), "selects no operation");
}

#[test]
fn tool_names_are_valid_and_unique() {
    let mut document = orders();
    document[X_FERRUM_MCP] = json!(true);
    let get = &mut document["paths"]["/orders/{id}"]["get"];
    get[X_FERRUM_MCP] = json!({ "name": "list_orders" });
    let duplicate = "both produce the tool name \"list_orders\"";
    assert_problem(&lint(&document, None), duplicate);

    let get = &mut document["paths"]["/orders/{id}"]["get"];
    get[X_FERRUM_MCP] = json!({ "name": "get order" });
    assert_problem(&lint(&document, None), "name` must be 1-128 characters");

    // Edge's slug: a run of other characters becomes one `_`.
    let get = &mut document["paths"]["/orders/{id}"]["get"];
    get[X_FERRUM_MCP] = Value::Null;
    get["operationId"] = json!("list orders");
    document["paths"]["/orders"]["get"]["operationId"] = json!("list__orders");
    assert_problem(&lint(&document, None), duplicate);
}

#[test]
fn extensions_are_closed_like_edge() {
    let mut document = orders();
    document[X_FERRUM_MCP] = json!({
        "enabled": true,
        "namespace": "orders api",
        "include": { "operation": ["list_orders"] },
        "limits": { "max_request_body_bytes": 0, "max_body": 1 },
        "forward_request_headers": "x-api-version",
        "endpoints": {}
    });
    document["paths"]["/orders"]["get"][X_FERRUM_MCP] = json!({
        "expose": "yes",
        "readOnly": true,
        "annotations": { "readOnlyHint": "true", "dangerous": true }
    });
    let problems = lint(&document, None);
    for expected in [
        "`x-ferrum-mcp` has the unknown key \"endpoints\"",
        "`x-ferrum-mcp.namespace` must be",
        "`x-ferrum-mcp.include` has the unknown key \"operation\"",
        "`x-ferrum-mcp.limits.max_request_body_bytes` must be a positive integer",
        "`x-ferrum-mcp.limits` has the unknown key \"max_body\"",
        "`x-ferrum-mcp.forward_request_headers` must be an array",
        "`paths./orders.get.x-ferrum-mcp.expose` must be a boolean",
        "`paths./orders.get.x-ferrum-mcp` has the unknown key \"readOnly\"",
        "`paths./orders.get.x-ferrum-mcp.annotations.readOnlyHint` has the wrong type",
        "`paths./orders.get.x-ferrum-mcp.annotations` has the unknown key \"dangerous\"",
    ] {
        assert_problem(&problems, expected);
    }
    // `enabled: false` publishes nothing; operation shapes are still checked.
    document[X_FERRUM_MCP] = json!({ "enabled": false });
    let problems = lint(&document, None);
    assert_problem(&problems, "expose` must be a boolean");
    assert!(
        !problems.iter().any(|p| p.contains("namespace")),
        "{problems:?}"
    );
}

#[test]
fn disabled_document_subtrees_are_not_deeply_checked() {
    let malformed = json!({
        "enabled": false,
        "namespace": 17,
        "endpoint": "not-an-object",
        "include": 5,
        "limits": { "max_request_body_bytes": "wrong-type" },
        "forward_request_headers": 7
    });
    let mut document = orders();
    document[X_FERRUM_MCP] = malformed.clone();
    // Disabled: the top-level closed keys and `enabled`'s type run, but the
    // other document subtrees are not validated, so the wrong types pass.
    let problems = lint(&document, None);
    assert!(problems.is_empty(), "{problems:?}");

    // A disabled document still enforces the document-level closed keys.
    document[X_FERRUM_MCP] = json!({ "enabled": false, "endpoints": {} });
    assert_problem(&lint(&document, None), "has the unknown key \"endpoints\"");

    // Enabled: those subtrees are validated.
    let mut enabled = malformed;
    enabled["enabled"] = json!(true);
    document[X_FERRUM_MCP] = enabled;
    let problems = lint(&document, None);
    for expected in [
        "`x-ferrum-mcp.endpoint` must be an object",
        "`x-ferrum-mcp.namespace` must be 1-64 characters",
        "`x-ferrum-mcp.include` must be an object with operations and/or tags",
        "`x-ferrum-mcp.limits.max_request_body_bytes` must be a positive integer",
        "`x-ferrum-mcp.forward_request_headers` must be an array",
    ] {
        assert_problem(&problems, expected);
    }
}

#[test]
fn the_endpoint_stays_under_the_public_path_and_clear_of_operations() {
    let mut document = orders();
    document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/elsewhere/mcp" } });
    assert_problem(
        &lint(&document, Some("/shop")),
        "is not under api.public_path \"/shop\"",
    );
    document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/shop/orders" } });
    assert_problem(
        &lint(&document, Some("/shop")),
        "paths./orders.get is served at \"/shop/orders\", inside the MCP endpoint",
    );
    // Edge serves the key `/` at the public path as written.
    document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/shop" } });
    document["paths"]["/"] = json!({ "get": operation("root", Value::Null) });
    for public_path in ["/shop", "/shop/"] {
        assert_problem(
            &lint(&document, Some(public_path)),
            &format!("paths./.get is served at {public_path:?}, inside the MCP endpoint"),
        );
    }
    // The default endpoint is the public path plus `/mcp`.
    document[X_FERRUM_MCP] = json!(true);
    document["paths"]["/mcp/tools"] = json!({ "get": operation("tools", Value::Null) });
    assert_problem(&lint(&document, Some("/shop/")), "inside the MCP endpoint");
}

#[test]
fn validation_and_tools_cannot_share_a_document() {
    let mut document = orders();
    document[X_FERRUM_MCP] = json!(true);
    document["x-ferrum-validate"] = json!(true);
    assert_problem(
        &lint(&document, None),
        "cannot be combined with `x-ferrum-validate`",
    );
}

#[test]
fn manifest_agents_section_is_validated() {
    for (agents, expected) in [
        (
            "endpoint_path = \"/other/mcp\"",
            "endpoint_path must be below",
        ),
        ("endpoint_path = \"/shop\"", "endpoint_path must be below"),
        (
            "endpoint_path = \"/shop/../mcp\"",
            "endpoint_path must be a literal",
        ),
        ("namespace = \"orders api\"", "agents.namespace"),
        ("namespace = \"\"", "agents.namespace"),
    ] {
        let text = format!("{MANIFEST}[agents]\nenabled = true\n{agents}\n");
        let error = ServiceManifest::from_toml(&text).unwrap_err().to_string();
        assert!(error.contains(expected), "{agents}: {error}");
    }
    let unknown = format!("{MANIFEST}[agents]\nenabled = true\nread_only = true\n");
    assert!(ServiceManifest::from_toml(&unknown).is_err());
    let agents = manifest_with("[agents]\n").agents.unwrap();
    assert!(!agents.enabled, "off unless enabled");
}

/// Paths that alias one Path Item share its operations: each operation is
/// parsed and checked once, so its problems are reported once and the work
/// does not grow with the alias count times the size of what is shared.
#[test]
fn aliased_operations_are_checked_once() {
    let unknown_key = "k".repeat(4096);
    let mut paths = serde_json::Map::new();
    for index in 0..2000 {
        paths.insert(
            format!("/alias{index}"),
            json!({ "$ref": "#/components/pathItems/Shared" }),
        );
    }
    let mut document = json!({
        "paths": paths,
        "components": { "pathItems": { "Shared": {
            "get": {
                "operationId": "shared",
                "description": "d".repeat(1024 * 1024),
                X_FERRUM_MCP: { unknown_key.as_str(): true }
            },
            "post": { "operationId": "shared_post", X_FERRUM_MCP: { "expose": true } }
        } } }
    });
    // Disabled publication still checks the per-operation extension, once.
    let problems = lint(&document, None);
    let unknown: Vec<_> = problems
        .iter()
        .filter(|problem| problem.contains("has the unknown key"))
        .collect();
    assert_eq!(unknown.len(), 1, "{problems:#?}");

    document[X_FERRUM_MCP] = json!(true);
    let problems = lint(&document, None);
    let undocumented = problems
        .iter()
        .filter(|problem| problem.contains("has no description"))
        .count();
    assert_eq!(undocumented, 1, "the shared POST is reported once");
    // Each alias is still its own Edge operation: the selection count and
    // tool-name uniqueness see every path.
    assert_problem(&problems, "selects 4000 operations");
    assert_problem(&problems, "both produce the tool name \"shared\"");
}

/// `$ref` chains are followed once however many paths share them, with the
/// same hop limit wherever a path enters the chain.
#[test]
fn shared_reference_chains_resolve_consistently() {
    // c1 -> c2 -> ... -> c16 -> Item. A path naming c2 takes sixteen hops
    // to reach Item, which is refused; one naming c3 takes fifteen.
    let mut components = serde_json::Map::new();
    for index in 1..16 {
        components.insert(
            format!("c{index}"),
            json!({ "$ref": format!("#/components/pathItems/c{}", index + 1) }),
        );
    }
    components.insert(
        "c16".to_owned(),
        json!({ "$ref": "#/components/pathItems/Item" }),
    );
    components.insert(
        "Item".to_owned(),
        json!({ "get": operation("item", json!({ "expose": true })) }),
    );
    components.insert(
        "Loop".to_owned(),
        json!({ "$ref": "#/components/pathItems/Loop" }),
    );
    let long = "x".repeat(10_000);
    let document = |first: &str| {
        let mut paths = serde_json::Map::new();
        // Visited first, so a shorter walk is never answered from a longer
        // one's memo, and the other way round.
        paths.insert("/a".to_owned(), json!({ "$ref": first }));
        paths.insert(
            "/b-long".to_owned(),
            json!({ "$ref": "#/components/pathItems/c2" }),
        );
        paths.insert(
            "/c-short".to_owned(),
            json!({ "$ref": "#/components/pathItems/c3" }),
        );
        paths.insert(
            "/d-loop".to_owned(),
            json!({ "$ref": "#/components/pathItems/Loop" }),
        );
        paths.insert(
            "/e-missing".to_owned(),
            json!({ "$ref": format!("#/components/pathItems/{long}") }),
        );
        json!({
            X_FERRUM_MCP: { "include": { "operations": ["item"] } },
            "paths": paths,
            "components": { "pathItems": components.clone() }
        })
    };
    for first in [
        "#/components/pathItems/c2",
        "#/components/pathItems/c3",
        "#/components/pathItems/Item",
    ] {
        let problems = lint(&document(first), None);
        assert_problem(
            &problems,
            "paths./b-long: has a $ref chain longer than 16 hops",
        );
        assert!(
            !problems.iter().any(|p| p.starts_with("paths./c-short:")),
            "{first}: {problems:#?}"
        );
        assert_problem(
            &problems,
            "paths./d-loop: has a $ref chain longer than 16 hops",
        );
        let missing = problems
            .iter()
            .find(|p| p.starts_with("paths./e-missing:"))
            .unwrap();
        assert!(missing.contains("does not resolve"), "{missing}");
        assert!(missing.len() < 200, "the reference is shortened: {missing}");
    }
}

/// Many distinct referenced Path Items are each filled once.
#[test]
fn many_referenced_path_items_are_filled() {
    let mut paths = serde_json::Map::new();
    let mut items = serde_json::Map::new();
    for index in 0..20_000 {
        paths.insert(
            format!("/r{index}"),
            json!({ "$ref": format!("#/components/pathItems/i{index}") }),
        );
        items.insert(
            format!("i{index}"),
            json!({ "get": { X_FERRUM_MCP: true } }),
        );
    }
    paths.insert(
        "/again".to_owned(),
        json!({ "$ref": "#/components/pathItems/i0" }),
    );
    let mut document = json!({ "paths": paths, "components": { "pathItems": items } });
    fill_default_annotations(&mut document);
    for index in [0, 19_999] {
        assert_eq!(
            document["components"]["pathItems"][format!("i{index}")]["get"][X_FERRUM_MCP],
            json!({ "expose": true, "annotations": { "readOnlyHint": true } })
        );
    }
}

/// Problems echo bounded excerpts of what they name and stop at
/// `MAX_PROBLEMS`, so a long path with many unknown keys cannot make the
/// report grow with their product.
#[test]
fn problem_reports_are_bounded() {
    let path = format!("/{}", "p".repeat(1024 * 1024));
    let mut extension = serde_json::Map::new();
    for index in 0..10_000 {
        extension.insert(format!("unknown{index}"), json!(true));
    }
    let document = json!({
        "paths": { path.as_str(): { "get": { X_FERRUM_MCP: extension } } }
    });
    let problems = lint(&document, None);
    // Wrong-typed annotation and limit keys are echoed shortened too.
    let long_key = "k".repeat(1024 * 1024);
    let typed = json!({
        X_FERRUM_MCP: { "limits": { long_key.as_str(): "x" } },
        "paths": { "/a": { "get": {
            "operationId": "a",
            "summary": "A.",
            X_FERRUM_MCP: { "annotations": { long_key.as_str(): null } }
        } } }
    });
    let typed_problems = lint(&typed, None);
    assert!(typed_problems.len() >= 3, "{typed_problems:?}");
    assert!(
        typed_problems.iter().all(|problem| problem.len() < 1024),
        "{:?}",
        typed_problems.iter().map(String::len).collect::<Vec<_>>()
    );
    assert_eq!(problems.len(), MAX_PROBLEMS + 1, "{:?}", problems.last());
    assert!(problems.iter().all(|problem| problem.len() < 1024));
    assert_eq!(
        problems.last().map(String::as_str),
        Some("9900 further problems not listed")
    );
}

/// A request body shared by many operations is checked for a JSON media type
/// once: the verdict is kept per body. Rescanning its 100,000 media types for
/// each of 4,000 operations would take far longer than the bound.
#[test]
fn shared_request_bodies_are_checked_once() {
    let mut content = serde_json::Map::new();
    for index in 0..100_000 {
        content.insert(format!("text/x-{index}"), json!({}));
    }
    let mut paths = serde_json::Map::new();
    for index in 0..4_000 {
        let mut post = operation(&format!("p{index}"), json!({ "expose": true }));
        post["requestBody"] = json!({ "$ref": "#/components/requestBodies/Shared" });
        paths.insert(format!("/p{index}"), json!({ "post": post }));
    }
    let document = json!({
        X_FERRUM_MCP: true,
        "paths": paths,
        "components": { "requestBodies": { "Shared": { "content": content } } }
    });
    let started = std::time::Instant::now();
    let problems = lint(&document, None);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    assert_problem(&problems, "takes a request body with no JSON media type");
}

/// The endpoint overlap check compares a long shared public path once, not
/// once per selected operation: 50,000 operations under a 200 KiB public
/// path would otherwise copy it 50,000 times.
#[test]
fn a_long_public_path_is_compared_once() {
    let public = format!("/{}", "p".repeat(200 * 1024));
    let mut paths = serde_json::Map::new();
    for index in 0..50_000 {
        paths.insert(
            format!("/r{index}"),
            json!({ "get": operation(&format!("r{index}"), Value::Null) }),
        );
    }
    paths.insert(
        "/mcp/x".to_owned(),
        json!({ "get": operation("x", Value::Null) }),
    );
    let document = json!({ X_FERRUM_MCP: true, "paths": paths });
    let started = std::time::Instant::now();
    let problems = lint(&document, Some(&public));
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    assert_problem(&problems, "selects 50001 operations");
    assert_problem(&problems, "paths./mcp/x.get is served at");
    assert!(problems.iter().all(|problem| problem.len() < 2048));
}

/// Many paths sharing one unresolvable reference keep only the listed
/// problems, each bounded.
#[test]
fn unresolved_aliases_are_reported_within_the_cap() {
    let missing = format!("#/{}", "m".repeat(1024));
    let mut paths = serde_json::Map::new();
    for index in 0..100_000 {
        paths.insert(format!("/a{index}"), json!({ "$ref": missing }));
    }
    let document = json!({ X_FERRUM_MCP: true, "paths": paths });
    let problems = lint(&document, None);
    assert!(problems.len() <= MAX_PROBLEMS + 2, "{}", problems.len());
    assert!(problems.iter().all(|problem| problem.len() < 1024));
    assert!(
        problems
            .iter()
            .any(|problem| problem.ends_with("further problems not listed"))
    );
}

fn problems_about(problems: &[String], topic: &str) -> Vec<String> {
    problems
        .iter()
        .filter(|problem| problem.contains(topic))
        .cloned()
        .collect()
}

/// Edge's bridge ceilings (`mcp_openapi_bridge.rs` `MAX_BRIDGE_BODY_LIMIT`,
/// `MAX_BRIDGE_ERROR_EXCERPT_LIMIT`): at the ceiling is accepted, one past
/// it is refused, as `POST /api-specs` would (#312).
#[test]
fn limits_are_held_to_edges_ceilings() {
    use ferrum_alloy_edge::agents::{MAX_BODY_LIMIT_BYTES, MAX_ERROR_EXCERPT_LIMIT_BYTES};
    assert_eq!(MAX_BODY_LIMIT_BYTES, 16_777_216);
    assert_eq!(MAX_ERROR_EXCERPT_LIMIT_BYTES, 65_536);
    let mut document = orders();
    document[X_FERRUM_MCP] = json!({ "limits": {
        "max_request_body_bytes": MAX_BODY_LIMIT_BYTES,
        "max_response_body_bytes": MAX_BODY_LIMIT_BYTES,
        "max_structured_content_bytes": MAX_BODY_LIMIT_BYTES,
        "max_error_excerpt_bytes": MAX_ERROR_EXCERPT_LIMIT_BYTES,
    } });
    let problems = lint(&document, Some("/shop"));
    assert!(
        problems_about(&problems, "limits").is_empty(),
        "{problems:?}"
    );

    document[X_FERRUM_MCP] = json!({ "limits": {
        "max_request_body_bytes": MAX_BODY_LIMIT_BYTES + 1,
        "max_response_body_bytes": u64::MAX,
        "max_structured_content_bytes": MAX_BODY_LIMIT_BYTES + 1,
        "max_error_excerpt_bytes": MAX_ERROR_EXCERPT_LIMIT_BYTES + 1,
    } });
    let problems = lint(&document, Some("/shop"));
    for expected in [
        "`x-ferrum-mcp.limits.max_request_body_bytes` must be between 1 and 16777216",
        "`x-ferrum-mcp.limits.max_response_body_bytes` must be between 1 and 16777216",
        "`x-ferrum-mcp.limits.max_structured_content_bytes` must be between 1 and 16777216",
        "`x-ferrum-mcp.limits.max_error_excerpt_bytes` must be between 1 and 65536",
    ] {
        assert_problem(&problems, expected);
    }
}

/// Edge `parse_forward_request_headers`: at most 32 valid header names,
/// none of them reserved, in any letter case or with `_` for `-` (#312).
#[test]
fn forwarded_request_headers_follow_edges_rules() {
    use ferrum_alloy_edge::agents::MAX_FORWARDED_REQUEST_HEADERS;
    // `x-api-key` is not reserved by Edge's bridge (Edge main
    // `RESERVED_BRIDGE_HEADER_NAMES`, `MCP_CLIENT_CREDENTIAL_HEADERS` is
    // only authorization, cookie, proxy-authorization), so the export, which
    // follows Edge, accepts it (dsf F2).
    let mut document = orders();
    document[X_FERRUM_MCP] = json!({
        "forward_request_headers": ["x-api-version", "X-Tenant", "accept-language", "x-api-key"]
    });
    let problems = lint(&document, Some("/shop"));
    assert!(
        problems_about(&problems, "forward_request_headers").is_empty(),
        "{problems:?}"
    );

    let reserved = [
        "Authorization",
        "cookie",
        "Host",
        "content-length",
        "Transfer-Encoding",
        "Mcp-Session-Id",
        "X-Consumer-Username",
        "x_consumer_role",
        "X-Authenticated-Identity",
        "x-geo-country",
        "X_Forwarded_For",
        "x-ferrum-anything",
        "traceparent",
        "Range",
        "x-http-method-override",
        "proxy-connection",
        "x-grpc-web-mode",
    ];
    document[X_FERRUM_MCP] = json!({ "forward_request_headers": reserved });
    let problems = lint(&document, Some("/shop"));
    for (index, name) in reserved.iter().enumerate() {
        assert_problem(
            &problems,
            &format!(
                "forward_request_headers[{index}]` \"{name}\" names a reserved request header"
            ),
        );
    }

    document[X_FERRUM_MCP] =
        json!({ "forward_request_headers": ["x api", "x-ok", "", "caf\u{e9}"] });
    let problems = lint(&document, Some("/shop"));
    assert_problem(
        &problems,
        "forward_request_headers[0]` \"x api\" is not a valid HTTP header name",
    );
    assert_problem(
        &problems,
        "forward_request_headers[2]` \"\" is not a valid HTTP header name",
    );
    assert_problem(&problems, "forward_request_headers[3]`");
    assert!(
        !problems
            .iter()
            .any(|problem| problem.contains("forward_request_headers[1]")),
        "{problems:?}"
    );

    let many: Vec<String> = (0..=MAX_FORWARDED_REQUEST_HEADERS)
        .map(|index| format!("x-app-{index}"))
        .collect();
    document[X_FERRUM_MCP] = json!({ "forward_request_headers": many });
    assert_problem(
        &lint(&document, Some("/shop")),
        "lists 33 names; Edge forwards at most 32",
    );
}

/// Edge's `mcp_gateway` reserves its endpoint and subtree ASCII
/// case-insensitively, percent-encoded suffixes included, so a case variant
/// of the endpoint path is shadowed at runtime (#312).
#[test]
fn the_endpoint_overlap_ignores_ascii_case_like_edge() {
    for (path, shadowed) in [
        ("/MCP/status", true),
        ("/Mcp", true),
        ("/mcp%2Fstatus", true),
        ("/MCPX", false),
        ("/status/mcp", false),
    ] {
        let mut document = orders();
        document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/shop/mcp" } });
        document["paths"][path] = json!({ "get": operation("probe", Value::Null) });
        let problems = lint(&document, Some("/shop"));
        let found = problems
            .iter()
            .any(|problem| problem.contains("inside the MCP endpoint"));
        assert_eq!(found, shadowed, "{path}: {problems:?}");
    }
    // A case variant of the public path itself is inside an endpoint at it.
    let mut document = orders();
    document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/SHOP" } });
    assert_problem(&lint(&document, Some("/shop")), "inside the MCP endpoint");
}

/// Edge's `mcp_gateway` answers every request inside its endpoint scope,
/// so the overlap check covers operations hidden from agents too: a REST
/// route there would stop reaching the service (sol F3).
#[test]
fn the_endpoint_must_not_shadow_operations_hidden_from_agents() {
    for (label, extension, hidden) in [
        (
            "expose false",
            json!({ "include": { "operations": ["list_orders"] } }),
            json!({ "expose": false }),
        ),
        (
            "left out of include",
            json!({ "include": { "operations": ["list_orders"] } }),
            Value::Null,
        ),
    ] {
        let mut document = orders();
        document[X_FERRUM_MCP] = extension;
        document["paths"]["/MCP/status"] = json!({ "get": operation("status", hidden) });
        let problems = lint(&document, Some("/shop"));
        assert_problem(
            &problems,
            "paths./MCP/status.get is served at \"/shop/MCP/status\", inside the MCP endpoint",
        );
        assert!(
            !problems
                .iter()
                .any(|problem| problem.contains("paths./orders.get is served")),
            "{label}: {problems:?}"
        );
    }
    // A mutating route in the scope counts too, tool or not.
    let mut document = orders();
    document[X_FERRUM_MCP] = json!({ "include": { "operations": ["list_orders"] } });
    document["paths"]["/mcp"] = json!({ "delete": operation("purge", Value::Null) });
    assert_problem(
        &lint(&document, Some("/shop")),
        "paths./mcp.delete is served at \"/shop/mcp\", inside the MCP endpoint",
    );
}

/// Edge's admission after ferrum-edge #7410 (`path_template_may_enter_endpoint_scope`):
/// a path parameter stands for any value, literals compare canonically, and
/// every effective server base counts, so the export refuses what Edge
/// refuses.
#[test]
fn the_endpoint_overlap_follows_edges_template_aware_admission() {
    for (path, shadowed) in [
        ("/{name}/status", true),
        ("/mcp{suffix}", true),
        ("/{section}", true),
        ("/%6d%63p", true),
        ("/v{n}", false),
        ("/{name}x", false),
        ("/status/{name}", false),
    ] {
        let mut document = orders();
        document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/shop/mcp" } });
        document["paths"][path] = json!({ "get": operation("probe", Value::Null) });
        let found = lint(&document, Some("/shop"))
            .iter()
            .any(|problem| problem.contains("inside the MCP endpoint"));
        assert_eq!(found, shadowed, "{path}");
    }

    // Path Item and operation `servers` move an operation under their base,
    // variables taking their defaults; root `servers` count as written too.
    for place in ["item", "operation", "root"] {
        let mut document = orders();
        document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/shop/mcp" } });
        let servers = json!([
            { "url": "/" },
            { "url": "https://api.example.com/{area}/", "variables": { "area": { "default": "mcp" } } }
        ]);
        let mut item = json!({ "get": operation("status", Value::Null) });
        match place {
            "item" => item["servers"] = servers,
            "operation" => item["get"]["servers"] = servers,
            _ => document["servers"] = servers,
        }
        document["paths"]["/status"] = item;
        assert_problem(
            &lint(&document, Some("/shop")),
            "paths./status.get is served at \"/shop/mcp/status\", inside the MCP endpoint",
        );
    }

    // Edge refuses an embedded `mcp_gateway` whose `endpoint.path` differs
    // from the validated `x-ferrum-mcp` endpoint.
    let mut document = orders();
    document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/shop/mcp" } });
    document["x-ferrum-plugins"] = json!([
        { "plugin_name": "mcp_gateway", "config": { "endpoint": { "path": "/shop/orders" } } }
    ]);
    assert_problem(
        &lint(&document, Some("/shop")),
        "embedded in `x-ferrum-plugins` sets `endpoint.path` \"/shop/orders\"",
    );
    document["x-ferrum-plugins"] = json!([
        { "plugin_name": "mcp_gateway", "config": { "endpoint": { "path": "/shop/mcp", "protocol_versions": ["2025-06-18"] } } }
    ]);
    assert!(
        !lint(&document, Some("/shop"))
            .iter()
            .any(|problem| problem.contains("x-ferrum-plugins")),
    );
}

/// A server variable is replaced once, by its default as written: a default
/// that names other variables is a problem, as in Edge, and is not expanded.
#[test]
fn server_variables_are_replaced_once() {
    let mut variables = serde_json::Map::new();
    for level in 0..12 {
        let default = format!("{{v{:02}}}", level + 1).repeat(10);
        variables.insert(format!("v{level:02}"), json!({ "default": default }));
    }
    variables.insert("v12".to_owned(), json!({ "default": "x" }));
    let servers = json!([{ "url": "/{v00}", "variables": variables }]);
    for (place, expected) in [
        ("root", "servers[0].variables.v00.default contains"),
        (
            "item",
            "paths./status.servers[0].variables.v00.default contains",
        ),
        (
            "operation",
            "paths./status.get.servers[0].variables.v00.default contains",
        ),
    ] {
        let mut document = orders();
        document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/shop/mcp" } });
        let mut item = json!({ "get": operation("status", Value::Null) });
        match place {
            "item" => item["servers"] = servers.clone(),
            "operation" => item["get"]["servers"] = servers.clone(),
            _ => document["servers"] = servers.clone(),
        }
        document["paths"]["/status"] = item;
        let problems = lint(&document, Some("/shop"));
        assert_problem(&problems, expected);
        assert!(problems.iter().all(|problem| problem.len() < 1024));
    }

    // Every use of a variable takes the default, and a name without one
    // stays a placeholder that can spell anything.
    for (url, served) in [
        ("/{a}{b}{a}", Some("/shop/mcpm/status")),
        ("/{b}{a}", None),
        ("/{unknown}", Some("/shop/{unknown}/status")),
    ] {
        let mut document = orders();
        document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/shop/mcpm" } });
        document["paths"]["/status"] = json!({
            "servers": [{
                "url": url,
                "variables": { "a": { "default": "m" }, "b": { "default": "cp" } }
            }],
            "get": operation("status", Value::Null)
        });
        let found = problems_about(&lint(&document, Some("/shop")), "inside the MCP endpoint");
        match served {
            Some(served) => assert_problem(&found, &format!("is served at {served:?}")),
            None => assert!(found.is_empty(), "{url}: {found:?}"),
        }
    }
}

/// One server URL is held to 2,048 bytes, as written and once its variables are
/// replaced, and all of a document's to 16 MiB once they are replaced.
#[test]
fn expanded_server_urls_are_bounded() {
    let with_servers = |servers: Value| {
        let mut document = orders();
        document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/shop/mcp" } });
        document["paths"]["/status"] = json!({
            "servers": servers,
            "get": operation("status", Value::Null)
        });
        lint(&document, Some("/shop"))
    };
    let server = |uses: usize, default: usize, suffix: usize| {
        json!({
            "url": format!("/{}/{suffix}", "{a}".repeat(uses)),
            "variables": { "a": { "default": "d".repeat(default) } }
        })
    };
    // `/`, the default and `/0`: exactly the limit, then one byte more.
    assert_eq!(with_servers(json!([server(1, 2_045, 0)])), [""; 0]);
    let problems = with_servers(json!([server(1, 2_046, 0)]));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_problem(
        &problems,
        "paths./status.servers[0].url is longer than 2048 bytes",
    );
    assert_problem(
        &with_servers(json!([server(600, 100_000, 0)])),
        "paths./status.servers[0].url is longer than 2048 bytes",
    );
    // The URL as written counts too: 681 or 682 times `{a}` with `/` and `/0`
    // around it are 2,046 and 2,049 bytes, and both expand to fewer.
    assert_eq!(with_servers(json!([server(681, 1, 0)])), [""; 0]);
    assert_problem(
        &with_servers(json!([server(682, 1, 0)])),
        "paths./status.servers[0].url is longer than 2048 bytes",
    );

    // The limit needs no public path, and holds for a list no operation uses.
    let too_long = json!([{ "url": format!("/{}", "a".repeat(2_048)) }]);
    for public_path in [None, Some("/shop")] {
        let mut document = orders();
        document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "/shop/mcp" } });
        assert_eq!(lint(&document, public_path), [""; 0]);
        document["servers"] = too_long.clone();
        document["paths"]["/status"] = json!({
            "servers": too_long,
            "get": operation("status", Value::Null)
        });
        document["paths"]["/status"]["get"]["servers"] = json!([{ "url": "/" }]);
        document["paths"]["/empty"] = json!({ "servers": too_long });
        let problems = lint(&document, public_path);
        assert_eq!(problems.len(), 3, "{problems:?}");
        for at in ["servers", "paths./status.servers", "paths./empty.servers"] {
            assert_problem(&problems, &format!("{at}[0].url is longer than 2048 bytes"));
        }
    }

    // About 2,000 bytes each: 8,000 fit into the total, 8,800 do not.
    let many = |count: usize| -> Value { (0..count).map(|i| server(20, 100, i)).collect() };
    assert_eq!(with_servers(many(8_000)), [""; 0]);
    let problems = with_servers(many(8_800));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_problem(
        &problems,
        "`servers` URLs are longer than 16777216 bytes together",
    );
}

/// Paths that alias one Path Item share its `servers`: the list is read once,
/// so its problems are reported once, and comparing every alias under every
/// base stops at a limit.
#[test]
fn aliased_servers_are_read_once_and_compared_within_a_limit() {
    let document = |aliases: usize, servers: Vec<Value>| {
        let mut paths = serde_json::Map::new();
        for index in 0..aliases {
            paths.insert(
                format!("/alias{index}"),
                json!({ "$ref": "#/components/pathItems/Shared" }),
            );
        }
        json!({
            X_FERRUM_MCP: { "include": { "operations": ["shared"] } },
            "paths": paths,
            "components": { "pathItems": { "Shared": {
                "servers": servers,
                "get": { "operationId": "shared", "description": "d" }
            } } }
        })
    };
    let bases = |count: usize| -> Vec<Value> {
        (0..count)
            .map(|index| json!({ "url": format!("/b{index}") }))
            .collect()
    };

    let mut servers = bases(10);
    servers.push(json!({ "url": "/{a}", "variables": { "a": { "default": "{b}" } } }));
    let problems = lint(&document(50, servers), Some("/shop"));
    assert_eq!(
        problems_about(&problems, "servers[10].variables.a.default").len(),
        1,
        "{problems:#?}"
    );

    // 30 x 4,000 comparisons fit, and the last base of the list is reached.
    let mut servers = bases(3_999);
    servers.push(json!({ "url": "/mcp" }));
    let problems = lint(&document(30, servers), Some("/shop"));
    assert_eq!(
        problems_about(&problems, "inside the MCP endpoint").len(),
        30,
        "{problems:#?}"
    );
    assert!(problems_about(&problems, "comparisons").is_empty());

    // Past the limit the comparison stops, and says so once.
    let problems = lint(&document(20_000, bases(20_000)), Some("/shop"));
    assert_eq!(problems_about(&problems, "131072 comparisons").len(), 1);
}

/// The endpoint path is compared with every operation, so a very long one
/// counts against the same limit.
#[test]
fn a_long_endpoint_path_is_compared_within_a_limit() {
    let mut document = orders();
    for index in 0..40 {
        document["paths"][format!("/r{index}")] =
            json!({ "get": operation(&format!("r{index}"), Value::Null) });
    }
    let endpoint = format!("/shop/{}", "e".repeat(1024 * 1024));
    document[X_FERRUM_MCP] = json!({ "endpoint": { "path": endpoint } });
    let problems = lint(&document, Some("/shop"));
    assert_eq!(problems_about(&problems, "33554432 bytes").len(), 1);
    assert!(problems.iter().all(|problem| problem.len() < 1024));
}

/// Two operations sharing an `operationId` are reported once, however many
/// paths reach them.
#[test]
fn aliased_duplicate_operation_ids_are_reported_once() {
    let mut paths = serde_json::Map::new();
    for index in 0..20 {
        for item in ["A", "B"] {
            paths.insert(
                format!("/{item}{index}"),
                json!({ "$ref": format!("#/components/pathItems/{item}") }),
            );
        }
    }
    let document = json!({
        X_FERRUM_MCP: true,
        "paths": paths,
        "components": { "pathItems": {
            "A": { "get": operation("same", Value::Null) },
            "B": { "get": operation("same", Value::Null) }
        } }
    });
    let problems = lint(&document, None);
    assert_eq!(
        problems_about(&problems, "share operationId \"same\"").len(),
        1,
        "{problems:#?}"
    );
}

/// A key under `paths` that does not start with `/` is not a path: what it
/// holds is neither filled nor selected, and an operation there is a problem
/// once the document publishes tools, because Edge refuses it. Other
/// extension data under `paths` is left alone.
#[test]
fn keys_that_are_not_paths_hold_no_operations() {
    let stray = json!({ "get": operation("stray", json!({ "expose": true })) });
    let mut document = orders();
    document["paths"]["x-note"] = stray.clone();
    document["paths"]["x-data"] = json!({ "get": "text", "owner": "orders" });
    assert_eq!(lint(&document, Some("/shop")), [""; 0], "not enabled");

    let enabled = manifest_with("[agents]\nenabled = true\n");
    let error = prepare(&mut document, Some(&enabled)).unwrap_err();
    assert_eq!(error.reasons().len(), 1, "{error}");
    assert_problem(error.reasons(), "paths.x-note holds an operation");
    assert_eq!(document["paths"]["x-note"], stray, "left as written");
    assert_eq!(
        document[X_FERRUM_MCP]["include"]["operations"],
        json!(["list_orders"])
    );

    // The same through a reference, whose target a real path may still use.
    let mut document = orders();
    document["x-items"] = json!({ "Shared": stray });
    document["paths"]["stray"] = json!({ "$ref": "#/x-items/Shared" });
    document["paths"]["/shared"] = json!({ "$ref": "#/x-items/Shared" });
    let error = prepare(&mut document, Some(&enabled)).unwrap_err();
    assert_eq!(error.reasons().len(), 1, "{error}");
    assert_problem(error.reasons(), "paths.stray holds an operation");
    assert_eq!(
        document["x-items"]["Shared"]["get"][X_FERRUM_MCP]["annotations"],
        json!({ "readOnlyHint": true })
    );

    // Extension data alone is no problem.
    let mut document = orders();
    document["paths"]["x-data"] = json!({ "get": "text", "owner": "orders" });
    prepare(&mut document, Some(&enabled)).unwrap();
}

/// Edge decodes each literal run of an operation path with its request-path
/// canonicalizer (`canonicalize_policy_path`) before comparing it with the
/// endpoint scope (ferrum-alloy#315): every `pchar` escape is decoded (`%40`
/// is `@`, `%3B` is `;`), a run Edge refuses (an encoded separator, a
/// literal backslash) is compared as written without stopping its
/// neighbours from being decoded, and then the claim's `%`-suffix rule
/// applies to the raw path. The first five rows were accepted before.
#[test]
fn the_endpoint_overlap_decodes_paths_like_edges_canonicalizer() {
    for (endpoint, path, shadowed) in [
        // Sub-delims and `@` decode, not only unreserved characters.
        ("/shop/m@p", "/m%40p", true),
        ("/shop/a;b", "/a%3Bb", true),
        ("/shop/v1,2", "/v1%2C2/items", true),
        // A run Edge cannot decode does not stop the others.
        ("/shop/mcp", "/%6dcp/a%2Fb", true),
        // A literal backslash keeps its run as written, so the `%`-suffix
        // rule applies to the raw path.
        ("/shop/mcp", "/mcp%41\\x", true),
        // Edge's own cases (`api_specs_mcp_bridge_tests.rs`).
        ("/shop/mcp", "/mc%70/{name}.{ext}", true),
        ("/shop/mcp", "/mc%70/items", true),
        ("/shop/mcp", "/mcp%2Fitems", true),
        ("/shop/mcp", "/mcp%20x", true),
        ("/shop/mcp", "/%41bc", false),
        ("/shop/mcp", "/mcpx", false),
        ("/shop/mcp", "/mcp-tools/items", false),
        // `%3B` decodes to `;`, and `/shop/mcp;` is outside the scope at
        // runtime, so Edge admits it.
        ("/shop/mcp", "/mcp%3B", false),
    ] {
        let mut document = orders();
        document[X_FERRUM_MCP] = json!({ "endpoint": { "path": endpoint } });
        document["paths"][path] = json!({ "get": operation("probe", json!({ "expose": false })) });
        let problems = lint(&document, Some("/shop"));
        let found = problems
            .iter()
            .any(|problem| problem.contains("inside the MCP endpoint"));
        assert_eq!(found, shadowed, "{endpoint} {path}: {problems:?}");
        assert!(
            !problems
                .iter()
                .any(|problem| problem.contains("not a canonical request path")),
            "{endpoint}: {problems:?}"
        );
    }
}

/// Edge's `mcp_gateway` refuses an `endpoint.path` that is not already a
/// canonical policy path (`validate_path`), so the export does too.
#[test]
fn the_endpoint_path_must_be_canonical_like_edge() {
    for (endpoint, reason) in [
        (
            "/shop/%6dcp",
            "percent-escapes that canonicalize to a different path",
        ),
        ("/shop//mcp", "empty_segment"),
        ("/shop/;x/mcp", "empty_segment"),
        ("/shop/../mcp", "literal_dot_segment"),
        ("/shop/..;/mcp", "literal_dot_segment"),
        ("/shop/%2e%2e/mcp", "ambiguous_dot_segment"),
        ("/shop/mcp%2Fx", "encoded_separator"),
        ("/shop/mcp%20x", "unrepresentable_escape"),
        ("/shop/mcp%25", "double_encoding"),
        ("/shop/mcp%", "invalid_escape"),
        ("/shop\\mcp", "literal_backslash"),
    ] {
        let mut document = orders();
        document[X_FERRUM_MCP] = json!({ "endpoint": { "path": endpoint } });
        assert_problem(
            &lint(&document, Some("/shop")),
            &format!("is not a canonical request path ({reason})"),
        );
    }
    let mut document = orders();
    document[X_FERRUM_MCP] = json!({ "endpoint": { "path": "shop/mcp" } });
    assert_problem(&lint(&document, None), "must be an absolute path");

    // Canonical endpoints, a `;` parameter included, pass.
    for endpoint in ["/shop/mcp", "/shop/mcp/", "/shop/v1;x/mcp", "/shop/m@p"] {
        let mut document = orders();
        document[X_FERRUM_MCP] = json!({ "endpoint": { "path": endpoint } });
        let problems = lint(&document, Some("/shop"));
        assert!(
            !problems
                .iter()
                .any(|problem| problem.contains("endpoint.path")),
            "{endpoint}: {problems:?}"
        );
    }
}

/// `/orders` references `Outer`, which references `Inner`; each of the three
/// Path Items declares an exposed operation of its own.
fn overlaid_orders() -> Value {
    let exposed = |id: &str| operation(id, json!({ "expose": true }));
    json!({
        "openapi": "3.1.0",
        "info": { "title": "orders-api", "version": "1" },
        "paths": { "/orders": {
            "$ref": "#/components/pathItems/Outer",
            "delete": exposed("delete_orders")
        } },
        "components": { "pathItems": {
            "Outer": {
                "$ref": "#/components/pathItems/Inner",
                "post": exposed("create_order")
            },
            "Inner": { "get": exposed("list_orders") }
        } }
    })
}

/// Edge lays the fields beside a Path Item `$ref` over the referenced Path
/// Item, so an operation there, at any hop, is published like any other: it
/// is stamped, filled and checked (#407).
#[test]
fn operations_beside_a_path_item_reference_are_operations() {
    let enabled = manifest_with("[agents]\nenabled = true\n");
    let mut document = overlaid_orders();
    assert!(prepare(&mut document, Some(&enabled)).unwrap().is_empty());
    assert_eq!(
        document[X_FERRUM_MCP]["include"]["operations"],
        json!(["create_order", "delete_orders", "list_orders"])
    );
    assert_eq!(
        document["paths"]["/orders"]["delete"][X_FERRUM_MCP]["annotations"],
        json!({ "readOnlyHint": false, "destructiveHint": true })
    );
    let items = &document["components"]["pathItems"];
    assert_eq!(
        items["Outer"]["post"][X_FERRUM_MCP]["annotations"],
        json!({ "readOnlyHint": false })
    );
    assert_eq!(
        items["Inner"]["get"][X_FERRUM_MCP]["annotations"],
        json!({ "readOnlyHint": true })
    );

    // Hints that understate the operation.
    let mut document = overlaid_orders();
    document["paths"]["/orders"]["delete"][X_FERRUM_MCP]["annotations"] =
        json!({ "readOnlyHint": true });
    let error = prepare(&mut document, Some(&enabled)).unwrap_err();
    assert_problem(
        &error.0,
        "paths./orders.delete changes state but claims `readOnlyHint: true`",
    );

    // An `operationId` the referenced Path Item already uses.
    let mut document = overlaid_orders();
    document["paths"]["/orders"]["delete"]["operationId"] = json!("list_orders");
    let error = prepare(&mut document, Some(&enabled)).unwrap_err();
    assert_problem(&error.0, "share operationId \"list_orders\"");

    // The MCP endpoint, for an operation no agent is offered.
    let mut document = json!({
        X_FERRUM_MCP: { "include": { "operations": ["list_orders"] } },
        "paths": {
            "/orders": { "get": operation("list_orders", Value::Null) },
            "/mcp/x": { "$ref": "#/x-empty", "post": operation("hidden", Value::Null) }
        },
        "x-empty": {}
    });
    let overlap = "paths./mcp/x.post is served at \"/shop/mcp/x\"";
    assert_problem(&lint(&document, Some("/shop")), overlap);
    document["paths"]["/mcp/x"]
        .as_object_mut()
        .unwrap()
        .remove("post");
    assert_eq!(lint(&document, Some("/shop")), Vec::<String>::new());

    // A key that is not a path.
    document["paths"]["x-note"] =
        json!({ "$ref": "#/x-empty", "get": operation("note", Value::Null) });
    assert_problem(&lint(&document, None), "paths.x-note holds an operation");
}

/// The field beside the `$ref` wins, whole, so the operation it replaces is
/// not an operation of that path (#407).
#[test]
fn operations_beside_a_path_item_reference_replace_the_referenced_ones() {
    let enabled = manifest_with("[agents]\nenabled = true\n");
    let mut document = overlaid_orders();
    document["paths"]["/orders"]["get"] = operation("list_orders_v2", Value::Null);
    prepare(&mut document, Some(&enabled)).unwrap();
    assert_eq!(
        document[X_FERRUM_MCP]["include"]["operations"],
        json!(["create_order", "delete_orders"])
    );

    // `null` replaces the operation with none, and a replaced operation's
    // `operationId` is free for the one that replaces it.
    let mut document = overlaid_orders();
    document["paths"]["/orders"]["get"] = Value::Null;
    document["paths"]["/orders"]["delete"]["operationId"] = json!("list_orders");
    prepare(&mut document, Some(&enabled)).unwrap();
    assert_eq!(
        document[X_FERRUM_MCP]["include"]["operations"],
        json!(["create_order", "list_orders"])
    );

    // Another path still reaches the referenced operation.
    let mut document = overlaid_orders();
    document["paths"]["/orders"]["get"] = operation("list_orders_v2", Value::Null);
    document["paths"]["/all-orders"] = json!({ "$ref": "#/components/pathItems/Inner" });
    prepare(&mut document, Some(&enabled)).unwrap();
    assert_eq!(
        document[X_FERRUM_MCP]["include"]["operations"],
        json!(["create_order", "delete_orders", "list_orders"])
    );

    // A chain that does not end at an object holds no operation in Edge.
    let mut document = overlaid_orders();
    document["components"]["pathItems"]["Inner"] = json!([]);
    let error = prepare(&mut document, Some(&enabled)).unwrap_err();
    assert_problem(&error.0, "no operation with an operationId sets");
}

/// `servers` beside a Path Item `$ref` replace the referenced Path Item's,
/// for its operations too (#407).
#[test]
fn servers_beside_a_path_item_reference_are_the_effective_ones() {
    let document = |beside: Value, referenced: Value| {
        let mut document = json!({
            X_FERRUM_MCP: true,
            "paths": { "/status": { "$ref": "#/components/pathItems/Status" } },
            "components": { "pathItems": { "Status": {
                "get": operation("status", Value::Null)
            } } }
        });
        if !beside.is_null() {
            document["paths"]["/status"]["servers"] = beside;
        }
        document["components"]["pathItems"]["Status"]["servers"] = referenced;
        lint(&document, Some("/shop"))
    };
    let at = |url: &str| json!([{ "url": url }]);
    let overlap = "paths./status.get is served at \"/shop/mcp/status\"";
    assert_problem(&document(Value::Null, at("/mcp")), overlap);
    assert_problem(&document(at("/mcp"), at("/api")), overlap);
    assert_eq!(document(at("/api"), at("/mcp")), Vec::<String>::new());
}

/// A shared Path Item is read once even when every path that references it
/// adds an operation of its own: the shared operation's problem is reported
/// once, and each path still counts all of its operations.
#[test]
fn overlaid_aliases_read_the_shared_path_item_once() {
    let mut paths = serde_json::Map::new();
    for index in 0..2000 {
        paths.insert(
            format!("/alias{index}"),
            json!({
                "$ref": "#/components/pathItems/Shared",
                "put": operation(&format!("own{index}"), json!({ "expose": true }))
            }),
        );
    }
    let document = json!({
        X_FERRUM_MCP: true,
        "paths": paths,
        "components": { "pathItems": { "Shared": {
            "get": { "operationId": "shared", X_FERRUM_MCP: { "unknown": true } }
        } } }
    });
    let problems = lint(&document, None);
    for topic in ["has the unknown key", "has no description"] {
        assert_eq!(problems_about(&problems, topic).len(), 1, "{problems:#?}");
    }
    assert_problem(&problems, "selects 4000 operations");
}
