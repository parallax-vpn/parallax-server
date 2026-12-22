//! Modular interactive Topology view (Step 17g-2).
//!
//! Combines the pan/zoom artboard (`artboard.rs`), Tree · By Peer / By Target
//! views (`tree.rs`), collapsible right-hand `Filters` / `Layout` / `Inspect`
//! menu (`sidebar.rs`), pure layout/filtering math (`layout.rs`), `+ IP / Domain`
//! quick-add modal, and `PlanApplyModal` diff/lockout review flow.

pub mod artboard;
pub mod layout;
pub mod sidebar;
pub mod tree;

use std::collections::{BTreeMap, HashSet};

use dioxus::prelude::*;

use crate::types::{
    AttachGrantPeersRequest, BulkPeerMetaRequest, CopyPeerAccessRequest, DashboardSnapshot,
    PeerIcons, PeerMetaMap, PromotePeerRulesRequest, SavedLayoutDto, SavedViewDto,
    TopologyPlanResponse, TopologyUnwireRequest, TopologyWireRequest, WireEndpoint, WireTarget,
};
#[cfg(feature = "web")]
use crate::types::{SaveLayoutRequest, SaveViewRequest, SetPeerMetaRequest, TopologyWorkspaceDto};

use super::components::{ActionButton, AlertKind, ButtonVariant, InlineAlert, ModalShell};
use super::plan_modal::PlanApplyModal;
use artboard::TopologyArtboard;
use layout::{
    align_selection, compute_connected_multi, compute_fit_camera, filter_topology,
    parse_positions_json, positions_to_json, resolve_rects, AlignAxis, Camera, Orientation, Rect,
    TopologyFilter, ViewMode,
};
use sidebar::{SidebarTab, TopologySidebar};
use tree::TopologyTreeView;

#[cfg(feature = "web")]
struct TopoWindowGuard {
    window: web_sys::Window,
    event: &'static str,
    closure: wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
}

#[cfg(feature = "web")]
impl Drop for TopoWindowGuard {
    fn drop(&mut self) {
        use wasm_bindgen::JsCast;
        let _ = self
            .window
            .remove_event_listener_with_callback(self.event, self.closure.as_ref().unchecked_ref());
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
enum PendingAction {
    Wire(TopologyWireRequest),
    Unwire(TopologyUnwireRequest),
    CopyAccess(CopyPeerAccessRequest),
    PromoteRules(PromotePeerRulesRequest),
    AttachGrantPeers(AttachGrantPeersRequest),
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct PendingPlan {
    action: PendingAction,
    response: TopologyPlanResponse,
}

/// Callback provided by `shell.rs` so Topology can trigger an immediate
/// `/api/snapshot` refresh after saving a policy change.
#[derive(Clone, Copy, Debug)]
pub struct SnapshotRefresh(pub Callback<()>);

#[component]
pub fn TopologyPanel(
    snap: DashboardSnapshot,
    selected_node: Option<String>,
    on_select: EventHandler<Option<String>>,
    on_jump_logs: EventHandler<String>,
) -> Element {
    // All hooks unconditionally at the top of the component body.
    #[allow(unused_mut)]
    let mut peer_icons = use_context::<Signal<PeerIcons>>();
    let snapshot_refresh = try_use_context::<SnapshotRefresh>();
    let on_refresh_snapshot = move || {
        if let Some(cb) = snapshot_refresh {
            cb.0.call(());
        }
    };
    #[allow(unused_mut)]
    let mut peer_meta = use_signal(PeerMetaMap::new);
    #[allow(unused_mut)]
    let mut saved_views = use_signal(Vec::<SavedViewDto>::new);
    #[allow(unused_mut)]
    let mut saved_layouts = use_signal(Vec::<SavedLayoutDto>::new);
    #[cfg(feature = "web")]
    let mut workspace_loaded = use_signal(|| false);
    #[allow(unused_mut)]
    let mut workspace_err = use_signal(|| Option::<String>::None);

    let mut filter = use_signal(TopologyFilter::default);
    let mut active_view_name = use_signal(|| Option::<String>::None);
    let mut active_layout_name = use_signal(|| Option::<String>::None);
    let mut view_mode = use_signal(|| ViewMode::Artboard);
    let mut orientation = use_signal(|| Orientation::Horizontal);
    let mut node_overrides = use_signal(BTreeMap::<String, (f64, f64)>::new);
    let mut layout_dirty = use_signal(|| false);
    let mut camera = use_signal(Camera::default);
    let mut did_initial_fit = use_signal(|| false);

    let mut show_tags = use_signal(|| true);
    let mut show_minimap = use_signal(|| true);
    let mut auto_fit_filter = use_signal(|| true);

    let mut panel_open = use_signal(|| {
        #[cfg(feature = "web")]
        {
            crate::client::viewport_width().is_none_or(|w| w >= 768)
        }
        #[cfg(not(feature = "web"))]
        {
            true
        }
    });
    let mut sidebar_tab = use_signal(|| SidebarTab::Filters);
    let mut selected = use_signal(|| {
        let mut s = HashSet::new();
        if let Some(id) = selected_node.clone() {
            s.insert(id);
        }
        s
    });
    let mut focused_nodes = use_signal(|| Option::<HashSet<String>>::None);
    let mut wiring_from = use_signal(|| Option::<WireEndpoint>::None);
    #[allow(unused_mut)]
    let mut space_pan = use_signal(|| false);

    // Quick "+ IP / Domain" modal state
    let mut quick_host_open = use_signal(|| false);
    let mut quick_host_source = use_signal(String::new);
    let mut quick_host_addr = use_signal(String::new);
    let mut quick_host_ports = use_signal(String::new);
    let mut quick_host_err = use_signal(|| Option::<String>::None);

    // Plan / Apply modal state
    let mut pending_plan = use_signal(|| Option::<PendingPlan>::None);
    #[allow(unused_mut)]
    let mut plan_busy = use_signal(|| false);
    let mut plan_err = use_signal(|| Option::<String>::None);
    let mut conflict_rev = use_signal(|| Option::<u64>::None);

    #[cfg(feature = "web")]
    let mut keydown_guard = use_signal(|| Option::<TopoWindowGuard>::None);
    #[cfg(feature = "web")]
    let mut keyup_guard = use_signal(|| Option::<TopoWindowGuard>::None);

    // Unique DOM id for canvas rect measurements (safe when multiple panes exist).
    let canvas_id = use_signal(|| {
        #[cfg(feature = "web")]
        {
            let r = (js_sys::Math::random() * 1_000_000.0).floor() as u64;
            format!("px-topo-canvas-{r}")
        }
        #[cfg(not(feature = "web"))]
        {
            "px-topo-canvas-ssr".to_string()
        }
    });

    // Fetch workspace state once on mount in the browser.
    #[cfg(feature = "web")]
    use_effect(move || {
        if *workspace_loaded.peek() {
            return;
        }
        workspace_loaded.set(true);
        spawn(async move {
            match crate::client::get_json::<TopologyWorkspaceDto>("/api/workspace").await {
                Ok(ws) => {
                    peer_meta.set(ws.peer_meta);
                    saved_views.set(ws.views);
                    saved_layouts.set(ws.layouts);
                }
                Err(e) => workspace_err.set(Some(e.message)),
            }
        });
    });

    // Compute filtered graph + resolved world rects for the current render.
    let current_filter = filter.read().clone();
    let current_meta = peer_meta.read().clone();
    let current_icons = peer_icons.read().clone();
    let current_orient = *orientation.read();
    let current_overrides = node_overrides.read().clone();
    let filtered = filter_topology(
        &snap.topology,
        &current_meta,
        &current_icons,
        &current_filter,
    );
    let rects = resolve_rects(&filtered, current_orient, &current_overrides);

    let cid_now = canvas_id.read().clone();

    // Fit camera on initial mount once nodes exist.
    {
        let all_rects: Vec<Rect> = rects.values().copied().collect();
        let cid_init = cid_now.clone();
        use_effect(move || {
            if !*did_initial_fit.peek() && !all_rects.is_empty() {
                did_initial_fit.set(true);
                fit_camera_to_rects(camera, &cid_init, &all_rects);
            }
        });
    }

    // Install keyboard shortcuts (`0` Fit, `F` Focus, `Esc` Clear, `+`/`-` Zoom, `Space` Pan)
    // with RAII drop guards so listeners clean up cleanly on unmount.
    #[cfg(feature = "web")]
    {
        let cid_key = cid_now.clone();
        let all_rects_key: Vec<Rect> = rects.values().copied().collect();
        use_effect(move || {
            use wasm_bindgen::closure::Closure;
            use wasm_bindgen::JsCast;
            if keydown_guard.peek().is_some() {
                return;
            }
            let Some(window) = web_sys::window() else {
                return;
            };
            let cid_cb = cid_key.clone();
            let rects_fallback = all_rects_key.clone();
            let kd = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
                let Ok(ke) = ev.dyn_into::<web_sys::KeyboardEvent>() else {
                    return;
                };
                if ke.ctrl_key() || ke.meta_key() || ke.alt_key() {
                    return;
                }
                if crate::client::is_text_input_focused() {
                    return;
                }
                // Only the visible Topology instance handles canvas shortcuts
                // (shell.rs mounts both desktop and mobile copies in the DOM).
                if crate::client::measure_element_rect_by_id(&cid_cb).is_none() {
                    return;
                }
                match ke.key().as_str() {
                    " " => {
                        ke.prevent_default();
                        space_pan.set(true);
                    }
                    "Escape" => {
                        if wiring_from.peek().is_some() {
                            wiring_from.set(None);
                        } else if focused_nodes.peek().is_some() {
                            focused_nodes.set(None);
                        } else if !selected.peek().is_empty() {
                            selected.set(HashSet::new());
                            on_select.call(None);
                        }
                    }
                    "0" => {
                        ke.prevent_default();
                        fit_camera_to_rects(camera, &cid_cb, &rects_fallback);
                    }
                    "+" | "=" => {
                        ke.prevent_default();
                        let cur = *camera.peek();
                        camera.set(cur.zoom_at(1.15, 360.0, 240.0));
                    }
                    "-" => {
                        ke.prevent_default();
                        let cur = *camera.peek();
                        camera.set(cur.zoom_at(1.0 / 1.15, 360.0, 240.0));
                    }
                    "f" | "F" => {
                        let cur_sel = selected.peek().clone();
                        if !cur_sel.is_empty() {
                            ke.prevent_default();
                            if focused_nodes.peek().is_some() {
                                focused_nodes.set(None);
                            } else {
                                focused_nodes.set(Some(cur_sel));
                            }
                        }
                    }
                    _ => {}
                }
            });
            let _ = window.add_event_listener_with_callback("keydown", kd.as_ref().unchecked_ref());
            keydown_guard.set(Some(TopoWindowGuard {
                window: window.clone(),
                event: "keydown",
                closure: kd,
            }));

            let ku = Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
                let Ok(ke) = ev.dyn_into::<web_sys::KeyboardEvent>() else {
                    return;
                };
                if ke.key() == " " {
                    space_pan.set(false);
                }
            });
            let _ = window.add_event_listener_with_callback("keyup", ku.as_ref().unchecked_ref());
            keyup_guard.set(Some(TopoWindowGuard {
                window,
                event: "keyup",
                closure: ku,
            }));
        });
    }

    // Helper: request a `/plan` preview for any policy mutation and open `PlanApplyModal`.
    let request_plan = move |action: PendingAction| {
        #[cfg(feature = "web")]
        spawn(async move {
            workspace_err.set(None);
            plan_err.set(None);
            conflict_rev.set(None);
            plan_busy.set(true);
            let res = match &action {
                PendingAction::Wire(req) => {
                    crate::client::post_json::<_, TopologyPlanResponse>(
                        "/api/topology/wire/plan",
                        req,
                    )
                    .await
                }
                PendingAction::Unwire(req) => {
                    crate::client::post_json::<_, TopologyPlanResponse>(
                        "/api/topology/unwire/plan",
                        req,
                    )
                    .await
                }
                PendingAction::CopyAccess(req) => {
                    crate::client::post_json::<_, TopologyPlanResponse>(
                        "/api/peers/access/copy/plan",
                        req,
                    )
                    .await
                }
                PendingAction::PromoteRules(req) => {
                    crate::client::post_json::<_, TopologyPlanResponse>(
                        "/api/peers/rules/promote/plan",
                        req,
                    )
                    .await
                }
                PendingAction::AttachGrantPeers(req) => {
                    crate::client::post_json::<_, TopologyPlanResponse>(
                        "/api/peers/grants/attach/plan",
                        req,
                    )
                    .await
                }
            };
            plan_busy.set(false);
            match res {
                Ok(resp) => {
                    pending_plan.set(Some(PendingPlan {
                        action,
                        response: resp,
                    }));
                }
                Err(e) => {
                    if let Some(cur) = e.current_revision {
                        conflict_rev.set(Some(cur));
                        on_refresh_snapshot();
                    }
                    workspace_err.set(Some(e.message));
                }
            }
        });
        #[cfg(not(feature = "web"))]
        {
            let _ = (
                &action,
                &plan_busy,
                &pending_plan,
                &plan_err,
                &conflict_rev,
                &workspace_err,
            );
        }
    };

    // Helper: execute the confirmed action in `PlanApplyModal`.
    let confirm_plan = move |()| {
        let Some(pending) = pending_plan.peek().clone() else {
            return;
        };
        #[cfg(feature = "web")]
        spawn(async move {
            plan_busy.set(true);
            plan_err.set(None);
            conflict_rev.set(None);
            let res = match &pending.action {
                PendingAction::Wire(req) => {
                    crate::client::post_json::<_, crate::types::SaveApplyResponse>(
                        "/api/topology/wire",
                        req,
                    )
                    .await
                }
                PendingAction::Unwire(req) => {
                    crate::client::post_json::<_, crate::types::SaveApplyResponse>(
                        "/api/topology/unwire",
                        req,
                    )
                    .await
                }
                PendingAction::CopyAccess(req) => {
                    crate::client::post_json::<_, crate::types::SaveApplyResponse>(
                        "/api/peers/access/copy",
                        req,
                    )
                    .await
                }
                PendingAction::PromoteRules(req) => {
                    crate::client::post_json::<_, crate::types::SaveApplyResponse>(
                        "/api/peers/rules/promote",
                        req,
                    )
                    .await
                }
                PendingAction::AttachGrantPeers(req) => {
                    crate::client::post_json::<_, crate::types::SaveApplyResponse>(
                        "/api/peers/grants/attach",
                        req,
                    )
                    .await
                }
            };
            plan_busy.set(false);
            match res {
                Ok(_) => {
                    pending_plan.set(None);
                    wiring_from.set(None);
                    on_refresh_snapshot();
                }
                Err(e) => {
                    if let Some(cur) = e.current_revision {
                        conflict_rev.set(Some(cur));
                    } else {
                        plan_err.set(Some(e.message));
                    }
                }
            }
        });
        #[cfg(not(feature = "web"))]
        {
            let _ = pending;
        }
    };

    let revision = snap.overview.revision;

    let open_quick_host_cb = {
        let default_peer = snap.peers.first().map(|p| format!("peer:{}", p.name));
        move |src: Option<WireEndpoint>| {
            let initial = match src {
                Some(WireEndpoint::Peer { name }) => format!("peer:{name}"),
                Some(WireEndpoint::Grant { name }) => format!("grant:{name}"),
                None => {
                    let cur = selected.peek();
                    cur.iter()
                        .find(|id| id.starts_with("peer:") || id.starts_with("grant:"))
                        .cloned()
                        .or_else(|| default_peer.clone())
                        .unwrap_or_default()
                }
            };
            quick_host_source.set(initial);
            quick_host_addr.set(String::new());
            quick_host_ports.set(String::new());
            quick_host_err.set(None);
            quick_host_open.set(true);
        }
    };

    let handle_complete_wire = {
        let req_plan = request_plan;
        move |target_id: String| {
            let Some(from) = wiring_from.peek().clone() else {
                return;
            };
            let Some(to) = node_id_to_wire_target(&target_id) else {
                workspace_err.set(Some(format!("Cannot wire to '{target_id}'.")));
                wiring_from.set(None);
                return;
            };
            wiring_from.set(None);
            req_plan(PendingAction::Wire(TopologyWireRequest {
                revision,
                from,
                to,
            }));
        }
    };

    let handle_focus = {
        let edges_focus = filtered.edges.clone();
        let rects_focus = rects.clone();
        let cid_focus = cid_now.clone();
        move |explicit_id: Option<String>| {
            let seeds: HashSet<String> = match explicit_id {
                Some(id) => {
                    let mut s = HashSet::new();
                    s.insert(id.clone());
                    selected.set(s.clone());
                    on_select.call(Some(id));
                    s
                }
                None => {
                    if focused_nodes.peek().is_some() {
                        focused_nodes.set(None);
                        return;
                    }
                    selected.peek().clone()
                }
            };
            if seeds.is_empty() {
                return;
            }
            focused_nodes.set(Some(seeds.clone()));
            if let Some((nodes, _)) = compute_connected_multi(&edges_focus, &seeds) {
                let focus_rects: Vec<Rect> = nodes
                    .iter()
                    .filter_map(|id| rects_focus.get(id).copied())
                    .collect();
                if !focus_rects.is_empty() {
                    fit_camera_to_rects(camera, &cid_focus, &focus_rects);
                }
            }
        }
    };

    let active_mode = *view_mode.read();
    let is_panel_open = *panel_open.read();
    let active_tab = *sidebar_tab.read();
    let cur_selected = selected.read().clone();
    let cur_focused = focused_nodes.read().clone();
    let cur_wiring = wiring_from.read().clone();
    let all_rects_now: Vec<Rect> = rects.values().copied().collect();

    rsx! {
        div { class: "px-topo-root relative flex flex-1 h-full w-full min-h-0 overflow-hidden bg-px-canvas",
            // Main workspace area: Artboard or Tree view
            div { class: "flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden",
                if active_mode == ViewMode::Artboard {
                    TopologyArtboard {
                        canvas_id: canvas_id.read().clone(),
                        graph: filtered.clone(),
                        rects: rects.clone(),
                        peer_meta: current_meta.clone(),
                        peer_icons: current_icons.clone(),
                        orientation: current_orient,
                        camera: *camera.read(),
                        selected: cur_selected.clone(),
                        focused_nodes: cur_focused,
                        wiring_from: cur_wiring,
                        space_pan: *space_pan.read(),
                        show_tags: *show_tags.read(),
                        show_minimap: *show_minimap.read(),
                        panel_open: is_panel_open,
                        active_view_name: active_view_name.read().clone(),
                        active_filter_count: current_filter.active_count(),
                        layout_dirty: *layout_dirty.read(),
                        on_camera: move |c| camera.set(c),
                        on_select: move |set: HashSet<String>| {
                            let single = (set.len() == 1).then(|| set.iter().next().cloned()).flatten();
                            if !set.is_empty() {
                                sidebar_tab.set(SidebarTab::Inspect);
                                if !*panel_open.peek() {
                                    panel_open.set(true);
                                }
                            } else {
                                focused_nodes.set(None);
                            }
                            selected.set(set);
                            on_select.call(single);
                        },
                        on_move_nodes: move |moved: BTreeMap<String, (f64, f64)>| {
                            let mut ov = node_overrides.write();
                            for (k, v) in moved {
                                ov.insert(k, v);
                            }
                            layout_dirty.set(true);
                        },
                        on_toggle_orientation: {
                            let cid_cb = cid_now.clone();
                            let f_graph = filtered.clone();
                            move |_| {
                                let next = match *orientation.peek() {
                                    Orientation::Horizontal => Orientation::Vertical,
                                    Orientation::Vertical => Orientation::Horizontal,
                                };
                                orientation.set(next);
                                node_overrides.write().clear();
                                active_layout_name.set(None);
                                layout_dirty.set(false);
                                let next_rects: Vec<Rect> =
                                    resolve_rects(&f_graph, next, &BTreeMap::new())
                                        .into_values()
                                        .collect();
                                fit_camera_to_rects(camera, &cid_cb, &next_rects);
                            }
                        },
                        on_cleanup: {
                            let cid_cb = cid_now.clone();
                            let f_graph = filtered.clone();
                            move |_| {
                                node_overrides.write().clear();
                                layout_dirty.set(false);
                                let next_rects: Vec<Rect> =
                                    resolve_rects(&f_graph, *orientation.peek(), &BTreeMap::new())
                                        .into_values()
                                        .collect();
                                fit_camera_to_rects(camera, &cid_cb, &next_rects);
                            }
                        },
                        on_fit_all: {
                            let cid_cb = cid_now.clone();
                            let rects_fit = all_rects_now.clone();
                            move |_| {
                                focused_nodes.set(None);
                                fit_camera_to_rects(camera, &cid_cb, &rects_fit);
                            }
                        },
                        on_focus_selection: handle_focus.clone(),
                        on_align: {
                            let rects_align = rects.clone();
                            move |axis: AlignAxis| {
                                let sel_now = selected.peek().clone();
                                let aligned = align_selection(&rects_align, &sel_now, axis);
                                node_overrides.set(aligned);
                                layout_dirty.set(true);
                            }
                        },
                        on_toggle_panel: move |_| {
                            let cur = *panel_open.peek();
                            panel_open.set(!cur);
                        },
                        on_start_wire: move |src| wiring_from.set(src),
                        on_complete_wire: handle_complete_wire,
                        on_click_wire: move |(from, to): (String, String)| {
                            request_plan(PendingAction::Unwire(TopologyUnwireRequest {
                                revision,
                                from,
                                to,
                            }));
                        },
                        on_open_quick_host: open_quick_host_cb.clone(),
                        on_clear_filters: move |_| {
                            filter.set(TopologyFilter::default());
                            active_view_name.set(None);
                        },
                    }
                } else {
                    // Tree mode top toolbar + TreeView
                    div { class: "flex items-center justify-between gap-2 px-4 py-2.5 border-b border-px-border bg-px-surface shrink-0",
                        div { class: "px-seg",
                            button {
                                r#type: "button",
                                class: "text-xs py-1 px-2.5",
                                onclick: move |_| view_mode.set(ViewMode::Artboard),
                                "Artboard"
                            }
                            button {
                                r#type: "button",
                                class: if active_mode == ViewMode::TreeByPeer { "px-seg-on text-xs font-semibold py-1 px-2.5" } else { "text-xs py-1 px-2.5" },
                                onclick: move |_| view_mode.set(ViewMode::TreeByPeer),
                                "Tree · By Peer"
                            }
                            button {
                                r#type: "button",
                                class: if active_mode == ViewMode::TreeByTarget { "px-seg-on text-xs font-semibold py-1 px-2.5" } else { "text-xs py-1 px-2.5" },
                                onclick: move |_| view_mode.set(ViewMode::TreeByTarget),
                                "Tree · By Target"
                            }
                        }
                        button {
                            r#type: "button",
                            class: "px-settings-btn h-8 px-2.5 text-xs",
                            onclick: move |_| {
                                let cur = *panel_open.peek();
                                panel_open.set(!cur);
                            },
                            if is_panel_open { "Hide panel" } else { "Panel" }
                        }
                    }
                    TopologyTreeView {
                        mode: active_mode,
                        snap: snap.clone(),
                        graph: filtered.clone(),
                        peer_meta: current_meta.clone(),
                        peer_icons: current_icons.clone(),
                        selected: cur_selected.clone(),
                        on_select_node: move |id: String| {
                            let mut s = HashSet::new();
                            s.insert(id.clone());
                            selected.set(s);
                            sidebar_tab.set(SidebarTab::Inspect);
                            panel_open.set(true);
                            on_select.call(Some(id));
                        },
                        on_unwire: move |(from, to): (String, String)| {
                            request_plan(PendingAction::Unwire(TopologyUnwireRequest {
                                revision,
                                from,
                                to,
                            }));
                        },
                        on_open_quick_host: open_quick_host_cb.clone(),
                    }
                }
            }

            // Collapsible right-hand panel (Filters / Layout / Inspect)
            TopologySidebar {
                open: is_panel_open,
                active_tab,
                snap: snap.clone(),
                graph: filtered.clone(),
                peer_meta: current_meta,
                peer_icons: current_icons,
                views: saved_views.read().clone(),
                layouts: saved_layouts.read().clone(),
                active_view_name: active_view_name.read().clone(),
                active_layout_name: active_layout_name.read().clone(),
                layout_dirty: *layout_dirty.read(),
                filter: current_filter,
                view_mode: active_mode,
                orientation: current_orient,
                show_tags: *show_tags.read(),
                show_minimap: *show_minimap.read(),
                auto_fit_filter: *auto_fit_filter.read(),
                selected: cur_selected,
                workspace_err: workspace_err.read().clone(),
                on_close: move |_| panel_open.set(false),
                on_tab: move |t| sidebar_tab.set(t),
                on_filter: {
                    let snap_topo = snap.topology.clone();
                    let cid_cb = cid_now.clone();
                    move |next: TopologyFilter| {
                        filter.set(next.clone());
                        active_view_name.set(None);
                        if *auto_fit_filter.peek() {
                            let fg = filter_topology(
                                &snap_topo,
                                &peer_meta.peek(),
                                &peer_icons.peek(),
                                &next,
                            );
                            let next_rects: Vec<Rect> =
                                resolve_rects(&fg, *orientation.peek(), &node_overrides.peek())
                                    .into_values()
                                    .collect();
                            if !next_rects.is_empty() {
                                fit_camera_to_rects(camera, &cid_cb, &next_rects);
                            }
                        }
                    }
                },
                on_apply_view: {
                    let snap_topo = snap.topology.clone();
                    let cid_cb = cid_now.clone();
                    move |v: SavedViewDto| {
                        let parsed = TopologyFilter::from_json(&v.filter);
                        filter.set(parsed.clone());
                        active_view_name.set(Some(v.name));
                        if *auto_fit_filter.peek() {
                            let fg = filter_topology(
                                &snap_topo,
                                &peer_meta.peek(),
                                &peer_icons.peek(),
                                &parsed,
                            );
                            let next_rects: Vec<Rect> =
                                resolve_rects(&fg, *orientation.peek(), &node_overrides.peek())
                                    .into_values()
                                    .collect();
                            if !next_rects.is_empty() {
                                fit_camera_to_rects(camera, &cid_cb, &next_rects);
                            }
                        }
                    }
                },
                on_save_view: move |name: String| {
                    let f_val = serde_json::to_value(filter.peek().clone())
                        .unwrap_or_else(|_| serde_json::json!({}));
                    #[cfg(feature = "web")]
                    spawn(async move {
                        workspace_err.set(None);
                        let req = SaveViewRequest {
                            name: name.clone(),
                            filter: f_val,
                        };
                        match crate::client::post_json::<_, SavedViewDto>("/api/workspace/views", &req).await {
                            Ok(saved) => {
                                active_view_name.set(Some(saved.name.clone()));
                                let mut list = saved_views.write();
                                if let Some(slot) = list.iter_mut().find(|v| v.id == saved.id) {
                                    *slot = saved;
                                } else {
                                    list.push(saved);
                                    list.sort_by(|a, b| a.name.cmp(&b.name));
                                }
                            }
                            Err(e) => workspace_err.set(Some(e.message)),
                        }
                    });
                    #[cfg(not(feature = "web"))]
                    {
                        let _ = (name, f_val);
                    }
                },
                on_delete_view: move |id: i64| {
                    #[cfg(feature = "web")]
                    spawn(async move {
                        workspace_err.set(None);
                        let url = format!("/api/workspace/views/{id}");
                        match crate::client::delete_empty(&url).await {
                            Ok(()) => {
                                let removed_name = saved_views
                                    .peek()
                                    .iter()
                                    .find(|v| v.id == id)
                                    .map(|v| v.name.clone());
                                saved_views.write().retain(|v| v.id != id);
                                if removed_name.is_some()
                                    && *active_view_name.peek() == removed_name
                                {
                                    active_view_name.set(None);
                                }
                            }
                            Err(e) => workspace_err.set(Some(e.message)),
                        }
                    });
                    #[cfg(not(feature = "web"))]
                    {
                        let _ = id;
                    }
                },
                on_view_mode: {
                    let cid_cb = cid_now.clone();
                    let f_graph = filtered.clone();
                    move |(m, o): (ViewMode, Orientation)| {
                        let orient_changed = *orientation.peek() != o;
                        view_mode.set(m);
                        orientation.set(o);
                        if orient_changed {
                            node_overrides.write().clear();
                            active_layout_name.set(None);
                            layout_dirty.set(false);
                        }
                        if m == ViewMode::Artboard {
                            let next_rects: Vec<Rect> =
                                resolve_rects(&f_graph, o, &node_overrides.peek())
                                    .into_values()
                                    .collect();
                            fit_camera_to_rects(camera, &cid_cb, &next_rects);
                        }
                    }
                },
                on_cleanup: {
                    let cid_cb = cid_now.clone();
                    let f_graph = filtered.clone();
                    move |_| {
                        node_overrides.write().clear();
                        layout_dirty.set(false);
                        let next_rects: Vec<Rect> =
                            resolve_rects(&f_graph, *orientation.peek(), &BTreeMap::new())
                                .into_values()
                                .collect();
                        fit_camera_to_rects(camera, &cid_cb, &next_rects);
                    }
                },
                on_apply_layout: {
                    let cid_cb = cid_now.clone();
                    let f_graph = filtered.clone();
                    move |l: SavedLayoutDto| {
                        let o = Orientation::from_str_lossy(&l.orientation);
                        let pos = parse_positions_json(&l.positions);
                        view_mode.set(ViewMode::Artboard);
                        orientation.set(o);
                        node_overrides.set(pos.clone());
                        active_layout_name.set(Some(l.name));
                        layout_dirty.set(false);
                        let next_rects: Vec<Rect> =
                            resolve_rects(&f_graph, o, &pos).into_values().collect();
                        fit_camera_to_rects(camera, &cid_cb, &next_rects);
                    }
                },
                on_save_layout: {
                    let current_rects = rects.clone();
                    move |name: String| {
                        let coords: BTreeMap<String, (f64, f64)> = current_rects
                            .iter()
                            .map(|(k, r)| (k.clone(), (r.x, r.y)))
                            .collect();
                        let orient_str = orientation.peek().as_str().to_string();
                        let positions = positions_to_json(&coords);
                        #[cfg(feature = "web")]
                        spawn(async move {
                            workspace_err.set(None);
                            let req = SaveLayoutRequest {
                                name,
                                orientation: orient_str,
                                positions,
                            };
                            match crate::client::post_json::<_, SavedLayoutDto>("/api/workspace/layouts", &req).await {
                                Ok(saved) => {
                                    active_layout_name.set(Some(saved.name.clone()));
                                    layout_dirty.set(false);
                                    let mut list = saved_layouts.write();
                                    if let Some(slot) = list.iter_mut().find(|l| l.id == saved.id) {
                                        *slot = saved;
                                    } else {
                                        list.push(saved);
                                        list.sort_by(|a, b| a.name.cmp(&b.name));
                                    }
                                }
                                Err(e) => workspace_err.set(Some(e.message)),
                            }
                        });
                        #[cfg(not(feature = "web"))]
                        {
                            let _ = (name, orient_str, positions);
                        }
                    }
                },
                on_delete_layout: move |id: i64| {
                    #[cfg(feature = "web")]
                    spawn(async move {
                        workspace_err.set(None);
                        let url = format!("/api/workspace/layouts/{id}");
                        match crate::client::delete_empty(&url).await {
                            Ok(()) => {
                                let removed = saved_layouts
                                    .peek()
                                    .iter()
                                    .find(|l| l.id == id)
                                    .map(|l| l.name.clone());
                                saved_layouts.write().retain(|l| l.id != id);
                                if removed.is_some() && *active_layout_name.peek() == removed {
                                    active_layout_name.set(None);
                                }
                            }
                            Err(e) => workspace_err.set(Some(e.message)),
                        }
                    });
                    #[cfg(not(feature = "web"))]
                    {
                        let _ = id;
                    }
                },
                on_toggle_show_tags: move |v| show_tags.set(v),
                on_toggle_show_minimap: move |v| show_minimap.set(v),
                on_toggle_auto_fit: move |v| auto_fit_filter.set(v),
                on_set_peer_icon: move |(peer, icon): (String, Option<String>)| {
                    #[cfg(feature = "web")]
                    spawn(async move {
                        workspace_err.set(None);
                        let req = crate::types::PeerIconRequest { peer, icon };
                        match crate::client::post_json::<_, PeerIcons>("/api/peer-icons", &req).await {
                            Ok(all) => peer_icons.set(all),
                            Err(e) => workspace_err.set(Some(e.message)),
                        }
                    });
                    #[cfg(not(feature = "web"))]
                    {
                        let _ = (peer, icon);
                    }
                },
                on_set_peer_meta: move |(peer, color, tags): (String, Option<String>, Vec<String>)| {
                    #[cfg(feature = "web")]
                    spawn(async move {
                        workspace_err.set(None);
                        let req = SetPeerMetaRequest { peer, color, tags };
                        match crate::client::post_json::<_, PeerMetaMap>("/api/peers/meta", &req).await {
                            Ok(all) => peer_meta.set(all),
                            Err(e) => workspace_err.set(Some(e.message)),
                        }
                    });
                    #[cfg(not(feature = "web"))]
                    {
                        let _ = (peer, color, tags);
                    }
                },
                on_bulk_peer_meta: move |req: BulkPeerMetaRequest| {
                    #[cfg(feature = "web")]
                    spawn(async move {
                        workspace_err.set(None);
                        match crate::client::post_json::<_, PeerMetaMap>("/api/peers/meta/bulk", &req).await {
                            Ok(all) => peer_meta.set(all),
                            Err(e) => workspace_err.set(Some(e.message)),
                        }
                    });
                    #[cfg(not(feature = "web"))]
                    {
                        let _ = req;
                    }
                },
                on_wire: move |(from, to): (WireEndpoint, WireTarget)| {
                    request_plan(PendingAction::Wire(TopologyWireRequest {
                        revision,
                        from,
                        to,
                    }));
                },
                on_unwire: move |(from, to): (String, String)| {
                    request_plan(PendingAction::Unwire(TopologyUnwireRequest {
                        revision,
                        from,
                        to,
                    }));
                },
                on_copy_access: move |(from_peer, to_peer, copy_grants, copy_rules)| {
                    request_plan(PendingAction::CopyAccess(CopyPeerAccessRequest {
                        revision,
                        from_peer,
                        to_peer,
                        copy_grants,
                        copy_rules,
                    }));
                },
                on_promote_rules: move |(peer, grant_name, also_attach)| {
                    request_plan(PendingAction::PromoteRules(PromotePeerRulesRequest {
                        revision,
                        peer,
                        grant_name,
                        also_attach,
                    }));
                },
                on_bulk_attach_grant: move |(grant, peers)| {
                    request_plan(PendingAction::AttachGrantPeers(AttachGrantPeersRequest {
                        revision,
                        grant,
                        peers,
                    }));
                },
                on_start_canvas_wire: move |src| {
                    view_mode.set(ViewMode::Artboard);
                    wiring_from.set(Some(src));
                },
                on_open_quick_host: open_quick_host_cb,
                on_focus_selection: handle_focus,
                on_align: {
                    let rects_align = rects.clone();
                    move |axis: AlignAxis| {
                        let sel_now = selected.peek().clone();
                        let aligned = align_selection(&rects_align, &sel_now, axis);
                        node_overrides.set(aligned);
                        layout_dirty.set(true);
                    }
                },
                on_clear_selection: move |_| {
                    selected.set(HashSet::new());
                    focused_nodes.set(None);
                    on_select.call(None);
                },
                on_jump_logs,
            }

            // ── "+ IP / Domain" Quick-Add Modal ─────────────────────────────
            if *quick_host_open.read() {
                ModalShell {
                    title: "Add IP or Domain Rule".to_string(),
                    subtitle: Some("Wire a host IP or hostname directly to a peer or shared grant.".to_string()),
                    on_close: move |_| quick_host_open.set(false),
                    footer: Some(rsx! {
                        ActionButton {
                            label: "Cancel".to_string(),
                            variant: ButtonVariant::Secondary,
                            onclick: move |_| quick_host_open.set(false),
                        }
                        ActionButton {
                            label: "Review Diff".to_string(),
                            variant: ButtonVariant::Primary,
                            disabled: quick_host_source.read().is_empty() || quick_host_addr.read().trim().is_empty(),
                            onclick: move |_| {
                                let src = quick_host_source.read().clone();
                                let from = if let Some(name) = src.strip_prefix("peer:") {
                                    WireEndpoint::Peer { name: name.to_string() }
                                } else if let Some(name) = src.strip_prefix("grant:") {
                                    WireEndpoint::Grant { name: name.to_string() }
                                } else {
                                    quick_host_err.set(Some("Choose a peer or shared grant first.".into()));
                                    return;
                                };
                                let host = quick_host_addr.read().trim().to_string();
                                let ports: Vec<String> = quick_host_ports
                                    .read()
                                    .split(',')
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                                    .collect();
                                quick_host_open.set(false);
                                request_plan(PendingAction::Wire(TopologyWireRequest {
                                    revision,
                                    from,
                                    to: WireTarget::Host { host, ports },
                                }));
                            },
                        }
                    }),
                    if let Some(err) = quick_host_err.read().clone() {
                        InlineAlert {
                            kind: AlertKind::Error,
                            message: err,
                        }
                    }
                    div { class: "space-y-3 text-xs",
                        div { class: "space-y-1",
                            label { class: "px-label", r#for: "px-qh-src", "Attach to" }
                            select {
                                id: "px-qh-src",
                                class: "w-full h-9 rounded-md bg-px-canvas border border-px-border px-2.5 text-xs text-px-ink",
                                value: "{quick_host_source}",
                                onchange: move |ev| quick_host_source.set(ev.value()),
                                option { value: "", "Choose peer or shared grant…" }
                                optgroup { label: "Peers (direct 1-hop rule)",
                                    for p in &snap.peers {
                                        option { key: "qhp-{p.name}", value: "peer:{p.name}", "{p.name}" }
                                    }
                                }
                                optgroup { label: "Shared Grants (affects all holders)",
                                    for g in &snap.grants {
                                        option { key: "qhg-{g.name}", value: "grant:{g.name}", "{g.name} ({g.peers.len()} peer(s))" }
                                    }
                                }
                            }
                        }
                        div { class: "space-y-1",
                            label { class: "px-label", r#for: "px-qh-host", "IPv4 address or hostname" }
                            input {
                                id: "px-qh-host",
                                r#type: "text",
                                class: "w-full h-9 rounded-md bg-px-canvas border border-px-border px-2.5 text-xs tabular-mono text-px-ink placeholder:text-px-muted",
                                placeholder: "192.168.1.9 or printer.home.arpa",
                                value: "{quick_host_addr}",
                                oninput: move |ev| quick_host_addr.set(ev.value()),
                            }
                        }
                        div { class: "space-y-1",
                            label { class: "px-label", r#for: "px-qh-ports", "Ports (optional, comma-separated)" }
                            input {
                                id: "px-qh-ports",
                                r#type: "text",
                                class: "w-full h-9 rounded-md bg-px-canvas border border-px-border px-2.5 text-xs tabular-mono text-px-ink placeholder:text-px-muted",
                                placeholder: "445/tcp, 8000-8010/udp (leave blank for all ports)",
                                value: "{quick_host_ports}",
                                oninput: move |ev| quick_host_ports.set(ev.value()),
                            }
                        }
                    }
                }
            }

            // ── Review Diff -> Apply Modal (with shared-grant blast radius) ─
            if let Some(pending) = pending_plan.read().clone() {
                {
                    let subtitle = if pending.response.affected_peers.len() > 1 {
                        Some(format!(
                            "Affects {} clients: {}",
                            pending.response.affected_peers.len(),
                            pending.response.affected_peers.join(", ")
                        ))
                    } else if let Some(only) = pending.response.affected_peers.first() {
                        Some(format!(
                            "Affects client '{only}' · revision {}",
                            pending.response.plan.revision
                        ))
                    } else {
                        Some(format!("Planning against revision {}", pending.response.plan.revision))
                    };
                    rsx! {
                        PlanApplyModal {
                            title: pending.response.summary.clone(),
                            subtitle,
                            plan: pending.response.plan.clone(),
                            busy: *plan_busy.read(),
                            error: plan_err.read().clone(),
                            conflict_revision: *conflict_rev.read(),
                            on_confirm: confirm_plan,
                            on_reload: move |_| {
                                pending_plan.set(None);
                                conflict_rev.set(None);
                                on_refresh_snapshot();
                            },
                            on_cancel: move |_| {
                                pending_plan.set(None);
                                plan_err.set(None);
                                conflict_rev.set(None);
                            },
                        }
                    }
                }
            }
        }
    }
}

fn fit_camera_to_rects(mut camera: Signal<Camera>, cid: &str, target_rects: &[Rect]) {
    #[cfg(feature = "web")]
    let (vw, vh) = crate::client::measure_element_rect_by_id(cid)
        .map(|(_, _, w, h)| (w, h))
        .unwrap_or((920.0, 560.0));
    #[cfg(not(feature = "web"))]
    let (vw, vh) = {
        let _ = cid;
        (920.0, 560.0)
    };
    camera.set(compute_fit_camera(target_rects, vw, vh, 56.0));
}

fn node_id_to_wire_target(id: &str) -> Option<WireTarget> {
    if let Some(name) = id.strip_prefix("grant:") {
        Some(WireTarget::Grant {
            name: name.to_string(),
        })
    } else if let Some(name) = id.strip_prefix("target:network:") {
        Some(WireTarget::Network {
            name: name.to_string(),
        })
    } else if let Some(name) = id.strip_prefix("target:service:") {
        Some(WireTarget::Service {
            name: name.to_string(),
        })
    } else if let Some(rest) = id.strip_prefix("target:host:") {
        if let Some((host, ports_str)) = rest.split_once(':') {
            let ports = ports_str
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            Some(WireTarget::Host {
                host: host.to_string(),
                ports,
            })
        } else {
            Some(WireTarget::Host {
                host: rest.to_string(),
                ports: Vec::new(),
            })
        }
    } else {
        match id {
            "target:internet" => Some(WireTarget::Internet),
            "target:public_dns" => Some(WireTarget::PublicDns),
            "target:gui" => Some(WireTarget::Gui),
            "target:all_networks" => Some(WireTarget::AllNetworks),
            _ => None,
        }
    }
}
