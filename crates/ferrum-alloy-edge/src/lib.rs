//! Optional Ferrum Edge adapter for Alloy services.
//!
//! * [`contract`]: the headers, tokens, and span attributes of the pinned
//!   Edge release ([`contract::EDGE_RELEASE`]), each traceable to Edge source.
//! * [`policy`]: gateway trust modes, verified consumer-identity handoff, and
//!   removal of unverified gateway-asserted headers.
//! * [`manifest`] and [`export`]: the frozen shared v1 service manifest and generation of
//!   reviewable Edge file-mode and GitForgeOps resources.
//! * [`agents`]: the `x-ferrum-mcp` OpenAPI extension (Edge v0.9.9's OpenAPI
//!   to MCP bridge) that `ferrum-alloy openapi export` stamps and checks.
//!
//! The adapter depends on the telemetry crate (for transport trust), never on
//! the `ferrum-alloy` umbrella crate or on Edge's implementation. Only its
//! tests use the diagnostics crate, to check both against the pinned Edge
//! contracts.

pub mod agents;
pub mod contract;
pub mod export;
pub mod manifest;
pub mod policy;
mod policy_path;
pub mod yaml;

pub use policy::{
    DeploymentMode, EdgeLayer, EdgePolicy, EdgePolicyConfig, EdgeService, EdgeStats,
    GatewayContext, GatewayVerification,
};
