//! Pure Rust topology layout, filtering, camera fit, bezier wire routing,
//! marquee intersection, and multi-select alignment math (Step 17g-2).
//!
//! Kept free of browser APIs so every geometry invariant is unit-tested in
//! `cargo test`.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::types::{
    PeerIcons, PeerMetaMap, TopoEdge, TopoGrant, TopoPeer, TopoTarget, TopologyDto,
};

/// Node card geometry on the artboard (world coordinates in CSS pixels).
pub const PEER_W: f64 = 224.0;
pub const PEER_H: f64 = 72.0;
pub const GRANT_W: f64 = 178.0;
pub const GRANT_H: f64 = 38.0;
pub const TARGET_W: f64 = 224.0;
pub const TARGET_H: f64 = 66.0;

pub const MIN_ZOOM: f64 = 0.25;
pub const MAX_ZOOM: f64 = 2.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    /// Clients left -> Shared Grants center -> Destinations right.
    #[default]
    Horizontal,
    /// Clients top -> Shared Grants middle -> Destinations bottom.
    Vertical,
}

impl Orientation {
    pub fn as_str(self) -> &'static str {
        match self {
            Orientation::Horizontal => "horizontal",
            Orientation::Vertical => "vertical",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "vertical" => Orientation::Vertical,
            _ => Orientation::Horizontal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Artboard,
    TreeByPeer,
    TreeByTarget,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignAxis {
    Row,
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn cx(&self) -> f64 {
        self.x + self.w * 0.5
    }
    pub fn cy(&self) -> f64 {
        self.y + self.h * 0.5
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            x: 48.0,
            y: 48.0,
            scale: 1.0,
        }
    }
}

impl Camera {
    /// Convert screen offset inside the canvas viewport into world coordinates.
    pub fn screen_to_world(self, sx: f64, sy: f64) -> (f64, f64) {
        ((sx - self.x) / self.scale, (sy - self.y) / self.scale)
    }

    /// Zoom around a focal point `(sx, sy)` in canvas viewport coordinates.
    pub fn zoom_at(self, factor: f64, sx: f64, sy: f64) -> Self {
        let next_scale = (self.scale * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let (wx, wy) = self.screen_to_world(sx, sy);
        Self {
            x: sx - wx * next_scale,
            y: sy - wy * next_scale,
            scale: next_scale,
        }
    }
}

/// Persisted filter preset schema stored in `gui_topology_views.filter_json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyFilter {
    #[serde(default)]
    pub search: String,
    /// `"all"`, `"wireguard"`, or `"tailscale"`.
    #[serde(default = "default_all")]
    pub transport: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub icons: Vec<String>,
    /// `"all"`, `"shared"`, or `"everyone"`.
    #[serde(default = "default_all")]
    pub grant_kind: String,
    /// `"all"`, `"network"`, `"service"`, `"host"`, `"gui"`, `"dns"`, or `"internet"`.
    #[serde(default = "default_all")]
    pub target_kind: String,
}

impl Default for TopologyFilter {
    fn default() -> Self {
        Self {
            search: String::new(),
            transport: default_all(),
            tags: Vec::new(),
            colors: Vec::new(),
            icons: Vec::new(),
            grant_kind: default_all(),
            target_kind: default_all(),
        }
    }
}

fn default_all() -> String {
    "all".to_string()
}

impl TopologyFilter {
    pub fn is_empty(&self) -> bool {
        self.search.trim().is_empty()
            && self.transport == "all"
            && self.tags.is_empty()
            && self.colors.is_empty()
            && self.icons.is_empty()
            && self.grant_kind == "all"
            && self.target_kind == "all"
    }

    pub fn active_count(&self) -> usize {
        let mut n = 0;
        if !self.search.trim().is_empty() {
            n += 1;
        }
        if self.transport != "all" {
            n += 1;
        }
        n += self.tags.len();
        n += self.colors.len();
        n += self.icons.len();
        if self.grant_kind != "all" {
            n += 1;
        }
        if self.target_kind != "all" {
            n += 1;
        }
        n
    }

    pub fn try_from_json(val: &serde_json::Value) -> Result<Self, String> {
        let mut f = serde_json::from_value::<Self>(val.clone())
            .map_err(|e| format!("saved view filter could not be parsed: {e}"))?;
        if f.transport.is_empty() {
            f.transport = default_all();
        }
        if f.grant_kind.is_empty() {
            f.grant_kind = default_all();
        }
        if f.target_kind.is_empty() {
            f.target_kind = default_all();
        }
        Ok(f)
    }
}

/// Filtered subset of [`TopologyDto`] ready for rendering in Artboard or Tree mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilteredGraph {
    pub peers: Vec<TopoPeer>,
    pub grants: Vec<TopoGrant>,
    pub targets: Vec<TopoTarget>,
    pub edges: Vec<TopoEdge>,
}

/// Apply [`TopologyFilter`] across peers, grants, targets, and edges.
pub fn filter_topology(
    topology: &TopologyDto,
    peer_meta: &PeerMetaMap,
    peer_icons: &PeerIcons,
    filter: &TopologyFilter,
) -> FilteredGraph {
    let q = filter.search.trim().to_ascii_lowercase();

    let peers: Vec<TopoPeer> = topology
        .peers
        .iter()
        .filter(|p| {
            if filter.transport != "all" && p.transport != filter.transport {
                return false;
            }
            let meta = peer_meta.get(&p.name);
            if !filter.tags.is_empty() {
                let p_tags = meta.map(|m| m.tags.as_slice()).unwrap_or(&[]);
                if !filter.tags.iter().any(|t| p_tags.contains(t)) {
                    return false;
                }
            }
            if !filter.colors.is_empty() {
                let p_color = meta.and_then(|m| m.color.as_deref());
                if !p_color.is_some_and(|c| filter.colors.iter().any(|fc| fc == c)) {
                    return false;
                }
            }
            if !filter.icons.is_empty() {
                let icon = peer_icons
                    .get(&p.name)
                    .map(String::as_str)
                    .unwrap_or(crate::ui::device_icons::DEFAULT_DEVICE_ICON);
                if !filter.icons.iter().any(|fi| fi == icon) {
                    return false;
                }
            }
            if !q.is_empty() {
                let tag_match = meta
                    .is_some_and(|m| m.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q)));
                let text_match = p.name.to_ascii_lowercase().contains(&q)
                    || p.subtitle.to_ascii_lowercase().contains(&q);
                if !text_match && !tag_match {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    let grants: Vec<TopoGrant> = topology
        .grants
        .iter()
        .filter(|g| {
            match filter.grant_kind.as_str() {
                "shared" if g.everyone => return false,
                "everyone" if !g.everyone => return false,
                _ => {}
            }
            true
        })
        .cloned()
        .collect();

    let targets: Vec<TopoTarget> = topology
        .targets
        .iter()
        .filter(|t| filter.target_kind == "all" || t.kind == filter.target_kind)
        .cloned()
        .collect();

    let peer_ids: HashSet<&str> = peers.iter().map(|p| p.id.as_str()).collect();
    let grant_ids: HashSet<&str> = grants.iter().map(|g| g.id.as_str()).collect();
    let target_ids: HashSet<&str> = targets.iter().map(|t| t.id.as_str()).collect();

    // When a peer-specific filter is active (search/transport/tags/colors/icons),
    // keep grants and targets that either match directly or are connected to
    // the visible peers, unless the user explicitly filtered grants/targets only.
    let peer_filtered = !q.is_empty()
        || filter.transport != "all"
        || !filter.tags.is_empty()
        || !filter.colors.is_empty()
        || !filter.icons.is_empty();

    let (grants, targets) = if peer_filtered {
        let mut linked_grants = HashSet::new();
        let mut linked_targets = HashSet::new();
        for e in &topology.edges {
            if peer_ids.contains(e.from.as_str()) {
                if grant_ids.contains(e.to.as_str()) {
                    linked_grants.insert(e.to.as_str());
                } else if target_ids.contains(e.to.as_str()) {
                    linked_targets.insert(e.to.as_str());
                }
            }
        }
        for e in &topology.edges {
            if linked_grants.contains(e.from.as_str()) && target_ids.contains(e.to.as_str()) {
                linked_targets.insert(e.to.as_str());
            }
        }
        let g_out: Vec<TopoGrant> = grants
            .into_iter()
            .filter(|g| {
                linked_grants.contains(g.id.as_str())
                    || (!q.is_empty() && g.name.to_ascii_lowercase().contains(&q))
            })
            .collect();
        let t_out: Vec<TopoTarget> = targets
            .into_iter()
            .filter(|t| {
                linked_targets.contains(t.id.as_str())
                    || (!q.is_empty()
                        && (t.name.to_ascii_lowercase().contains(&q)
                            || t.subtitle.to_ascii_lowercase().contains(&q)))
            })
            .collect();
        (g_out, t_out)
    } else {
        (grants, targets)
    };

    let visible: HashSet<&str> = peers
        .iter()
        .map(|p| p.id.as_str())
        .chain(grants.iter().map(|g| g.id.as_str()))
        .chain(targets.iter().map(|t| t.id.as_str()))
        .collect();

    let edges: Vec<TopoEdge> = topology
        .edges
        .iter()
        .filter(|e| visible.contains(e.from.as_str()) && visible.contains(e.to.as_str()))
        .cloned()
        .collect();

    FilteredGraph {
        peers,
        grants,
        targets,
        edges,
    }
}

/// Dimensions of a node given its ID prefix (`peer:`, `grant:`, `target:`).
pub fn node_size(id: &str) -> (f64, f64) {
    if id.starts_with("peer:") {
        (PEER_W, PEER_H)
    } else if id.starts_with("grant:") {
        (GRANT_W, GRANT_H)
    } else {
        (TARGET_W, TARGET_H)
    }
}

/// Compute a deterministic, non-overlapping 3-band tidy layout for all visible
/// nodes, centering shared grant hubs between their attached peers and targets.
pub fn compute_tidy_layout(
    graph: &FilteredGraph,
    orientation: Orientation,
) -> BTreeMap<String, (f64, f64)> {
    let mut pos: BTreeMap<String, (f64, f64)> = BTreeMap::new();

    match orientation {
        Orientation::Horizontal => {
            const PAD_X: f64 = 40.0;
            const PAD_Y: f64 = 48.0;
            const ROW_GAP: f64 = 18.0;
            const GRANT_GAP: f64 = 20.0;
            const COL_GAP: f64 = 160.0;

            let peer_x = PAD_X;
            let grant_x = peer_x + PEER_W + COL_GAP;
            let target_x = grant_x + GRANT_W + COL_GAP;

            for (i, p) in graph.peers.iter().enumerate() {
                pos.insert(
                    p.id.clone(),
                    (peer_x, PAD_Y + i as f64 * (PEER_H + ROW_GAP)),
                );
            }
            for (i, t) in graph.targets.iter().enumerate() {
                pos.insert(
                    t.id.clone(),
                    (target_x, PAD_Y + i as f64 * (TARGET_H + ROW_GAP)),
                );
            }

            let mut hubs: Vec<(usize, f64)> = graph
                .grants
                .iter()
                .enumerate()
                .map(|(gi, g)| {
                    let mut ys = Vec::new();
                    for e in &graph.edges {
                        if e.to == g.id {
                            if let Some(&(_, py)) = pos.get(&e.from) {
                                ys.push(py + PEER_H * 0.5);
                            }
                        } else if e.from == g.id {
                            if let Some(&(_, ty)) = pos.get(&e.to) {
                                ys.push(ty + TARGET_H * 0.5);
                            }
                        }
                    }
                    let pref = if ys.is_empty() {
                        PAD_Y + gi as f64 * (GRANT_H + GRANT_GAP) + GRANT_H * 0.5
                    } else {
                        ys.iter().sum::<f64>() / ys.len() as f64
                    };
                    (gi, pref)
                })
                .collect();
            hubs.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

            let mut next_top = PAD_Y;
            for (gi, pref_cy) in hubs {
                let top = (pref_cy - GRANT_H * 0.5).max(next_top);
                pos.insert(graph.grants[gi].id.clone(), (grant_x, top));
                next_top = top + GRANT_H + GRANT_GAP;
            }
        }
        Orientation::Vertical => {
            const PAD_X: f64 = 48.0;
            const PAD_Y: f64 = 40.0;
            const ITEM_GAP: f64 = 24.0;
            const BAND_GAP: f64 = 132.0;

            let peer_y = PAD_Y;
            let grant_y = peer_y + PEER_H + BAND_GAP;
            let target_y = grant_y + GRANT_H + BAND_GAP;

            let peers_span = graph.peers.len() as f64 * PEER_W
                + graph.peers.len().saturating_sub(1) as f64 * ITEM_GAP;
            let targets_span = graph.targets.len() as f64 * TARGET_W
                + graph.targets.len().saturating_sub(1) as f64 * ITEM_GAP;
            let max_span = peers_span.max(targets_span);

            let peer_start_x = PAD_X + (max_span - peers_span) * 0.5;
            let target_start_x = PAD_X + (max_span - targets_span) * 0.5;

            for (i, p) in graph.peers.iter().enumerate() {
                pos.insert(
                    p.id.clone(),
                    (peer_start_x + i as f64 * (PEER_W + ITEM_GAP), peer_y),
                );
            }
            for (i, t) in graph.targets.iter().enumerate() {
                pos.insert(
                    t.id.clone(),
                    (target_start_x + i as f64 * (TARGET_W + ITEM_GAP), target_y),
                );
            }

            let mut hubs: Vec<(usize, f64)> = graph
                .grants
                .iter()
                .enumerate()
                .map(|(gi, g)| {
                    let mut xs = Vec::new();
                    for e in &graph.edges {
                        if e.to == g.id {
                            if let Some(&(px, _)) = pos.get(&e.from) {
                                xs.push(px + PEER_W * 0.5);
                            }
                        } else if e.from == g.id {
                            if let Some(&(tx, _)) = pos.get(&e.to) {
                                xs.push(tx + TARGET_W * 0.5);
                            }
                        }
                    }
                    let pref = if xs.is_empty() {
                        PAD_X + gi as f64 * (GRANT_W + ITEM_GAP) + GRANT_W * 0.5
                    } else {
                        xs.iter().sum::<f64>() / xs.len() as f64
                    };
                    (gi, pref)
                })
                .collect();
            hubs.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

            let mut next_left = PAD_X;
            for (gi, pref_cx) in hubs {
                let left = (pref_cx - GRANT_W * 0.5).max(next_left);
                pos.insert(graph.grants[gi].id.clone(), (left, grant_y));
                next_left = left + GRANT_W + ITEM_GAP;
            }
        }
    }

    pos
}

/// Resolve every visible node's world [`Rect`] by overlaying custom coordinates
/// onto the tidy baseline (so newly added peers/targets always get a valid spot).
pub fn resolve_rects(
    graph: &FilteredGraph,
    orientation: Orientation,
    overrides: &BTreeMap<String, (f64, f64)>,
) -> BTreeMap<String, Rect> {
    let base = compute_tidy_layout(graph, orientation);
    let mut out = BTreeMap::new();
    for (id, (bx, by)) in base {
        let (x, y) = overrides.get(&id).copied().unwrap_or((bx, by));
        let (w, h) = node_size(&id);
        out.insert(id, Rect { x, y, w, h });
    }
    out
}

/// Parse persisted `positions_json` (`{ "peer:laptop": [x, y], ... }`) into a
/// coordinate map, ignoring malformed or non-finite entries.
pub fn parse_positions_json(val: &serde_json::Value) -> BTreeMap<String, (f64, f64)> {
    let mut out = BTreeMap::new();
    let Some(obj) = val.as_object() else {
        return out;
    };
    for (k, v) in obj {
        if let Some(arr) = v.as_array() {
            if arr.len() == 2 {
                if let (Some(x), Some(y)) = (arr[0].as_f64(), arr[1].as_f64()) {
                    if x.is_finite() && y.is_finite() {
                        out.insert(k.clone(), (x, y));
                    }
                }
            }
        }
    }
    out
}

/// Serialize node coordinates into the compact `{ "id": [x, y] }` JSON object
/// stored in `gui_topology_layouts.positions_json`.
pub fn positions_to_json(positions: &BTreeMap<String, (f64, f64)>) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (k, &(x, y)) in positions {
        if x.is_finite() && y.is_finite() {
            map.insert(
                k.clone(),
                serde_json::json!([(x * 10.0).round() / 10.0, (y * 10.0).round() / 10.0]),
            );
        }
    }
    serde_json::Value::Object(map)
}

/// Compute a camera that fits `rects` cleanly inside `(viewport_w, viewport_h)`.
pub fn compute_fit_camera(rects: &[Rect], viewport_w: f64, viewport_h: f64, pad: f64) -> Camera {
    if rects.is_empty() || viewport_w <= 1.0 || viewport_h <= 1.0 {
        return Camera::default();
    }
    let min_x = rects.iter().map(|r| r.x).fold(f64::INFINITY, f64::min);
    let min_y = rects.iter().map(|r| r.y).fold(f64::INFINITY, f64::min);
    let max_x = rects
        .iter()
        .map(Rect::right)
        .fold(f64::NEG_INFINITY, f64::max);
    let max_y = rects
        .iter()
        .map(Rect::bottom)
        .fold(f64::NEG_INFINITY, f64::max);

    let content_w = (max_x - min_x).max(1.0);
    let content_h = (max_y - min_y).max(1.0);
    let avail_w = (viewport_w - pad * 2.0).max(80.0);
    let avail_h = (viewport_h - pad * 2.0).max(80.0);
    let scale = (avail_w / content_w)
        .min(avail_h / content_h)
        .clamp(MIN_ZOOM, 1.15);

    let x = (viewport_w - content_w * scale) * 0.5 - min_x * scale;
    let y = (viewport_h - content_h * scale) * 0.5 - min_y * scale;
    Camera { x, y, scale }
}

/// Smooth cubic SVG bezier path between two node rects, accounting for canvas
/// orientation and subtly arcing direct 1-hop wires so they remain readable
/// around shared-grant hubs.
pub fn compute_wire_path(
    from: Rect,
    to: Rect,
    orientation: Orientation,
    is_direct: bool,
) -> (String, (f64, f64)) {
    match orientation {
        Orientation::Horizontal => {
            let x1 = from.right();
            let y1 = from.cy();
            let x2 = to.x;
            let y2 = to.cy();
            let dx = ((x2 - x1).abs() * 0.45).max(52.0);
            let arc = if is_direct && (y2 - y1).abs() < 48.0 {
                -38.0
            } else {
                0.0
            };
            let cx1 = x1 + dx;
            let cy1 = y1 + arc;
            let cx2 = x2 - dx;
            let cy2 = y2 + arc;
            let mid = (
                0.125 * x1 + 0.375 * cx1 + 0.375 * cx2 + 0.125 * x2,
                0.125 * y1 + 0.375 * cy1 + 0.375 * cy2 + 0.125 * y2,
            );
            (
                format!(
                    "M {x1:.1} {y1:.1} C {cx1:.1} {cy1:.1}, {cx2:.1} {cy2:.1}, {x2:.1} {y2:.1}"
                ),
                mid,
            )
        }
        Orientation::Vertical => {
            let x1 = from.cx();
            let y1 = from.bottom();
            let x2 = to.cx();
            let y2 = to.y;
            let dy = ((y2 - y1).abs() * 0.45).max(48.0);
            let arc = if is_direct && (x2 - x1).abs() < 56.0 {
                44.0
            } else {
                0.0
            };
            let cx1 = x1 + arc;
            let cy1 = y1 + dy;
            let cx2 = x2 + arc;
            let cy2 = y2 - dy;
            let mid = (
                0.125 * x1 + 0.375 * cx1 + 0.375 * cx2 + 0.125 * x2,
                0.125 * y1 + 0.375 * cy1 + 0.375 * cy2 + 0.125 * y2,
            );
            (
                format!(
                    "M {x1:.1} {y1:.1} C {cx1:.1} {cy1:.1}, {cx2:.1} {cy2:.1}, {x2:.1} {y2:.1}"
                ),
                mid,
            )
        }
    }
}

/// Axis-aligned rectangle intersection test for marquee selection.
pub fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.x <= b.right() && a.right() >= b.x && a.y <= b.bottom() && a.bottom() >= b.y
}

/// Align selected nodes along a shared horizontal row or vertical column,
/// returning ONLY the updated positions of the selected nodes so callers can
/// merge them into existing overrides without losing hidden nodes' coordinates.
pub fn align_selection(
    rects: &BTreeMap<String, Rect>,
    selected: &HashSet<String>,
    axis: AlignAxis,
) -> BTreeMap<String, (f64, f64)> {
    let mut out: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    if selected.len() < 2 {
        return out;
    }

    let mut items: Vec<(String, Rect)> = selected
        .iter()
        .filter_map(|id| rects.get(id).map(|&r| (id.clone(), r)))
        .collect();
    if items.len() < 2 {
        return out;
    }

    match axis {
        AlignAxis::Row => {
            let avg_cy = items.iter().map(|(_, r)| r.cy()).sum::<f64>() / items.len() as f64;
            items.sort_by(|a, b| a.1.x.total_cmp(&b.1.x).then_with(|| a.0.cmp(&b.0)));
            let mut cursor_x = items[0].1.x;
            for (id, r) in items {
                let x = r.x.max(cursor_x);
                let y = avg_cy - r.h * 0.5;
                out.insert(id, (x, y));
                cursor_x = x + r.w + 20.0;
            }
        }
        AlignAxis::Column => {
            let avg_cx = items.iter().map(|(_, r)| r.cx()).sum::<f64>() / items.len() as f64;
            items.sort_by(|a, b| a.1.y.total_cmp(&b.1.y).then_with(|| a.0.cmp(&b.0)));
            let mut cursor_y = items[0].1.y;
            for (id, r) in items {
                let x = avg_cx - r.w * 0.5;
                let y = r.y.max(cursor_y);
                out.insert(id, (x, y));
                cursor_y = y + r.h + 16.0;
            }
        }
    }
    out
}

/// Connected subgraph (node IDs + edge indices) reachable from any node in `seeds`.
pub fn compute_connected_multi(
    edges: &[TopoEdge],
    seeds: &HashSet<String>,
) -> Option<(HashSet<String>, HashSet<usize>)> {
    if seeds.is_empty() {
        return None;
    }
    let mut nodes = seeds.clone();
    let mut hit_edges = HashSet::new();

    for seed in seeds {
        if seed.starts_with("peer:") {
            for (i, e) in edges.iter().enumerate() {
                if e.from == *seed {
                    nodes.insert(e.to.clone());
                    hit_edges.insert(i);
                    for (j, e2) in edges.iter().enumerate() {
                        if e2.from == e.to {
                            nodes.insert(e2.to.clone());
                            hit_edges.insert(j);
                        }
                    }
                }
            }
        } else if seed.starts_with("grant:") {
            for (i, e) in edges.iter().enumerate() {
                if e.to == *seed {
                    nodes.insert(e.from.clone());
                    hit_edges.insert(i);
                }
                if e.from == *seed {
                    nodes.insert(e.to.clone());
                    hit_edges.insert(i);
                }
            }
        } else if seed.starts_with("target:") {
            for (i, e) in edges.iter().enumerate() {
                if e.to == *seed {
                    nodes.insert(e.from.clone());
                    hit_edges.insert(i);
                    for (j, e2) in edges.iter().enumerate() {
                        if e2.to == e.from {
                            nodes.insert(e2.from.clone());
                            hit_edges.insert(j);
                        }
                    }
                }
            }
        }
    }

    Some((nodes, hit_edges))
}

/// CSS accent class suffix for a peer color key.
pub fn peer_color_class(color: Option<&str>) -> &'static str {
    match color {
        Some("sky") => "px-accent-sky",
        Some("violet") => "px-accent-violet",
        Some("rose") => "px-accent-rose",
        Some("amber") => "px-accent-amber",
        Some("emerald") => "px-accent-emerald",
        Some("slate") => "px-accent-slate",
        _ => "",
    }
}

/// CSS variable for a peer accent dot swatch.
pub fn peer_color_var(color: &str) -> &'static str {
    match color {
        "sky" => "var(--px-accent-sky)",
        "violet" => "var(--px-accent-violet)",
        "rose" => "var(--px-accent-rose)",
        "amber" => "var(--px-accent-amber)",
        "emerald" => "var(--px-accent-emerald)",
        "slate" => "var(--px-accent-slate)",
        _ => "var(--px-muted)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::PeerMetaDto;

    fn sample_topology() -> TopologyDto {
        TopologyDto {
            peers: vec![
                TopoPeer {
                    id: "peer:laptop".into(),
                    name: "laptop".into(),
                    transport: "wireguard".into(),
                    active: true,
                    subtitle: "10.8.0.2 · Split".into(),
                },
                TopoPeer {
                    id: "peer:sister-phone".into(),
                    name: "sister-phone".into(),
                    transport: "tailscale".into(),
                    active: true,
                    subtitle: "sister@ · 1 node".into(),
                },
            ],
            grants: vec![
                TopoGrant {
                    id: "grant:personal".into(),
                    name: "personal".into(),
                    everyone: false,
                    has_gui: true,
                    attached_count: 1,
                    subtitle: "all_networks · gui".into(),
                },
                TopoGrant {
                    id: "grant:family".into(),
                    name: "family".into(),
                    everyone: false,
                    has_gui: false,
                    attached_count: 1,
                    subtitle: "service:immich".into(),
                },
            ],
            targets: vec![
                TopoTarget {
                    id: "target:network:home".into(),
                    name: "home".into(),
                    kind: "network".into(),
                    subtitle: "198.18.1.0/24 → 192.168.1.0/24".into(),
                },
                TopoTarget {
                    id: "target:service:immich".into(),
                    name: "immich".into(),
                    kind: "service".into(),
                    subtitle: "photos.home.arpa".into(),
                },
            ],
            edges: vec![
                TopoEdge {
                    from: "peer:laptop".into(),
                    to: "grant:personal".into(),
                    kind: "wireguard".into(),
                },
                TopoEdge {
                    from: "grant:personal".into(),
                    to: "target:network:home".into(),
                    kind: "wireguard".into(),
                },
                TopoEdge {
                    from: "peer:sister-phone".into(),
                    to: "grant:family".into(),
                    kind: "tailscale".into(),
                },
                TopoEdge {
                    from: "grant:family".into(),
                    to: "target:service:immich".into(),
                    kind: "tailscale".into(),
                },
                TopoEdge {
                    from: "peer:sister-phone".into(),
                    to: "target:network:home".into(),
                    kind: "direct".into(),
                },
            ],
        }
    }

    #[test]
    fn tidy_layout_never_overlaps_nodes_in_both_orientations() {
        let topo = sample_topology();
        let filtered = filter_topology(
            &topo,
            &PeerMetaMap::new(),
            &PeerIcons::new(),
            &TopologyFilter::default(),
        );
        for orient in [Orientation::Horizontal, Orientation::Vertical] {
            let rects = resolve_rects(&filtered, orient, &BTreeMap::new());
            assert_eq!(rects.len(), 6);
            let list: Vec<(&String, &Rect)> = rects.iter().collect();
            for i in 0..list.len() {
                for j in (i + 1)..list.len() {
                    assert!(
                        !rects_intersect(*list[i].1, *list[j].1),
                        "{orient:?}: {} and {} overlapped",
                        list[i].0,
                        list[j].0
                    );
                }
            }
        }
    }

    #[test]
    fn filter_by_tag_and_color_prunes_unrelated_nodes() {
        let topo = sample_topology();
        let mut meta = PeerMetaMap::new();
        meta.insert(
            "sister-phone".into(),
            PeerMetaDto {
                color: Some("rose".into()),
                tags: vec!["family".into()],
            },
        );
        let filter = TopologyFilter {
            tags: vec!["family".into()],
            colors: vec!["rose".into()],
            ..Default::default()
        };
        let filtered = filter_topology(&topo, &meta, &PeerIcons::new(), &filter);
        assert_eq!(filtered.peers.len(), 1);
        assert_eq!(filtered.peers[0].name, "sister-phone");
        assert_eq!(filtered.grants.len(), 1);
        assert_eq!(filtered.grants[0].name, "family");
        // sister-phone reaches immich via family AND home directly.
        assert_eq!(filtered.targets.len(), 2);
    }

    #[test]
    fn fit_camera_centers_content_and_clamps_scale() {
        let rects = vec![
            Rect {
                x: 40.0,
                y: 48.0,
                w: PEER_W,
                h: PEER_H,
            },
            Rect {
                x: 680.0,
                y: 260.0,
                w: TARGET_W,
                h: TARGET_H,
            },
        ];
        let cam = compute_fit_camera(&rects, 1000.0, 600.0, 48.0);
        assert!((MIN_ZOOM..=MAX_ZOOM).contains(&cam.scale));
        let left = rects[0].x * cam.scale + cam.x;
        let right = rects[1].right() * cam.scale + cam.x;
        assert!(left >= 40.0 && right <= 960.0, "left={left}, right={right}");
    }

    #[test]
    fn align_selection_spaces_nodes_without_overlap() {
        let mut rects = BTreeMap::new();
        rects.insert(
            "peer:a".into(),
            Rect {
                x: 100.0,
                y: 40.0,
                w: PEER_W,
                h: PEER_H,
            },
        );
        rects.insert(
            "peer:b".into(),
            Rect {
                x: 120.0,
                y: 180.0,
                w: PEER_W,
                h: PEER_H,
            },
        );
        let sel: HashSet<String> = ["peer:a".into(), "peer:b".into()].into_iter().collect();
        let aligned = align_selection(&rects, &sel, AlignAxis::Row);
        let (ax, ay) = aligned["peer:a"];
        let (bx, by) = aligned["peer:b"];
        assert!((ay - by).abs() < 0.01);
        assert!(bx >= ax + PEER_W);
    }

    #[test]
    fn wire_path_and_positions_round_trip() {
        let from = Rect {
            x: 40.0,
            y: 48.0,
            w: PEER_W,
            h: PEER_H,
        };
        let to = Rect {
            x: 680.0,
            y: 48.0,
            w: TARGET_W,
            h: TARGET_H,
        };
        let (path, mid) = compute_wire_path(from, to, Orientation::Horizontal, true);
        assert!(path.starts_with("M "));
        assert!(mid.0 > from.right() && mid.0 < to.x);

        let mut map = BTreeMap::new();
        map.insert("peer:laptop".into(), (12.34, 56.78));
        let json = positions_to_json(&map);
        let parsed = parse_positions_json(&json);
        assert_eq!(parsed["peer:laptop"], (12.3, 56.8));
    }
}
