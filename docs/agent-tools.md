# AI-agent tools

Ferrum Edge `1.x` (`edge_support.tested` in [compatibility.json](compatibility.json), starting with `v1.0.1`) can publish the operations of an OpenAPI document as MCP tools. When `POST /api-specs` receives a document carrying the `x-ferrum-mcp` extension, it generates a proxy-scoped `mcp_gateway`. That gateway runs each `tools/call` as an ordinary HTTP request to the proxy's own backend. Ferrum Alloy lets you declare, next to each handler, which operations agents may call, and `ferrum-alloy openapi export` writes those declarations into the exported document.

The contract is Edge's: `docs/api_specs.md` ("`x-ferrum-mcp` (optional)") and `docs/plugins/mcp_gateway.md` ("OpenAPI bridge (generated tools)"), implemented in `src/admin/api_specs/extractor.rs` and `src/plugins/mcp_openapi_bridge.rs` and mirrored in the pinned `vocabularies/mcp-openapi-bridge.json` vocabulary (`contracts-edge-1.1.1`). The manifest's `[agents]` section belongs to the EXISTING/implemented shared `ferrum.service_manifest` v1 freeze; Alloy is distributed from Git only (`v1.0.0`).

## Safety guidance

An exposed operation lets an AI agent act for whichever user or consumer is calling the MCP endpoint. Choose what to expose accordingly.

- **Expose only what an agent should be able to do on a user's behalf.** Exposure is a product decision, made separately for each handler. Internal, administrative, and bulk operations should stay hidden.
- **Start with read-only operations.** A `GET` that returns the caller's own data is a good first tool. Add state-changing tools once you have seen how agents use the read-only ones.
- **State-changing and destructive operations need explicit opt-in.** When the selection comes from `[agents]` and `AgentTool`, the export never exposes an operation that nobody declared. A hand-written document-level `x-ferrum-mcp: true` (or an object without `include`) is different: Edge then publishes every `GET` operation, declared or not. The export accepts that, because it is valid for Edge, but prints a warning that names the undeclared operations. A `POST`, `PUT`, `PATCH`, or `DELETE` operation becomes a tool only through its own `AgentTool::expose()`, or by being named in `include` by `operationId`. Being selected by a tag alone is refused.
- **Keep annotations honest.** The export writes the method's default hints: `readOnlyHint` for `GET`, `destructiveHint` for `DELETE`, and `idempotentHint` for `PUT`. Agents may use these hints to decide whether to ask the user first, so override a default only to state more risk, never less. For example, a `POST` that deletes data should set `destructive(true)`. The export refuses `read_only(true)` on a `POST`, `PUT`, `PATCH`, or `DELETE` operation, and `destructive(false)` on a `DELETE`. The hints are hints: authorization stays with the gateway and the service.
- **Write the description for an agent.** Agents choose tools by their descriptions. An exposed operation needs one; the export refuses an operation without it.

### Policy scope

From Edge's contract: a bridged call reaches the backend as, say, `DELETE /shop/orders/7`. Everything the proxy decides from the request line sees the client's `POST` to the MCP endpoint instead:

- the `allowed_methods` 405 filter;
- plugin triggers on `match.method` or `match.path`;
- WAF path, method, and query rules;
- path-keyed authorization and rate limits.

A route-level rule that protects `DELETE /shop/orders/{id}` does **not** protect the tool bridged onto it.

Edge closes part of this gap itself. An operation whose method the proxy's `allowed_methods` does not allow is refused at import, and the gateway refuses such a call at runtime. `allowed_methods` must also allow `POST`, the method of the MCP endpoint. Beyond that, restrict bridged operations in the generated gateway, not in route-level policy. Leave them out of the selection, or embed an `mcp_gateway` in `x-ferrum-plugins` whose `policy` denies, hides, or group-gates tools by their public names (`orders.get_order`). The service must still authorize every request it receives: a bridged call carries the gateway's consumer identity like any other request, but by default it forwards none of the client's headers beyond `Accept-Language`, `User-Agent` and trace context, and `Authorization`, `Cookie` and `Proxy-Authorization` can never be forwarded.

## Declaring a tool

With the `openapi` feature, add `AgentTool` to an operation's `extensions`:

```rust
use ferrum_alloy::agents::AgentTool;

/// Fetch an order.
#[utoipa::path(
    get,
    path = "/orders/{id}",
    params(("id" = u64, Path, description = "Order identifier")),
    responses((status = 200, description = "The order", body = Order)),
    extensions(("x-ferrum-mcp" = json!(AgentTool::expose()
        .description("Fetch one of the caller's orders by its identifier"))))
)]
async fn get_order(Path(id): Path<u64>) -> Json<Order> { /* ... */ }
```

`json!(...)` is utoipa's attribute syntax and takes any expression that serializes. Code that builds operations without the macro can use `AgentTool::extensions()`.

| Builder | `x-ferrum-mcp` key | Default (Edge) |
|---|---|---|
| `AgentTool::expose()` / `AgentTool::hide()` | `expose: true` / `false` | not exposed |
| `.name(..)` | `name` (1–128 characters of `A-Za-z0-9_.-`) | the `operationId` (utoipa: the handler's function name) |
| `.title(..)` | `title` | the operation summary |
| `.description(..)` | `description` | the operation description, then its summary |
| `.read_only(..)`, `.destructive(..)`, `.idempotent(..)`, `.open_world(..)` | `annotations.readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint` | from the method, as above |

A tool's public name is the namespace, a dot, and its name (`orders.get_order`), as Edge's `policy.tools` keys and per-consumer grants address it.

## Publishing: `[agents]` in the service manifest

```toml
[agents]
enabled = true                 # default false
# endpoint_path = "/shop/mcp"  # default: Edge's {public_path}/mcp
# namespace = "orders"         # default: service.name
```

`ferrum-alloy openapi export --manifest ferrum-service.toml` then does the following:

1. It writes the document-level `x-ferrum-mcp` extension: `enabled`, the namespace, the endpoint when one is set, and an `include` that lists exactly the operations declared with `expose: true`. Without that `include`, Edge would publish every `GET` operation; with it, only declared handlers become tools. With `enabled = false`, the export writes `x-ferrum-mcp: false`. Without an `[agents]` section, the document-level extension is whatever the code wrote, or nothing. A document that already sets one while the manifest has `[agents]` is refused, so the extension has one source.
2. It adds the method's default annotations to each exposed operation, keeping any hint the code set, so the reviewed document shows what agents will see.
3. It checks the result (see below). On a problem it exits with code 3 and writes nothing. A selection that publishes undeclared `GET` operations is printed as a warning and does not fail. `--check` runs the same checks before comparing, so a problem is reported as invalid input (exit 3), not as drift (exit 4).

`endpoint_path` must be below `api.public_path`. For a direct Edge import, the publisher (an operator, or CI's `edge-config` step) supplies `x-ferrum-proxy` with `listen_path` set to `api.public_path`, as for any exported document, and replaces the root `servers` with `[{"url": "/"}]`. Edge builds each tool's path from the listen path, then the server URL, then the Paths key, so keeping the exported `servers` (the public path again) would double the prefix: `/shop/shop/orders`. Ferrum Nexus builds the proxy itself, with its own listen path; see the next section.

### Publishing through Ferrum Nexus

The selection above is what Edge applies when the exported document is imported directly with `POST /api-specs`, as an operator, the starter README, or CI's `edge-config` step does. Ferrum Nexus (checked against `v1.0.0`) does not use it; this is Nexus's documented design, not a defect in either product. Nexus treats a provider's document as input, not configuration ([agent marketplace](https://github.com/ferrum-edge/ferrum-nexus/blob/v1.0.0/docs/agent-marketplace.md), "Exact configuration boundary"; [provider guide](https://github.com/ferrum-edge/ferrum-nexus/blob/v1.0.0/docs/guides/provider-guide.md), "Available to AI agents"):

- From the document it submits to the gateway, it strips every root `x-ferrum-*` key, including the document-level `x-ferrum-mcp` this export writes and any `x-ferrum-plugins` (so every embedded plugin, such as an `mcp_gateway` policy or an `ai_tool_governor`, is dropped too). The catalog's OpenAPI document is rendered from the uploaded revision: Nexus rewrites some parts, such as the server URLs, but keeps these extensions and the operations' marks, although the gateway does not use them. Signed-in catalog readers can download it for a public or internal API without an access grant, so embedded settings such as an embedded plugin's upstream headers are visible to them. With "Available to AI agents" off, its default, the API publishes no tools, whatever the operations are marked.
- "Available to AI agents" can be ticked only once the publish form has a valid document, OpenAPI enforcement set to routes ("Reject requests to paths and methods not in the spec"; the form starts with documentation only), and "Require an approved access request" on. The server enforces the last two as well. If the proxy settings restrict methods, the list must include `POST`, which MCP uses, and the method of every selected operation: "Use the methods declared in the spec" on a document with only `GET` operations leaves the picker usable but fails on submission.
- Once it is ticked, the provider's selection in the operation picker decides which operations become tools. Nexus removes every operation's own `x-ferrum-*` keys and writes new `x-ferrum-mcp` marks from that selection: the tool name and description entered in the picker, and `readOnlyHint`/`destructiveHint` derived from the method (`destructiveHint: true` for every `POST`, `PUT`, `PATCH`, and `DELETE`), not the exported annotations. Each tool is then allowed only to consumers whose approved access grant covers it, and to the provider's own test consumer, which Nexus gives every tool of the API.
- The picker does not read the exported marks. It preselects every `GET` operation, including ones the service did not declare with `AgentTool::expose()` and ones it marked `AgentTool::hide()`. It prefills each tool name from the `operationId` (or the method and path when there is none), never from `x-ferrum-mcp.name`, and each description from the operation summary, then the operation description, then the method and path, never from `x-ferrum-mcp.description` (an empty summary is skipped like a missing one, but an empty description is not: an operation with no nonempty summary and `description: ""` starts with an empty description that must be filled in, while one with no description at all falls back to the method and path). Edge, importing the same document directly, uses `x-ferrum-mcp.description`, then the operation description, then the summary, so the picker's default text can differ from the reviewed tool text even when the export wrote no explicit description.
- The manifest's `api.public_path` and `[agents]` `namespace` and `endpoint_path` do not apply. Nexus serves the API at `/<namespace>/<slug>`, names tools `<slug>.<tool-name>`, and serves the MCP endpoint at `/<namespace>/<slug>/mcp`. Nexus also checks every operation of the document, exposed or not, against its own path rules for agent APIs ([provider guide](https://github.com/ferrum-edge/ferrum-nexus/blob/v1.0.0/docs/guides/provider-guide.md#available-to-ai-agents), "Available to AI agents"): because its endpoint is always `mcp` directly under the API, it refuses an operation at `/mcp` or below it in any letter case (`/MCP/status` too) or with a path parameter as its first segment, even if the export moved the endpoint elsewhere with `endpoint_path`; and it refuses paths that are not canonical ASCII or that have a parameter sharing a segment with other text, such as `/files/{id}.json`. An export Edge accepts can therefore still be refused for agent publishing. The exported document's root `servers` is relative, which Nexus cannot forward to, so fill in the publish form's Upstream URL ([provider guide](https://github.com/ferrum-edge/ferrum-nexus/blob/v1.0.0/docs/guides/provider-guide.md#the-upstream), "The upstream"). Nexus appends each request's path after `/<namespace>/<slug>` to the Upstream URL's path, and the export removed a prefix from every operation path (see [getting started](getting-started.md#behind-ferrum-edge)), so the Upstream URL is the service's absolute `http(s)` address followed by that prefix: `api.service_base_path` without its trailing `/` when `api.strip_public_path` is on (the default), or, when it is off, `api.service_base_path` without its trailing `/` followed by `api.public_path` without its trailing `/` (`/internal/` and `/shop/` give `/internal/shop`, never `/internal//shop/`). With `service_base_path = "/internal/"`, `public_path = "/shop"` and stripping off, the service's `/internal/shop/items` is exported as `/items`, and the Upstream URL is `https://orders.example/internal/shop`. This assumes the document has no Path Item or operation-level `servers`: Nexus removes those overrides from the gateway document, so an operation that relied on one (for example `servers: [{"url": "/v2"}]`) would be forwarded without its extra prefix. Put such a prefix into that operation's path in the upload copy instead. The address must be one the gateway reaches and Nexus's upstream policy allows: by default Nexus refuses loopback and private addresses, `localhost`, and names under `.local` or `.internal`, so the default `server.bind` of `127.0.0.1:8080` cannot be used as is. One case differs between REST and MCP: when the export turned a service path equal to the prefix, with or without its trailing `/`, into the root key `/` (for example `GET /internal` or `GET /internal/` with `service_base_path = "/internal/"`), a REST call to `/<namespace>/<slug>` reaches `/internal`, but the MCP tool for that operation reaches `/internal/`, because Edge's MCP bridge sends `/` for the empty path; a trailing `/` on the Upstream URL does not change this. A service that serves only one of the two fails one of the calls, so serve both, or give the operation a path below the prefix, and check both calls.

So when you publish a document exported with `[agents] enabled = true` through Nexus, start from the operations listed in the export's `x-ferrum-mcp.include.operations` (the handlers declared with `AgentTool::expose()`) and select only the tools that a direct Edge import of the same document makes callable for the consumers you intend. The `mcp_gateway` Edge generates allows every listed operation (an enabled gateway with `policy.default_action: allow` and `discovery.on_new_tool: allow`), but every plugin the export embeds in `x-ferrum-plugins` takes part in the direct import. An embedded `mcp_gateway` is merged over the generated one: the embedded plugin's own settings, such as `enabled: false`, are kept, its `policy` and `discovery` blocks replace the generated ones whole (a field missing from them takes the plugin's default: `default_action: deny`, `on_new_tool: hide_until_configured`), and its `endpoint` and `servers` are merged key by key. Other embedded plugins, such as an `ai_tool_governor` with a rule for a tool, run before the gateway and can refuse a call too. Work in two steps:

1. Check that the gateway serves tools at all. A disabled embedded gateway (`enabled: false` on the plugin entry or in its `config`) serves none, so carry over nothing.
2. For each listed tool, check whether the intended consumer may call it. Edge refuses the call when the tool's `policy.tools` entry has the action `deny` or `hide_from_discovery` (a per-tool action), when that entry's `allowed_groups` or `denied_groups` exclude the consumer, when the tool has no entry and `policy.default_action` is `deny`, when it has no entry and `discovery.on_new_tool` is `hide_until_configured`, or when another embedded plugin refuses it (for example an `ai_tool_governor` rule that denies it). These are the common cases, not a complete list; Edge's [plugin documentation](https://github.com/ferrum-edge/ferrum-edge/tree/v1.1.0/docs/plugins) has the full rules for each plugin. Judge by calls, not by `tools/list`: with `policy.hide_denied_tools: false`, Edge can list a denied tool that its other filters allow and still refuse its calls.

To confirm the result, import the export into a test Edge whose upstream is an isolated service with disposable data (an admitted call runs the operation's real method and arguments against the backend, so never point it at production), and call each listed tool (`tools/call`) as a consumer with the intended groups; a call the tool policy refuses gets JSON-RPC error `-32001`. Nexus drops every embedded plugin and serves each selected tool from an enabled gateway whose tool policy allows it for the consumers it grants, so a tool selected here is allowed even where the direct import refused it (Nexus's own argument validation, prompt shield and per-consumer call limit still apply).

Do this review on the original export, and upload a copy for Nexus: remove the root `x-ferrum-plugins` (Nexus does not use it, and its catalog shows the upload to readers, as described above) and any other credentials or private settings. The original export still supplies the selection and the tool names and descriptions for the picker.

Then clear any other preselected `GET`, and for each selected operation enter the name and description Edge would use. If that leaves nothing to select (for example, a disabled embedded gateway, or an embedded policy with `default_action: deny` and no entry allowing a listed tool), leave "Available to AI agents" off: Nexus refuses to publish with it on and no operation selected, and with it off the API is published without tools. Because Nexus's own policy allows each selected tool to consumers whose approved grant covers it and to the test consumer, restrictions that the embedded plugins placed on particular consumer groups are not carried over: reproduce them with the access grants Nexus offers, or enforce them in the service, before publishing. The name is `x-ferrum-mcp.name` if the export set one; otherwise Edge derives it from the `operationId` by turning every character outside `A-Za-z0-9_.-` into `_`, collapsing runs of `_`, trimming leading and trailing `_`, and then keeping the first 128 characters. The picker prefills the `operationId` cut to 128 UTF-16 code units before the same replacement (so a character outside the Basic Multilingual Plane uses two of them and becomes two `_`), but it neither collapses nor trims `_`, so check its name against Edge's: `get:order` gives `get_order` in both, while `_list__orders_` gives `list_orders` in Edge and `_list__orders_` in the picker. The description is `x-ferrum-mcp.description`, otherwise the operation description, otherwise its summary; the picker accepts plain text only, with no ASCII control characters (`U+0000` to `U+001F` and `U+007F`, so no CR or LF) and at most 2,048 UTF-16 code units (an emoji outside the Basic Multilingual Plane counts as two), so rephrase a longer or multi-line text to fit. The export's checks, warnings and annotations describe a direct Edge import; Nexus validates the picker's selection itself.

## What the export checks

The checks mirror Edge's admission of `x-ferrum-mcp`, plus the agent-safety rules above. With the document-level extension enabled, Edge's selection is applied, and every selected operation must:

- have an `operationId`;
- have a description (`x-ferrum-mcp.description`, the operation description, or its summary);
- take a JSON request body, if it takes one (`application/json` or `+json`). Edge refuses a required non-JSON body, and it silently drops an optional one, which an agent then cannot send;
- not be `HEAD`, `OPTIONS`, or `TRACE`, however it is selected (`expose: true`, `include` by `operationId`, or by tag);
- not set hints that state less risk than its method: `readOnlyHint: true` on a `POST`, `PUT`, `PATCH`, or `DELETE`, or `destructiveHint: false` on a `DELETE`;
- if it changes state, be selected explicitly (`expose: true`, or named by `operationId` in `include`), not by a tag alone;
- produce a valid tool name that no other operation produces.

Also:

- At least one operation, and at most 256, must be selected.
- `x-ferrum-mcp` cannot be combined with `x-ferrum-validate`, and the endpoint must not overlap any operation's path, published as a tool or not: Edge's generated `mcp_gateway` answers every request inside its endpoint, so an overlapping REST route stops reaching the service. The overlap is checked as Edge checks it at import (ferrum-edge #7406, tightened in #7410): ASCII case-insensitively, on canonical paths (`/%6d%63p` is `/mcp`), percent-encoded suffixes included, under every effective server base (root `servers`, which count as `/` and as written, or Path Item and operation `servers`), and with a path parameter standing for any value. So an endpoint `/shop/mcp` overlaps operations at `/shop/MCP/status`, `/shop/{name}/status` and `/shop/mcp{suffix}`, but not `/shop/v{n}`; choose an endpoint path no operation can produce, for example one segment deeper than every templated path. An `mcp_gateway` embedded in `x-ferrum-plugins` must not set a different `endpoint.path`.
- Server variables take their defaults once, as in Edge: a default that contains `{`, `}`, `?` or `#` (for example one that names another variable) is refused. A server URL may have at most 8 KiB once its variables are replaced, and a document may need at most 131,072 comparisons of an operation path under a server base with the endpoint.
- Only keys under `paths` that start with `/` are paths. Extension data such as `x-notes` is left alone, but an operation (`get`, `post`, ...) under such a key is refused, because Edge refuses the document.
- A Path Item may declare fields beside a local `$ref`. OpenAPI leaves their meaning undefined, so the export reads them as Edge does: an operation or `servers` there replaces the referenced Path Item's field of the same name, whole, and is stamped, filled in and checked like any other. Other OpenAPI tools may read such a document differently; to avoid that, keep every field in the referenced Path Item, or do not use a `$ref`.
- `limits.max_request_body_bytes`, `max_response_body_bytes`, and `max_structured_content_bytes` are at most 16 MiB (16777216) and `max_error_excerpt_bytes` at most 64 KiB (65536), Edge's ceilings.
- `forward_request_headers` lists at most 32 valid HTTP header names, none of them reserved by Edge's bridge (ASCII case-insensitive, `_` read as `-`): hop-by-hop and framing fields, `Host`, `Authorization`, `Cookie`, `Range`, method and URL overrides, client-address fields, trace context, `mcp-*`, `proxy-*`, `x-forwarded-*`, `x-ferrum-*`, the `x-consumer-*` namespace, `X-Authenticated-Identity`, and `X-Geo-Country`. Edge also refuses the deployment's `FERRUM_REAL_IP_HEADER` and a custom MCP session header name, which the export cannot know. Edge does not reserve application credential headers such as `X-Api-Key`, and neither does the export: listing one forwards the MCP caller's own value to the service, so list it only when the service should authenticate MCP callers by it, never to pass a gateway-held key.
- Every `x-ferrum-mcp` value must use Edge's closed keys, with the right types. An annotation `title` is at most 8 KiB, as Edge allows. When the document-level extension is disabled, only its top-level closed keys, the `enabled` boolean type, and each operation's `x-ferrum-mcp` metadata are checked; the disabled document's other fields (`endpoint`, `namespace`, `include`, `exclude`, `limits`, `forward_request_headers`) are not. Those subtrees are validated once the extension is enabled. A typo in a top-level key therefore fails before the extension is turned on, while a wrong-typed `namespace` or `limits` value in a disabled document is caught only when it is enabled.

Edge checks more at import than the export does, including reserved header parameters, cookie parameters, parameter styles, and `allowed_methods`. CI submits an exported document to the real `POST /api-specs` on every supported Edge release: the `edge-config` job submits `contracts/fixtures/openapi/orders-api.openapi.json`, which includes an undeclared `GET` that must stay unpublished.

## Template

`ferrum-alloy new NAME --with openapi` exposes one read-only operation, `GET /items/{id}`, and enables `[agents]` in `ferrum-service.toml`. The generated test `only_get_item_is_offered_to_agents` keeps it that way.
