//! Generates reviewable Ferrum Edge configuration from a service manifest.
//!
//! Output uses only fields that exist in the configuration schema of Ferrum
//! Edge in the supported releases (`src/config/types.rs`: `Proxy`,
//! `Upstream`, `PluginConfig`,
//! `GatewayConfig`, all `deny_unknown_fields`) and GitForgeOps's per-resource
//! `kind`/`spec` wrapper. The `Proxy` fields v0.9.9 added are left at their
//! defaults: `allow_path_parameters` stays `false`, so Edge refuses `;` path
//! parameters before routing (manifest paths cannot contain `;`), and
//! `websocket_permessage_deflate` stays `strip`. Emitting either would make the
//! output invalid on v0.9.8. Nothing is sent to a running gateway: artifacts are
//! written for review and applied through the operator's normal process.
//!
//! Every proxy gets Edge's `otel_tracing` plugin with
//! `trace_context_trust: untrusted`, because only that plugin removes a
//! caller's `traceparent`/`tracestate` before Edge forwards the request:
//! without it they are ordinary end-to-end headers, and a service that
//! trusts Edge's transport identity would accept them as a trusted parent.
//! Without `gateway.otel_endpoint` the plugin runs in Edge's
//! propagation-only mode with `generate_trace_id: false`, so it exports
//! nothing and the service receives no trace context at all and roots its
//! own trace under its own sampling.
//!
//! When the manifest declares a health check, the backend is expressed as an
//! `Upstream` with an active HTTP health check, and backend TLS settings are
//! placed on the upstream (Edge ignores a proxy's own `backend_tls_*` fields
//! when `upstream_id` is set).

use serde_json::{Map, Value, json};

use crate::manifest::ServiceManifest;
use crate::yaml;

pub(crate) const UPSTREAM_ID_SUFFIX: &str = "-upstream";
pub(crate) const CORRELATION_ID_PLUGIN_ID_SUFFIX: &str = "-correlation-id";
pub(crate) const OTEL_TRACING_PLUGIN_ID_SUFFIX: &str = "-otel-tracing";

/// Generated gateway resources.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct EdgeResources {
    /// The proxy.
    pub proxy: Value,
    /// The upstream, when a health check is declared.
    pub upstream: Option<Value>,
    /// Plugin configurations attached to the proxy.
    pub plugin_configs: Vec<Value>,
}

/// One file of a GitForgeOps resource tree.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ResourceFile {
    /// Path relative to the repository root, e.g.
    /// `resources/ferrum/proxies/orders-api.yaml`.
    pub path: String,
    /// YAML content.
    pub content: String,
}

/// Why a manifest cannot be exported. Export fails closed: when the
/// generated configuration would not do something security-relevant the
/// manifest asks for, nothing is generated instead of configuration that
/// silently leaves it out.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("cannot export this manifest:\n  - {}", .0.join("\n  - "))]
#[non_exhaustive]
pub struct ExportError(pub Vec<String>);

impl ExportError {
    /// Every reason the manifest cannot be exported, one per entry.
    pub fn reasons(&self) -> &[String] {
        &self.0
    }
}

/// Every reason the manifest cannot be exported, empty when it can. Modes
/// are allowlisted, so a manifest built without [`ServiceManifest::validate`]
/// fails closed too.
fn refusals(manifest: &ServiceManifest) -> Vec<String> {
    let mut refusals = Vec::new();
    match manifest.auth.mode.as_deref() {
        None | Some("none" | "service") => {}
        Some("gateway") => refusals.push(
            "auth.mode is \"gateway\", but export cannot generate Edge authentication yet, \
             and the generated configuration would let every request through \
             unauthenticated. Set auth.mode to \"service\" if the service verifies \
             credentials itself, or to \"none\" and configure Edge authentication by hand."
                .to_owned(),
        ),
        Some(mode) => refusals.push(format!(
            "auth.mode {mode:?} is not none, gateway, or service"
        )),
    }
    refusals
}

fn insert_some(map: &mut Map<String, Value>, key: &str, value: Option<&String>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), Value::String(value.clone()));
    }
}

/// Builds Edge resources from a validated manifest.
///
/// # Errors
///
/// [`ExportError`] when the manifest asks for something export cannot
/// generate, such as `auth.mode = "gateway"`.
pub fn resources(manifest: &ServiceManifest) -> Result<EdgeResources, ExportError> {
    let refusals = refusals(manifest);
    if !refusals.is_empty() {
        return Err(ExportError(refusals));
    }
    let proxy_id = manifest.proxy_id().to_owned();
    let namespace = manifest.gateway.namespace.clone();
    let upstream_id = format!("{proxy_id}{UPSTREAM_ID_SUFFIX}");
    let tls = |map: &mut Map<String, Value>| {
        if manifest.upstream.scheme == "https" {
            map.insert("backend_tls_verify_server_cert".into(), Value::Bool(true));
        }
        insert_some(
            map,
            "backend_tls_client_cert_path",
            manifest.upstream.gateway_client_cert_path.as_ref(),
        );
        insert_some(
            map,
            "backend_tls_client_key_path",
            manifest.upstream.gateway_client_key_path.as_ref(),
        );
        insert_some(
            map,
            "backend_tls_server_ca_cert_path",
            manifest.upstream.server_ca_path.as_ref(),
        );
    };

    let mut plugin_configs = Vec::new();
    let mut plugin_refs = Vec::new();
    if manifest.gateway.correlation_id {
        let id = format!("{proxy_id}{CORRELATION_ID_PLUGIN_ID_SUFFIX}");
        plugin_configs.push(json!({
            "id": id,
            "plugin_name": "correlation_id",
            "namespace": namespace,
            "scope": "proxy",
            "proxy_id": proxy_id,
            "enabled": true,
            "config": { "header_name": "x-request-id", "echo_downstream": true },
        }));
        plugin_refs.push(json!({ "plugin_config_id": id }));
    }
    {
        let id = format!("{proxy_id}{OTEL_TRACING_PLUGIN_ID_SUFFIX}");
        let config = match &manifest.gateway.otel_endpoint {
            Some(endpoint) => {
                let mut config = json!({
                    "endpoint": endpoint,
                    "service_name": format!("ferrum-edge-{namespace}"),
                    // The gateway does not trust callers' trace context; it
                    // starts a new trace and propagates its own SERVER span
                    // to the service.
                    "trace_context_trust": "untrusted",
                    "include_url_path": false,
                });
                if let Some(ratio) = manifest.gateway.otel_root_sampling_ratio
                    && let Some(map) = config.as_object_mut()
                {
                    map.insert("root_sampling".into(), json!("ratio"));
                    map.insert("root_sampling_ratio".into(), json!(ratio));
                }
                config
            }
            // Propagation-only (no endpoint): Edge strips the caller's
            // `traceparent`/`tracestate` in `before_proxy` and, with trace
            // generation off, forwards none, so no caller can choose the
            // service's trace id, parent, or sampled flag (#307).
            None => json!({
                "service_name": format!("ferrum-edge-{namespace}"),
                "trace_context_trust": "untrusted",
                "generate_trace_id": false,
                "include_url_path": false,
            }),
        };
        plugin_configs.push(json!({
            "id": id,
            "plugin_name": "otel_tracing",
            "namespace": namespace,
            "scope": "proxy",
            "proxy_id": proxy_id,
            "enabled": true,
            "config": config,
        }));
        plugin_refs.push(json!({ "plugin_config_id": id }));
    }

    let mut proxy = Map::new();
    proxy.insert("id".into(), json!(proxy_id));
    proxy.insert("name".into(), json!(manifest.service.name));
    proxy.insert("namespace".into(), json!(namespace));
    proxy.insert("listen_path".into(), json!(manifest.api.public_path));
    proxy.insert("backend_scheme".into(), json!(manifest.upstream.scheme));
    proxy.insert(
        "strip_listen_path".into(),
        json!(manifest.api.strip_public_path),
    );
    if manifest.api.service_base_path != "/" {
        proxy.insert(
            "backend_path".into(),
            json!(manifest.api.service_base_path.trim_end_matches('/')),
        );
    }
    proxy.insert(
        "backend_connect_timeout_ms".into(),
        json!(manifest.timeouts.connect_ms),
    );
    proxy.insert(
        "backend_read_timeout_ms".into(),
        json!(manifest.timeouts.read_ms),
    );
    proxy.insert(
        "backend_write_timeout_ms".into(),
        json!(manifest.timeouts.write_ms),
    );
    proxy.insert("labels".into(), json!({ "generated-by": "ferrum-alloy" }));

    let upstream = match &manifest.health {
        Some(health) => {
            proxy.insert("upstream_id".into(), json!(upstream_id));
            let mut upstream = Map::new();
            upstream.insert("id".into(), json!(upstream_id));
            upstream.insert(
                "name".into(),
                json!(format!("{} service", manifest.service.name)),
            );
            upstream.insert("namespace".into(), json!(namespace));
            upstream.insert("algorithm".into(), json!("round_robin"));
            upstream.insert(
                "targets".into(),
                json!([{ "host": manifest.upstream.host, "port": manifest.upstream.port, "weight": 1 }]),
            );
            upstream.insert(
                "health_checks".into(),
                json!({
                    "active": {
                        "probe_type": "http",
                        "http_path": health.path,
                        "interval_seconds": health.interval_seconds,
                        "timeout_ms": health.timeout_ms,
                        "healthy_status_codes": [200],
                        "use_tls": manifest.upstream.scheme == "https",
                    }
                }),
            );
            tls(&mut upstream);
            upstream.insert("labels".into(), json!({ "generated-by": "ferrum-alloy" }));
            Some(Value::Object(upstream))
        }
        None => {
            proxy.insert("backend_host".into(), json!(manifest.upstream.host));
            proxy.insert("backend_port".into(), json!(manifest.upstream.port));
            tls(&mut proxy);
            None
        }
    };
    if !plugin_refs.is_empty() {
        proxy.insert("plugins".into(), Value::Array(plugin_refs));
    }
    Ok(EdgeResources {
        proxy: Value::Object(proxy),
        upstream,
        plugin_configs,
    })
}

/// A complete Edge file-mode configuration document (`FERRUM_MODE=file`).
pub fn file_mode_document(resources: &EdgeResources) -> Value {
    json!({
        "version": "1",
        "proxies": [resources.proxy],
        "upstreams": resources.upstream.iter().collect::<Vec<_>>(),
        "consumers": [],
        "plugin_configs": resources.plugin_configs,
    })
}

/// Edge file-mode configuration as YAML.
pub fn file_mode_yaml(resources: &EdgeResources) -> String {
    let namespace = resources
        .proxy
        .get("namespace")
        .and_then(Value::as_str)
        .unwrap_or("ferrum");
    let header = format!(
        "# Generated by ferrum-alloy edge export for Ferrum Edge {} ({}).\n# Review before applying; nothing was sent to a gateway.\n# Resources are in namespace {namespace:?}: run Edge with FERRUM_NAMESPACE={namespace}.\n",
        crate::contract::EDGE_RELEASE,
        &crate::contract::EDGE_SOURCE_COMMIT[..12]
    );
    header + &yaml::to_string(&file_mode_document(resources))
}

/// The GitForgeOps credential-broker placeholder for a value that must
/// already be seeded in the broker (`alloc=require`). GitForgeOps refuses to
/// plan or apply a committed literal at a plugin-config leaf that the shared
/// `plugin-config-sensitivity` vocabulary classifies as a secret or an
/// endpoint, and its broker never generates an endpoint.
pub const GITFORGEOPS_REQUIRED_PLACEHOLDER: &str = "${gh-env-secret:alloc=require}";

/// A GitForgeOps broker slot that a generated tree requires: the operator
/// seeds it before `gitforgeops plan` or `apply` can resolve the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BrokerSlot {
    /// The slot name GitForgeOps derives for the placeholder, e.g.
    /// `ferrum/orders-api-otel-tracing/@plugin/otel_tracing/config/endpoint`.
    pub slot: String,
    /// The generated file that holds the placeholder, relative to the tree root.
    pub file: String,
    /// The service manifest key whose value the slot must hold.
    pub manifest_key: &'static str,
}

/// Plugin-config leaves the export writes that the shared sensitivity
/// vocabulary (ferrum-contracts `vocabularies/plugin-config-sensitivity.json`)
/// classifies as secrets or endpoints: `(plugin_name, config key, manifest
/// key)`. `otel_tracing.endpoint` is an `EndpointUrl`.
const BROKERED_PLUGIN_FIELDS: [(&str, &str, &str); 1] =
    [("otel_tracing", "endpoint", "gateway.otel_endpoint")];

fn resource_id(value: &Value) -> String {
    value
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("resource")
        .to_owned()
}

/// The longest file name [`gitforgeops_files`] writes, in bytes: `NAME_MAX`
/// on Linux and macOS. Edge resource IDs may be 254 characters, so
/// `<id>.yaml` can exceed it.
const GITFORGEOPS_FILE_NAME_MAX_LENGTH: usize = 255;

const RESOURCE_FILE_EXTENSION: &str = ".yaml";

/// FNV-1a, 64-bit: a stable, dependency-free digest. It only shortens file
/// names; GitForgeOps reads each resource's identity from its `spec.id`.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The file name for a resource: `<id>.yaml`, or, when that exceeds
/// `GITFORGEOPS_FILE_NAME_MAX_LENGTH`, the ID's longest prefix that fits
/// followed by `-<16 hex digits of a digest of the whole ID>.yaml`. The
/// name is deterministic, and the resource keeps its full ID in `spec.id`.
fn resource_file_name(id: &str) -> String {
    let name = format!("{id}{RESOURCE_FILE_EXTENSION}");
    if name.len() <= GITFORGEOPS_FILE_NAME_MAX_LENGTH {
        return name;
    }
    let digest = format!("-{:016x}", fnv1a_64(id.as_bytes()));
    let mut end = GITFORGEOPS_FILE_NAME_MAX_LENGTH - RESOURCE_FILE_EXTENSION.len() - digest.len();
    while !id.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{digest}{RESOURCE_FILE_EXTENSION}", &id[..end])
}

/// The tree path of a resource of one kind: `resources/<namespace>/<kind
/// directory>/<file name>`. Shared by [`gitforgeops_files`] and
/// [`gitforgeops_broker_slots`], so a slot always names the written file.
fn resource_file(namespace: &str, kind_directory: &str, resource: &Value) -> String {
    format!(
        "resources/{namespace}/{kind_directory}/{}",
        resource_file_name(&resource_id(resource))
    )
}

fn plugin_file(namespace: &str, plugin: &Value) -> String {
    resource_file(namespace, "plugins", plugin)
}

/// The broker slots a GitForgeOps tree from [`gitforgeops_files`] requires,
/// one per brokered plugin-config leaf, in file order.
///
/// `namespace` is the tree's directory, as passed to [`gitforgeops_files`].
/// The slot uses the plugin's effective namespace the way GitForgeOps
/// assigns it: the plugin's own `namespace`, or the directory when that is
/// the default `ferrum` or absent.
pub fn gitforgeops_broker_slots(resources: &EdgeResources, namespace: &str) -> Vec<BrokerSlot> {
    let mut slots = Vec::new();
    for plugin in &resources.plugin_configs {
        let name = plugin
            .get("plugin_name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        for (plugin_name, key, manifest_key) in BROKERED_PLUGIN_FIELDS {
            if name == plugin_name && plugin.pointer(&format!("/config/{key}")).is_some() {
                slots.push(BrokerSlot {
                    slot: format!(
                        "{}/{}/@plugin/{plugin_name}/config/{key}",
                        effective_namespace(plugin, namespace),
                        resource_id(plugin)
                    ),
                    file: plugin_file(namespace, plugin),
                    manifest_key,
                });
            }
        }
    }
    slots
}

/// The namespace GitForgeOps v1.0.1 gives a resource read from
/// `resources/<directory>/`: its own `namespace` unless that is the
/// default `ferrum` (or absent), in which case the directory's.
fn effective_namespace<'a>(resource: &'a Value, directory: &'a str) -> &'a str {
    match resource.get("namespace").and_then(Value::as_str) {
        Some(namespace) if namespace != "ferrum" => namespace,
        _ => directory,
    }
}

/// A plugin configuration as GitForgeOps must hold it: every brokered leaf
/// replaced by [`GITFORGEOPS_REQUIRED_PLACEHOLDER`].
fn brokered_plugin(plugin: &Value) -> Value {
    let mut plugin = plugin.clone();
    let name = plugin
        .get("plugin_name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    for (plugin_name, key, _) in BROKERED_PLUGIN_FIELDS {
        if name == plugin_name
            && let Some(value) = plugin.pointer_mut(&format!("/config/{key}"))
        {
            *value = json!(GITFORGEOPS_REQUIRED_PLACEHOLDER);
        }
    }
    plugin
}

/// GitForgeOps `resources/<namespace>/...` files.
///
/// Brokered plugin-config leaves (today the `otel_tracing` exporter
/// endpoint, from `gateway.otel_endpoint`) are written as
/// [`GITFORGEOPS_REQUIRED_PLACEHOLDER`], never as literals, so the tree
/// passes GitForgeOps's security gate; [`gitforgeops_broker_slots`] names
/// the slots to seed. The Edge file-mode export keeps the literal values.
///
/// Each file is named after its resource ID, `<id>.yaml`, unless that name
/// exceeds 255 bytes (`NAME_MAX` on Linux and macOS): then it is a
/// deterministic shortened name (the ID's leading part and a digest of the
/// whole ID). The resource keeps its full ID, so references are unchanged.
pub fn gitforgeops_files(resources: &EdgeResources, namespace: &str) -> Vec<ResourceFile> {
    let mut files = vec![ResourceFile {
        path: resource_file(namespace, "proxies", &resources.proxy),
        content: yaml::to_string(&json!({ "kind": "Proxy", "spec": resources.proxy })),
    }];
    if let Some(upstream) = &resources.upstream {
        files.push(ResourceFile {
            path: resource_file(namespace, "upstreams", upstream),
            content: yaml::to_string(&json!({ "kind": "Upstream", "spec": upstream })),
        });
    }
    for plugin in &resources.plugin_configs {
        files.push(ResourceFile {
            path: plugin_file(namespace, plugin),
            content: yaml::to_string(
                &json!({ "kind": "PluginConfig", "spec": brokered_plugin(plugin) }),
            ),
        });
    }
    files
}
