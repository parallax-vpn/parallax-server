//! Topology policy mutation endpoints and GUI workspace persistence endpoints
//! (peer color/tags, saved filter views, and saved node layouts — Step 17g-2).

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use parallax_core::{grants, gui, Config, Error as CoreError, Rule};
use parallax_store::gui_workspace::{
    BulkMetaOutcome, ColorPatch, LayoutOrientation, PeerMeta, TopologyLayout, TopologyView,
};
use parallax_store::Error as StoreError;

use crate::types::{
    AttachGrantPeersRequest, BulkPeerMetaRequest, CopyPeerAccessRequest, PeerMetaDto, PeerMetaMap,
    PromotePeerRulesRequest, SaveApplyResponse, SaveLayoutRequest, SaveViewRequest, SavedLayoutDto,
    SavedViewDto, SetPeerMetaRequest, TopologyPlanResponse, TopologyUnwireRequest,
    TopologyWireRequest, TopologyWorkspaceDto, WireEndpoint, WireTarget,
};

use super::auth::require_auth;
use super::mutate::to_plan_preview;
use super::security::{json_conflict, json_error, now_unix_secs, peer_ipv4, with_security};
use super::{ApplyOutcome, GuiState, WriteError};

type MutationResult = Result<(Vec<String>, String), (StatusCode, String)>;

fn core_err(err: CoreError) -> (StatusCode, String) {
    match err {
        CoreError::NotFound { .. } => (StatusCode::NOT_FOUND, err.to_string()),
        other => (StatusCode::BAD_REQUEST, other.to_string()),
    }
}

fn store_err(err: StoreError) -> Response {
    match err {
        StoreError::Invalid(msg) => json_error(StatusCode::BAD_REQUEST, msg),
        other => json_error(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
    }
}

fn to_peer_meta_map(items: Vec<PeerMeta>) -> PeerMetaMap {
    let mut out = BTreeMap::new();
    for m in items {
        out.insert(
            m.peer,
            PeerMetaDto {
                color: m.color,
                tags: m.tags,
            },
        );
    }
    out
}

fn to_view_dto(v: TopologyView) -> SavedViewDto {
    let filter = serde_json::from_str(&v.filter_json)
        .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
    SavedViewDto {
        id: v.id,
        name: v.name,
        filter,
        created_at: v.created_at,
        updated_at: v.updated_at,
    }
}

fn to_layout_dto(l: TopologyLayout) -> SavedLayoutDto {
    let positions = serde_json::from_str(&l.positions_json)
        .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
    SavedLayoutDto {
        id: l.id,
        name: l.name,
        orientation: l.orientation.as_str().to_string(),
        positions,
        created_at: l.created_at,
        updated_at: l.updated_at,
    }
}

fn to_save_response(outcome: ApplyOutcome) -> SaveApplyResponse {
    SaveApplyResponse {
        revision: outcome.revision,
        lines: outcome.lines,
        warnings: outcome.warnings,
        apply_error: outcome.apply_error,
    }
}

/// Convert a [`WireTarget`] into a core [`Rule`], checking that named networks
/// and services exist in `cfg` and that host/port syntax is valid.
fn parse_wire_rule(cfg: &Config, target: &WireTarget) -> Result<Rule, (StatusCode, String)> {
    match target {
        WireTarget::Grant { .. } => Err((
            StatusCode::BAD_REQUEST,
            "grant targets must be attached to a peer, not used as a rule".into(),
        )),
        WireTarget::Network { name } => {
            if cfg.network(name).is_none() {
                return Err((StatusCode::NOT_FOUND, format!("network '{name}' not found")));
            }
            Ok(Rule::Network { name: name.clone() })
        }
        WireTarget::Service { name } => {
            if cfg.service(name).is_none() {
                return Err((StatusCode::NOT_FOUND, format!("service '{name}' not found")));
            }
            Ok(Rule::Service { name: name.clone() })
        }
        WireTarget::Host { host, ports } => {
            let host = host.trim();
            if host.is_empty() {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "host must be an IPv4 address or hostname".into(),
                ));
            }
            let spec = if ports.is_empty() {
                format!("host:{host}")
            } else {
                let mut cleaned = Vec::with_capacity(ports.len());
                for p in ports {
                    let t = p.trim();
                    if t.is_empty() {
                        return Err((
                            StatusCode::BAD_REQUEST,
                            "port entry must not be empty".into(),
                        ));
                    }
                    cleaned.push(t);
                }
                format!("host:{host}:{}", cleaned.join(","))
            };
            spec.parse::<Rule>()
                .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
        }
        WireTarget::AllNetworks => Ok(Rule::AllNetworks),
        WireTarget::Internet => Ok(Rule::Internet),
        WireTarget::PublicDns => Ok(Rule::PublicDns),
        WireTarget::Gui => Ok(Rule::Gui),
    }
}

fn find_matching_rules(
    owner_label: &str,
    rules: &[Rule],
    target_id: &str,
) -> Result<Vec<Rule>, (StatusCode, String)> {
    // Check `all_networks` BEFORE allowing a per-network cut so an operator
    // never removes `network:<name>` only for `all_networks` to leave access
    // intact silently.
    if let Some(net) = target_id.strip_prefix("target:network:") {
        if rules.contains(&Rule::AllNetworks) {
            return Err((
                StatusCode::BAD_REQUEST,
                format!(
                    "{owner_label} reaches network '{net}' through all_networks; remove the all_networks rule directly"
                ),
            ));
        }
    }
    let matched: Vec<Rule> = rules
        .iter()
        .filter(|r| gui::rule_target_id(r) == target_id)
        .cloned()
        .collect();
    if !matched.is_empty() {
        return Ok(matched);
    }
    Err((
        StatusCode::BAD_REQUEST,
        format!("{owner_label} has no rule matching '{target_id}'"),
    ))
}

fn apply_wire(cfg: &mut Config, req: &TopologyWireRequest) -> MutationResult {
    match (&req.from, &req.to) {
        (WireEndpoint::Peer { name: peer }, WireTarget::Grant { name: grant }) => {
            grants::peer_add(cfg, peer, std::slice::from_ref(grant)).map_err(core_err)?;
            Ok((
                vec![peer.clone()],
                format!("Attach grant '{grant}' to peer '{peer}'"),
            ))
        }
        (WireEndpoint::Peer { name: peer }, target) => {
            if cfg.peer(peer).is_none() {
                return Err((StatusCode::NOT_FOUND, format!("peer '{peer}' not found")));
            }
            let rule = parse_wire_rule(cfg, target)?;
            grants::peer_add_rules(cfg, peer, std::slice::from_ref(&rule)).map_err(core_err)?;
            Ok((
                vec![peer.clone()],
                format!("Add direct rule '{rule}' to peer '{peer}'"),
            ))
        }
        (WireEndpoint::Grant { .. }, WireTarget::Grant { .. }) => Err((
            StatusCode::BAD_REQUEST,
            "cannot wire a grant to another grant".into(),
        )),
        (WireEndpoint::Grant { name: grant }, target) => {
            if cfg.grant(grant).is_none() {
                return Err((StatusCode::NOT_FOUND, format!("grant '{grant}' not found")));
            }
            let rule = parse_wire_rule(cfg, target)?;
            grants::add_rules(cfg, grant, std::slice::from_ref(&rule)).map_err(core_err)?;
            let affected = grants::holders(cfg, grant)
                .map_err(core_err)?
                .into_iter()
                .map(|p| p.name.clone())
                .collect();
            Ok((
                affected,
                format!("Add rule '{rule}' to shared grant '{grant}'"),
            ))
        }
    }
}

fn apply_unwire(cfg: &mut Config, req: &TopologyUnwireRequest) -> MutationResult {
    if let (Some(peer), Some(grant)) = (
        req.from.strip_prefix("peer:"),
        req.to.strip_prefix("grant:"),
    ) {
        grants::peer_remove(cfg, peer, &[grant.to_string()]).map_err(core_err)?;
        return Ok((
            vec![peer.to_string()],
            format!("Detach grant '{grant}' from peer '{peer}'"),
        ));
    }

    if let (Some(peer), true) = (
        req.from.strip_prefix("peer:"),
        req.to.starts_with("target:"),
    ) {
        let p = cfg
            .peer(peer)
            .ok_or_else(|| (StatusCode::NOT_FOUND, format!("peer '{peer}' not found")))?;
        let matched = find_matching_rules(&format!("peer '{peer}'"), &p.rules, &req.to)?;
        let label = matched
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        grants::peer_remove_rules(cfg, peer, &matched).map_err(core_err)?;
        return Ok((
            vec![peer.to_string()],
            format!("Remove direct rule '{label}' from peer '{peer}'"),
        ));
    }

    if let (Some(grant), true) = (
        req.from.strip_prefix("grant:"),
        req.to.starts_with("target:"),
    ) {
        let g = cfg
            .grant(grant)
            .ok_or_else(|| (StatusCode::NOT_FOUND, format!("grant '{grant}' not found")))?;
        let matched = find_matching_rules(&format!("grant '{grant}'"), &g.rules, &req.to)?;
        let label = matched
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        grants::remove_rules(cfg, grant, &matched).map_err(core_err)?;
        let affected = grants::holders(cfg, grant)
            .map_err(core_err)?
            .into_iter()
            .map(|p| p.name.clone())
            .collect();
        return Ok((
            affected,
            format!("Remove rule '{label}' from shared grant '{grant}'"),
        ));
    }

    Err((
        StatusCode::BAD_REQUEST,
        format!("unsupported wire endpoints '{}' -> '{}'", req.from, req.to),
    ))
}

fn apply_copy_access(cfg: &mut Config, req: &CopyPeerAccessRequest) -> MutationResult {
    grants::copy_peer_access(
        cfg,
        &req.from_peer,
        &req.to_peer,
        req.copy_grants,
        req.copy_rules,
    )
    .map_err(core_err)?;
    Ok((
        vec![req.to_peer.clone()],
        format!("Copy access from '{}' to '{}'", req.from_peer, req.to_peer),
    ))
}

fn apply_promote_rules(cfg: &mut Config, req: &PromotePeerRulesRequest) -> MutationResult {
    let grant_name = req.grant_name.trim();
    if grant_name.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "grant name must not be empty".into(),
        ));
    }
    let outcome = grants::promote_direct_rules(cfg, &req.peer, grant_name, &req.also_attach)
        .map_err(core_err)?;
    Ok((
        outcome.attached,
        format!(
            "Promote direct rules from '{}' into shared grant '{}'",
            req.peer, grant_name
        ),
    ))
}

fn apply_attach_grant_peers(cfg: &mut Config, req: &AttachGrantPeersRequest) -> MutationResult {
    if req.peers.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "select at least one peer to attach".into(),
        ));
    }
    let added = grants::attach(cfg, &req.grant, &req.peers).map_err(core_err)?;
    let count = added.added.len();
    Ok((
        added.added,
        format!("Attach shared grant '{}' to {count} peer(s)", req.grant),
    ))
}

async fn run_plan<F>(
    state: &GuiState,
    headers: &HeaderMap,
    ext: &Extensions,
    revision: u64,
    mutate: F,
) -> Response
where
    F: FnOnce(&mut Config) -> MutationResult,
{
    if let Err(resp) = require_auth(state, headers).await {
        return resp;
    }
    let Some(view) = state.backend.snapshot() else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Gateway configuration is still loading.",
        );
    };
    if view.revision != revision {
        return json_conflict(view.revision);
    }
    let mut candidate = (*view.config).clone();
    let (affected_peers, summary) = match mutate(&mut candidate) {
        Ok(res) => res,
        Err((status, msg)) => return json_error(status, msg),
    };
    let client_ip = peer_ipv4(ext);
    match state.backend.plan(candidate, revision, client_ip).await {
        Ok((rev, plan)) => with_security(
            Json(TopologyPlanResponse {
                plan: to_plan_preview(rev, plan),
                affected_peers,
                summary,
            })
            .into_response(),
            "no-store",
        ),
        Err(WriteError::Conflict { current_revision }) => json_conflict(current_revision),
        Err(WriteError::Failed(msg)) => json_error(StatusCode::BAD_REQUEST, msg),
    }
}

async fn run_save<F>(state: &GuiState, headers: &HeaderMap, revision: u64, mutate: F) -> Response
where
    F: FnOnce(&mut Config) -> MutationResult,
{
    if let Err(resp) = require_auth(state, headers).await {
        return resp;
    }
    let Some(view) = state.backend.snapshot() else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Gateway configuration is still loading.",
        );
    };
    if view.revision != revision {
        return json_conflict(view.revision);
    }
    let mut candidate = (*view.config).clone();
    if let Err((status, msg)) = mutate(&mut candidate) {
        return json_error(status, msg);
    }
    match state.backend.save(candidate, revision).await {
        Ok(outcome) => with_security(Json(to_save_response(outcome)).into_response(), "no-store"),
        Err(WriteError::Conflict { current_revision }) => json_conflict(current_revision),
        Err(WriteError::Failed(msg)) => json_error(StatusCode::BAD_REQUEST, msg),
    }
}

// ── Policy mutation handlers ────────────────────────────────────────────────

pub(crate) async fn api_wire_plan(
    State(state): State<GuiState>,
    headers: HeaderMap,
    ext: Extensions,
    Json(body): Json<TopologyWireRequest>,
) -> Response {
    run_plan(&state, &headers, &ext, body.revision, |cfg| {
        apply_wire(cfg, &body)
    })
    .await
}

pub(crate) async fn api_wire_save(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Json(body): Json<TopologyWireRequest>,
) -> Response {
    run_save(&state, &headers, body.revision, |cfg| {
        apply_wire(cfg, &body)
    })
    .await
}

pub(crate) async fn api_unwire_plan(
    State(state): State<GuiState>,
    headers: HeaderMap,
    ext: Extensions,
    Json(body): Json<TopologyUnwireRequest>,
) -> Response {
    run_plan(&state, &headers, &ext, body.revision, |cfg| {
        apply_unwire(cfg, &body)
    })
    .await
}

pub(crate) async fn api_unwire_save(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Json(body): Json<TopologyUnwireRequest>,
) -> Response {
    run_save(&state, &headers, body.revision, |cfg| {
        apply_unwire(cfg, &body)
    })
    .await
}

pub(crate) async fn api_copy_access_plan(
    State(state): State<GuiState>,
    headers: HeaderMap,
    ext: Extensions,
    Json(body): Json<CopyPeerAccessRequest>,
) -> Response {
    run_plan(&state, &headers, &ext, body.revision, |cfg| {
        apply_copy_access(cfg, &body)
    })
    .await
}

pub(crate) async fn api_copy_access_save(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Json(body): Json<CopyPeerAccessRequest>,
) -> Response {
    run_save(&state, &headers, body.revision, |cfg| {
        apply_copy_access(cfg, &body)
    })
    .await
}

pub(crate) async fn api_promote_rules_plan(
    State(state): State<GuiState>,
    headers: HeaderMap,
    ext: Extensions,
    Json(body): Json<PromotePeerRulesRequest>,
) -> Response {
    run_plan(&state, &headers, &ext, body.revision, |cfg| {
        apply_promote_rules(cfg, &body)
    })
    .await
}

pub(crate) async fn api_promote_rules_save(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Json(body): Json<PromotePeerRulesRequest>,
) -> Response {
    run_save(&state, &headers, body.revision, |cfg| {
        apply_promote_rules(cfg, &body)
    })
    .await
}

pub(crate) async fn api_attach_grant_peers_plan(
    State(state): State<GuiState>,
    headers: HeaderMap,
    ext: Extensions,
    Json(body): Json<AttachGrantPeersRequest>,
) -> Response {
    run_plan(&state, &headers, &ext, body.revision, |cfg| {
        apply_attach_grant_peers(cfg, &body)
    })
    .await
}

pub(crate) async fn api_attach_grant_peers_save(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Json(body): Json<AttachGrantPeersRequest>,
) -> Response {
    run_save(&state, &headers, body.revision, |cfg| {
        apply_attach_grant_peers(cfg, &body)
    })
    .await
}

// ── Workspace & peer presentation metadata handlers ─────────────────────────

pub(crate) async fn api_workspace(State(state): State<GuiState>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    let meta = match state.workspace.peer_meta().await {
        Ok(m) => to_peer_meta_map(m),
        Err(e) => return store_err(e),
    };
    let views = match state.workspace.list_views().await {
        Ok(vs) => vs.into_iter().map(to_view_dto).collect(),
        Err(e) => return store_err(e),
    };
    let layouts = match state.workspace.list_layouts().await {
        Ok(ls) => ls.into_iter().map(to_layout_dto).collect(),
        Err(e) => return store_err(e),
    };
    with_security(
        Json(TopologyWorkspaceDto {
            peer_meta: meta,
            views,
            layouts,
        })
        .into_response(),
        "no-store",
    )
}

pub(crate) async fn api_set_peer_meta(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Json(body): Json<SetPeerMetaRequest>,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    let color = body.color.as_deref().filter(|s| !s.trim().is_empty());
    match state
        .workspace
        .set_peer_meta(&body.peer, color, &body.tags)
        .await
    {
        Ok(true) => match state.workspace.peer_meta().await {
            Ok(all) => with_security(Json(to_peer_meta_map(all)).into_response(), "no-store"),
            Err(e) => store_err(e),
        },
        Ok(false) => json_error(
            StatusCode::NOT_FOUND,
            format!("peer '{}' not found", body.peer),
        ),
        Err(e) => store_err(e),
    }
}

pub(crate) async fn api_bulk_peer_meta(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Json(body): Json<BulkPeerMetaRequest>,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    let trimmed_color = body
        .color
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if body.clear_color && trimmed_color.is_some() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "cannot both set and clear peer color in the same request",
        );
    }
    let color_patch = if body.clear_color {
        ColorPatch::Clear
    } else if let Some(c) = trimmed_color {
        ColorPatch::Set(c)
    } else {
        ColorPatch::Keep
    };

    match state
        .workspace
        .bulk_update_peer_meta(&body.peers, color_patch, &body.add_tags, &body.remove_tags)
        .await
    {
        Ok(BulkMetaOutcome::Updated) => match state.workspace.peer_meta().await {
            Ok(all) => with_security(Json(to_peer_meta_map(all)).into_response(), "no-store"),
            Err(e) => store_err(e),
        },
        Ok(BulkMetaOutcome::MissingPeer(peer)) => {
            json_error(StatusCode::NOT_FOUND, format!("peer '{peer}' not found"))
        }
        Err(e) => store_err(e),
    }
}

pub(crate) async fn api_list_views(State(state): State<GuiState>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    match state.workspace.list_views().await {
        Ok(views) => with_security(
            Json(views.into_iter().map(to_view_dto).collect::<Vec<_>>()).into_response(),
            "no-store",
        ),
        Err(e) => store_err(e),
    }
}

pub(crate) async fn api_upsert_view(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Json(body): Json<SaveViewRequest>,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    if !body.filter.is_object() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "saved view filter must be a JSON object",
        );
    }
    if serde_json::from_value::<crate::ui::topology::layout::TopologyFilter>(body.filter.clone())
        .is_err()
    {
        return json_error(
            StatusCode::BAD_REQUEST,
            "saved view filter contains invalid field types",
        );
    }
    let filter_json = match serde_json::to_string(&body.filter) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::BAD_REQUEST, format!("invalid filter JSON: {e}")),
    };
    match state
        .workspace
        .upsert_view(&body.name, &filter_json, now_unix_secs())
        .await
    {
        Ok(view) => with_security(Json(to_view_dto(view)).into_response(), "no-store"),
        Err(e) => store_err(e),
    }
}

pub(crate) async fn api_delete_view(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    match state.workspace.delete_view(id).await {
        Ok(true) => with_security(StatusCode::NO_CONTENT.into_response(), "no-store"),
        Ok(false) => json_error(StatusCode::NOT_FOUND, format!("saved view {id} not found")),
        Err(e) => store_err(e),
    }
}

pub(crate) async fn api_list_layouts(
    State(state): State<GuiState>,
    headers: HeaderMap,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    match state.workspace.list_layouts().await {
        Ok(layouts) => with_security(
            Json(layouts.into_iter().map(to_layout_dto).collect::<Vec<_>>()).into_response(),
            "no-store",
        ),
        Err(e) => store_err(e),
    }
}

pub(crate) async fn api_upsert_layout(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Json(body): Json<SaveLayoutRequest>,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    let orientation: LayoutOrientation = match body.orientation.parse() {
        Ok(o) => o,
        Err(e) => return store_err(e),
    };
    let Some(pos_map) = body.positions.as_object() else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "saved layout positions must be a JSON object",
        );
    };
    for (node_id, val) in pos_map {
        let valid_pair = val.as_array().is_some_and(|arr| {
            arr.len() == 2
                && arr[0].as_f64().is_some_and(f64::is_finite)
                && arr[1].as_f64().is_some_and(f64::is_finite)
        });
        if !valid_pair {
            return json_error(
                StatusCode::BAD_REQUEST,
                format!("layout position for '{node_id}' must be a finite [x, y] pair"),
            );
        }
    }
    let positions_json = match serde_json::to_string(&body.positions) {
        Ok(s) => s,
        Err(e) => {
            return json_error(
                StatusCode::BAD_REQUEST,
                format!("invalid positions JSON: {e}"),
            )
        }
    };
    match state
        .workspace
        .upsert_layout(&body.name, orientation, &positions_json, now_unix_secs())
        .await
    {
        Ok(layout) => with_security(Json(to_layout_dto(layout)).into_response(), "no-store"),
        Err(e) => store_err(e),
    }
}

pub(crate) async fn api_delete_layout(
    State(state): State<GuiState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers).await {
        return resp;
    }
    match state.workspace.delete_layout(id).await {
        Ok(true) => with_security(StatusCode::NO_CONTENT.into_response(), "no-store"),
        Ok(false) => json_error(
            StatusCode::NOT_FOUND,
            format!("saved layout {id} not found"),
        ),
        Err(e) => store_err(e),
    }
}
