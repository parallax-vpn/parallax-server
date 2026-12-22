//! Shared JSON DTOs exchanged between the Axum server and the Dioxus WASM client.
//!
//! Kept free of server-only dependencies so the `wasm32-unknown-unknown` bundle
//! stays small and builds quickly.

use serde::{Deserialize, Serialize};

/// Authentication state returned by `GET /api/auth/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthStatus {
    pub needs_setup: bool,
    pub authenticated: bool,
    pub username: Option<String>,
    pub listen_label: String,
    /// Path hint for the one-time setup token file when `needs_setup` is true
    /// (never contains the token value itself).
    #[serde(default)]
    pub setup_token_hint: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordRequest {
    pub password: String,
    #[serde(default)]
    pub setup_token: Option<String>,
}

/// One row of `GET /api/auth/sessions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRow {
    /// Opaque random session identifier (never the cookie token or its digest).
    pub id: String,
    /// "Chrome on Windows", or "Unknown browser" for sessions without a saved label.
    pub device: String,
    /// Unix timestamp (seconds) when the session was created.
    pub created_at: i64,
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsResponse {
    pub sessions: Vec<SessionRow>,
}

/// Body of `POST /api/auth/sessions/revoke`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevokeSessionRequest {
    pub id: String,
}

/// Body of `POST /api/auth/password`.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
    /// Sign out every other browser (on unless the user unticks it).
    #[serde(default = "default_true")]
    pub sign_out_others: bool,
}

fn default_true() -> bool {
    true
}

impl std::fmt::Debug for ChangePasswordRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangePasswordRequest")
            .field("current_password", &"[REDACTED]")
            .field("new_password", &"[REDACTED]")
            .field("sign_out_others", &self.sign_out_others)
            .finish()
    }
}

impl std::fmt::Debug for PasswordRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasswordRequest")
            .field("password", &"[REDACTED]")
            .field(
                "setup_token",
                &self.setup_token.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorReply {
    pub error: String,
    /// Present on HTTP 409 revision conflicts so the UI can prompt a reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_revision: Option<u64>,
}

/// Live state event streamed over `GET /api/events` (SSE).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateEventDto {
    pub seq: u64,
    pub revision: u64,
    pub apply_error: Option<String>,
}

/// One generated artifact entry inside [`PlanPreview`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactDiffRow {
    pub path: String,
    pub change: String,
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

/// Validated preview of a candidate configuration edit shown in the
/// Review Diff -> Apply modal before committing changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPreview {
    pub revision: u64,
    pub valid: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub new_warnings: Vec<String>,
    pub lockout_warnings: Vec<String>,
    pub config_diff: String,
    pub artifacts: Vec<ArtifactDiffRow>,
    pub has_changes: bool,
}

/// Result returned after saving and applying a change or triggering re-apply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveApplyResponse {
    pub revision: u64,
    pub lines: Vec<String>,
    pub warnings: Vec<String>,
    pub apply_error: Option<String>,
}

/// Complete read-only gateway snapshot returned by `GET /api/snapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashboardSnapshot {
    pub overview: GatewayOverview,
    pub networks: Vec<NetworkRow>,
    pub services: Vec<ServiceRow>,
    pub grants: Vec<GrantRow>,
    pub peers: Vec<PeerRow>,
    pub headscale_nodes: Vec<HeadscaleNodeRow>,
    pub topology: TopologyDto,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayOverview {
    pub revision: u64,
    pub apply_error: Option<String>,
    pub firewall_backend: String,
    pub public_ip: Option<String>,
    pub headscale_url: String,
    pub headscale_connected: bool,
    pub peer_count: usize,
    pub wg_peer_count: usize,
    pub ts_peer_count: usize,
    pub grant_count: usize,
    pub tier_count: usize,
    pub network_count: usize,
    pub service_count: usize,
    pub log_level: String,
    pub log_dns: bool,
    pub backup_summary: String,
    pub listeners: Vec<ListenerRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerRow {
    pub name: String,
    pub address: String,
    pub status: String,
    pub badge: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkRow {
    pub name: String,
    pub interface: String,
    pub subnet: String,
    pub mapped_to: Option<String>,
    pub gateway_address: Option<String>,
    pub domains: Vec<String>,
    pub upstream_dns: Vec<String>,
    pub masquerade: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceRow {
    pub name: String,
    pub host: String,
    pub resolved: Vec<String>,
    pub ports: Vec<String>,
    pub proxied: bool,
    pub hostnames: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantRow {
    pub name: String,
    pub everyone: bool,
    pub has_gui: bool,
    pub log: Option<String>,
    pub log_dns: Option<bool>,
    pub rules: Vec<String>,
    /// Canonical topology target ID parallel to `rules` (from `parallax_core::gui::rule_target_id`).
    #[serde(default)]
    pub rule_targets: Vec<String>,
    pub peers: Vec<String>,
}

/// Canonical peer accent color keys paired with display labels (matches
/// `parallax_store::gui_workspace::PEER_COLORS`).
pub const PEER_COLORS: [(&str, &str); 6] = [
    ("sky", "Sky"),
    ("violet", "Violet"),
    ("rose", "Rose"),
    ("amber", "Amber"),
    ("emerald", "Emerald"),
    ("slate", "Slate"),
];

/// Presentation metadata for one peer (`color` and ordered `tags`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerMetaDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Peer name -> presentation metadata (`color`, `tags`).
pub type PeerMetaMap = std::collections::BTreeMap<String, PeerMetaDto>;

/// `POST /api/peers/meta`: set or clear a peer's color and tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPeerMetaRequest {
    pub peer: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// `POST /api/peers/meta/bulk`: atomically patch color and/or tags across one
/// or more peers. Set `clear_color: true` to remove color, `color: Some(c)` to
/// set it, or leave both unset/false to keep the stored color unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BulkPeerMetaRequest {
    pub peers: Vec<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub clear_color: bool,
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
}

/// One saved topology filter preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedViewDto {
    pub id: i64,
    pub name: String,
    pub filter: serde_json::Value,
    pub created_at: i64,
    pub updated_at: i64,
}

/// `POST /api/workspace/views`: create or update a saved filter view by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveViewRequest {
    pub name: String,
    pub filter: serde_json::Value,
}

/// One saved topology node coordinate snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLayoutDto {
    pub id: i64,
    pub name: String,
    pub orientation: String,
    pub positions: serde_json::Value,
    pub created_at: i64,
    pub updated_at: i64,
}

/// `POST /api/workspace/layouts`: create or update a saved node layout by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveLayoutRequest {
    pub name: String,
    pub orientation: String,
    pub positions: serde_json::Value,
}

/// Combined GUI workspace state returned by `GET /api/workspace`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyWorkspaceDto {
    pub peer_meta: PeerMetaMap,
    pub views: Vec<SavedViewDto>,
    pub layouts: Vec<SavedLayoutDto>,
}

/// Source endpoint when creating a wire in the topology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WireEndpoint {
    Peer { name: String },
    Grant { name: String },
}

/// Destination endpoint when creating a wire in the topology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WireTarget {
    Grant {
        name: String,
    },
    Network {
        name: String,
    },
    Service {
        name: String,
    },
    Host {
        host: String,
        #[serde(default)]
        ports: Vec<String>,
    },
    AllNetworks,
    Internet,
    PublicDns,
    Gui,
}

/// `POST /api/topology/wire[/plan]`: connect a peer or grant to a target or grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyWireRequest {
    pub revision: u64,
    pub from: WireEndpoint,
    pub to: WireTarget,
}

/// `POST /api/topology/unwire[/plan]`: cut a direct wire, detach a grant, or remove a rule from a grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopologyUnwireRequest {
    pub revision: u64,
    pub from: String,
    pub to: String,
}

/// `POST /api/peers/access/copy[/plan]`: copy grants and/or direct rules between peers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyPeerAccessRequest {
    pub revision: u64,
    pub from_peer: String,
    pub to_peer: String,
    #[serde(default = "default_true")]
    pub copy_grants: bool,
    #[serde(default = "default_true")]
    pub copy_rules: bool,
}

/// `POST /api/peers/rules/promote[/plan]`: promote a peer's direct rules to a new shared grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromotePeerRulesRequest {
    pub revision: u64,
    pub peer: String,
    pub grant_name: String,
    #[serde(default)]
    pub also_attach: Vec<String>,
}

/// `POST /api/peers/grants/attach[/plan]`: attach a shared grant to one or more peers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachGrantPeersRequest {
    pub revision: u64,
    pub grant: String,
    pub peers: Vec<String>,
}

/// Validated topology mutation preview including affected peer blast-radius metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyPlanResponse {
    pub plan: PlanPreview,
    pub affected_peers: Vec<String>,
    pub summary: String,
}

/// The device icon chosen for each peer (`GET /api/peer-icons`): peer name to icon key. A peer
/// with no entry gets the default icon.
pub type PeerIcons = std::collections::BTreeMap<String, String>;

/// `POST /api/peer-icons`: choose `peer`'s icon, or clear it with `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerIconRequest {
    pub peer: String,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerRow {
    pub name: String,
    pub transport: String,
    pub active: bool,
    pub enabled: bool,
    pub expires: Option<String>,
    pub identity: String,
    pub addresses: Vec<String>,
    pub tier_label: Option<String>,
    pub grants: Vec<String>,
    pub everyone_grants: Vec<String>,
    #[serde(default)]
    pub direct_rules: Vec<String>,
    /// Canonical topology target ID parallel to `direct_rules`.
    #[serde(default)]
    pub direct_rule_targets: Vec<String>,
    pub log_level: String,
    pub log_dns: bool,
    pub can_reach_gui: bool,
    pub public_dns: bool,
    pub internet: bool,
    pub dns_zones: Vec<String>,
    pub dns_hostnames: Vec<String>,
    pub reaches: Vec<ReachRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReachRow {
    pub label: String,
    pub target: String,
    pub real: Option<String>,
    pub ports: String,
    pub mode: String,
    #[serde(default)]
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadscaleNodeRow {
    pub id: u64,
    pub name: String,
    pub user: String,
    pub address: String,
    pub routes: Vec<String>,
    pub mapped_peer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyDto {
    pub peers: Vec<TopoPeer>,
    pub grants: Vec<TopoGrant>,
    pub targets: Vec<TopoTarget>,
    pub edges: Vec<TopoEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopoPeer {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub active: bool,
    pub subtitle: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopoGrant {
    pub id: String,
    pub name: String,
    pub everyone: bool,
    pub has_gui: bool,
    pub attached_count: usize,
    pub subtitle: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopoTarget {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub subtitle: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopoEdge {
    pub from: String,
    pub to: String,
    pub kind: String,
}

/// Read-only activity records returned by `GET /api/logs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogsResponse {
    pub records: Vec<ActivityRow>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityRow {
    pub id: i64,
    pub at: i64,
    pub peer: String,
    pub transport: String,
    pub device: Option<String>,
    pub kind: String,
    pub target: String,
    pub detail: String,
    pub verdict: String,
}
