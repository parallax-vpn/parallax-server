//! Interactive pan/zoom topology artboard (Step 17g-2).
//!
//! Supports middle-click or Space+left-drag pan, cursor-centered wheel zoom,
//! left-drag marquee multi-select, group dragging of selected nodes, port-dot
//! wiring with live rubber-band preview, click-to-unwire, double-click focus,
//! floating frosted HUDs, and a live minimap.

use std::collections::{BTreeMap, HashSet};

use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use crate::types::{PeerIcons, PeerMetaMap, WireEndpoint};

use super::layout::{
    compute_connected_multi, compute_wire_path, peer_color_class, peer_color_var, rects_intersect,
    AlignAxis, Camera, FilteredGraph, Orientation, Rect,
};

struct WireRender<'a> {
    key: String,
    from: String,
    to: String,
    path: String,
    kind: &'a str,
    lit: bool,
    dim: bool,
}

#[derive(Debug, Clone)]
enum DragMode {
    Pan {
        start_cx: f64,
        start_cy: f64,
        orig_x: f64,
        orig_y: f64,
    },
    Nodes {
        anchor_id: String,
        start_cx: f64,
        start_cy: f64,
        moved: bool,
        orig_positions: BTreeMap<String, (f64, f64)>,
    },
    Marquee {
        start_wx: f64,
        start_wy: f64,
        cur_wx: f64,
        cur_wy: f64,
        additive: bool,
        base_selection: HashSet<String>,
    },
}

#[allow(clippy::too_many_arguments)]
#[component]
pub fn TopologyArtboard(
    canvas_id: String,
    graph: FilteredGraph,
    rects: BTreeMap<String, Rect>,
    peer_meta: PeerMetaMap,
    peer_icons: PeerIcons,
    orientation: Orientation,
    camera: Camera,
    selected: HashSet<String>,
    focused_nodes: Option<HashSet<String>>,
    wiring_from: Option<WireEndpoint>,
    space_pan: bool,
    show_tags: bool,
    show_minimap: bool,
    panel_open: bool,
    active_view_name: Option<String>,
    active_filter_count: usize,
    layout_dirty: bool,
    on_camera: EventHandler<Camera>,
    on_select: EventHandler<HashSet<String>>,
    on_move_nodes: EventHandler<BTreeMap<String, (f64, f64)>>,
    on_toggle_orientation: EventHandler<()>,
    on_cleanup: EventHandler<()>,
    on_fit_all: EventHandler<()>,
    on_focus_selection: EventHandler<Option<String>>,
    on_align: EventHandler<AlignAxis>,
    on_toggle_panel: EventHandler<()>,
    on_start_wire: EventHandler<Option<WireEndpoint>>,
    on_complete_wire: EventHandler<String>,
    on_click_wire: EventHandler<(String, String)>,
    on_open_quick_host: EventHandler<Option<WireEndpoint>>,
    on_clear_filters: EventHandler<()>,
) -> Element {
    let mut drag = use_signal(|| Option::<DragMode>::None);
    let mut pointer_world = use_signal(|| Option::<(f64, f64)>::None);
    let mut hovered_wire = use_signal(|| Option::<String>::None);

    let canvas_id_move = canvas_id.clone();
    let canvas_id_down = canvas_id.clone();
    let canvas_id_wheel = canvas_id.clone();

    let client_to_local = move |dom_id: &str, cx: f64, cy: f64| -> (f64, f64) {
        #[cfg(feature = "web")]
        {
            if let Some((left, top, _, _)) = crate::client::measure_element_rect_by_id(dom_id) {
                return (cx - left, cy - top);
            }
        }
        let _ = dom_id;
        (cx, cy)
    };

    // Determine highlighted subgraph: explicit focus takes precedence over selection trace.
    let active_seeds = focused_nodes.as_ref().unwrap_or(&selected);
    let trace = compute_connected_multi(&graph.edges, active_seeds);
    let connected_nodes = trace.as_ref().map(|(n, _)| n);
    let traced_edges = trace.as_ref().map(|(_, e)| e);

    // Precompute wire paths in world space.
    let mut wires: Vec<WireRender<'_>> = Vec::new();
    for (idx, edge) in graph.edges.iter().enumerate() {
        let (Some(&from_r), Some(&to_r)) = (rects.get(&edge.from), rects.get(&edge.to)) else {
            continue;
        };
        let is_direct = edge.kind == "direct";
        let (path, _mid) = compute_wire_path(from_r, to_r, orientation, is_direct);
        let lit = traced_edges.is_some_and(|s| s.contains(&idx));
        let dim = traced_edges.is_some() && !lit;
        wires.push(WireRender {
            key: format!("{}->{}", edge.from, edge.to),
            from: edge.from.clone(),
            to: edge.to.clone(),
            path,
            kind: edge.kind.as_str(),
            lit,
            dim,
        });
    }

    // Rubber-band line when actively wiring from a peer or grant port.
    let rubber_band = wiring_from.as_ref().and_then(|src| {
        let src_id = match src {
            WireEndpoint::Peer { name } => format!("peer:{name}"),
            WireEndpoint::Grant { name } => format!("grant:{name}"),
        };
        let r = rects.get(&src_id)?;
        let (sx, sy) = match orientation {
            Orientation::Horizontal => (r.right(), r.cy()),
            Orientation::Vertical => (r.cx(), r.bottom()),
        };
        let (tx, ty) = (*pointer_world.read())?;
        Some((sx, sy, tx, ty))
    });

    // Compute world bounds for SVG viewBox + minimap.
    let (min_x, min_y, max_x, max_y) = if rects.is_empty() {
        (0.0, 0.0, 960.0, 560.0)
    } else {
        let x0 = rects.values().map(|r| r.x).fold(f64::INFINITY, f64::min) - 120.0;
        let y0 = rects.values().map(|r| r.y).fold(f64::INFINITY, f64::min) - 120.0;
        let x1 = rects
            .values()
            .map(Rect::right)
            .fold(f64::NEG_INFINITY, f64::max)
            + 120.0;
        let y1 = rects
            .values()
            .map(Rect::bottom)
            .fold(f64::NEG_INFINITY, f64::max)
            + 120.0;
        (x0, y0, x1, y1)
    };
    let world_w = (max_x - min_x).max(400.0);
    let world_h = (max_y - min_y).max(300.0);

    // Dot-grid background tracks camera translation and zoom scale smoothly.
    let grid_step = (24.0 * camera.scale).clamp(8.0, 64.0);
    let bg_x = camera.x.rem_euclid(grid_step);
    let bg_y = camera.y.rem_euclid(grid_step);
    let stage_style = format!(
        "background-size: {grid_step:.2}px {grid_step:.2}px; background-position: {bg_x:.2}px {bg_y:.2}px;"
    );
    let world_style = format!(
        "transform: translate({:.2}px, {:.2}px) scale({:.4}); transform-origin: 0 0;",
        camera.x, camera.y, camera.scale
    );

    let zoom_pct = (camera.scale * 100.0).round() as i32;
    let cursor_cls = match &*drag.read() {
        Some(DragMode::Pan { .. }) => "cursor-grabbing",
        Some(DragMode::Nodes { .. }) => "cursor-grabbing",
        _ if space_pan => "cursor-grab",
        _ if wiring_from.is_some() => "cursor-crosshair",
        _ => "cursor-default",
    };

    let marquee_rect = match &*drag.read() {
        Some(DragMode::Marquee {
            start_wx,
            start_wy,
            cur_wx,
            cur_wy,
            ..
        }) => {
            let x = start_wx.min(*cur_wx);
            let y = start_wy.min(*cur_wy);
            let w = (cur_wx - start_wx).abs();
            let h = (cur_wy - start_wy).abs();
            (w > 2.0 || h > 2.0).then_some(Rect { x, y, w, h })
        }
        _ => None,
    };

    let is_wiring = wiring_from.is_some();
    let wiring_src_label = wiring_from.as_ref().map(|src| match src {
        WireEndpoint::Peer { name } => format!("peer '{name}'"),
        WireEndpoint::Grant { name } => format!("shared grant '{name}'"),
    });

    let selected_count = selected.len();

    rsx! {
        div {
            id: "{canvas_id}",
            class: "px-topo-stage relative flex-1 min-h-[420px] h-full w-full overflow-hidden select-none {cursor_cls}",
            style: "{stage_style}",
            onauxclick: move |ev: PointerEvent| {
                ev.prevent_default();
            },
            onwheel: {
                let dom_id = canvas_id_wheel.clone();
                move |ev: WheelEvent| {
                    ev.prevent_default();
                    let dy = ev.delta().strip_units().y;
                    if dy.abs() < f64::EPSILON {
                        return;
                    }
                    let factor = if dy < 0.0 { 1.1 } else { 1.0 / 1.1 };
                    let coords = ev.client_coordinates();
                    let (sx, sy) = client_to_local(&dom_id, coords.x, coords.y);
                    on_camera.call(camera.zoom_at(factor, sx, sy));
                }
            },
            onmousedown: {
                let dom_id = canvas_id_down.clone();
                let selected_snapshot = selected.clone();
                move |ev: MouseEvent| {
                    let btn = ev.trigger_button();
                    let coords = ev.client_coordinates();
                    // Middle mouse button or Space + Primary starts canvas pan.
                    if matches!(btn, Some(MouseButton::Auxiliary))
                        || (space_pan && matches!(btn, Some(MouseButton::Primary)))
                    {
                        ev.prevent_default();
                        drag.set(Some(DragMode::Pan {
                            start_cx: coords.x,
                            start_cy: coords.y,
                            orig_x: camera.x,
                            orig_y: camera.y,
                        }));
                        return;
                    }
                    if matches!(btn, Some(MouseButton::Primary)) {
                        if is_wiring {
                            on_start_wire.call(None);
                            return;
                        }
                        let (sx, sy) = client_to_local(&dom_id, coords.x, coords.y);
                        let (wx, wy) = camera.screen_to_world(sx, sy);
                        let additive = ev.modifiers().shift();
                        if !additive && !selected_snapshot.is_empty() {
                            on_select.call(HashSet::new());
                        }
                        drag.set(Some(DragMode::Marquee {
                            start_wx: wx,
                            start_wy: wy,
                            cur_wx: wx,
                            cur_wy: wy,
                            additive,
                            base_selection: if additive {
                                selected_snapshot.clone()
                            } else {
                                HashSet::new()
                            },
                        }));
                    }
                }
            },
            onmousemove: {
                let dom_id = canvas_id_move.clone();
                let rects_move = rects.clone();
                let cur_selected_move = selected.clone();
                move |ev: MouseEvent| {
                    let coords = ev.client_coordinates();
                    if is_wiring {
                        let (sx, sy) = client_to_local(&dom_id, coords.x, coords.y);
                        pointer_world.set(Some(camera.screen_to_world(sx, sy)));
                    }
                    let current = drag.read().clone();
                    let Some(mode) = current else {
                        return;
                    };
                    match mode {
                        DragMode::Pan {
                            start_cx,
                            start_cy,
                            orig_x,
                            orig_y,
                        } => {
                            on_camera.call(Camera {
                                x: orig_x + (coords.x - start_cx),
                                y: orig_y + (coords.y - start_cy),
                                scale: camera.scale,
                            });
                        }
                        DragMode::Nodes {
                            anchor_id,
                            start_cx,
                            start_cy,
                            moved,
                            orig_positions,
                        } => {
                            let dx_px = coords.x - start_cx;
                            let dy_px = coords.y - start_cy;
                            let now_moved = moved || dx_px.hypot(dy_px) > 3.0;
                            if now_moved {
                                let dwx = dx_px / camera.scale;
                                let dwy = dy_px / camera.scale;
                                let mut next = BTreeMap::new();
                                for (id, (ox, oy)) in &orig_positions {
                                    next.insert(id.clone(), (ox + dwx, oy + dwy));
                                }
                                on_move_nodes.call(next);
                                if !moved {
                                    drag.set(Some(DragMode::Nodes {
                                        anchor_id,
                                        start_cx,
                                        start_cy,
                                        moved: true,
                                        orig_positions,
                                    }));
                                }
                            }
                        }
                        DragMode::Marquee {
                            start_wx,
                            start_wy,
                            additive,
                            base_selection,
                            ..
                        } => {
                            let (sx, sy) = client_to_local(&dom_id, coords.x, coords.y);
                            let (wx, wy) = camera.screen_to_world(sx, sy);
                            let box_r = Rect {
                                x: start_wx.min(wx),
                                y: start_wy.min(wy),
                                w: (wx - start_wx).abs(),
                                h: (wy - start_wy).abs(),
                            };
                            let mut next_sel = base_selection.clone();
                            for (id, r) in &rects_move {
                                if rects_intersect(box_r, *r) {
                                    next_sel.insert(id.clone());
                                }
                            }
                            if next_sel != cur_selected_move {
                                on_select.call(next_sel);
                            }
                            drag.set(Some(DragMode::Marquee {
                                start_wx,
                                start_wy,
                                cur_wx: wx,
                                cur_wy: wy,
                                additive,
                                base_selection,
                            }));
                        }
                    }
                }
            },
            onmouseup: move |_| {
                if drag.peek().is_some() {
                    drag.set(None);
                }
            },
            onmouseleave: move |_| {
                if drag.peek().is_some() {
                    drag.set(None);
                }
            },

            // ── World layer (translated + scaled) ───────────────────────────
            div { class: "absolute top-0 left-0", style: "{world_style}",
                // SVG wire layer (unlit first, lit on top)
                svg {
                    class: "absolute overflow-visible pointer-events-none",
                    style: "left: {min_x:.1}px; top: {min_y:.1}px;",
                    width: "{world_w:.1}",
                    height: "{world_h:.1}",
                    view_box: "{min_x:.1} {min_y:.1} {world_w:.1} {world_h:.1}",
                    for w in wires.iter().filter(|w| !w.lit).chain(wires.iter().filter(|w| w.lit)) {
                        {
                            let wkey = w.key.clone();
                            let wkey_enter = wkey.clone();
                            let wkey_leave = wkey.clone();
                            let from_id = w.from.clone();
                            let to_id = w.to.clone();
                            let d = w.path.as_str();
                            let is_direct = w.kind == "direct";
                            let is_everyone = w.kind == "everyone";
                            let cuttable = !is_everyone && !is_wiring;
                            let is_hov = cuttable && hovered_wire.read().as_deref() == Some(wkey.as_str());
                            let stroke = if is_hov || w.lit {
                                "var(--px-crimson)"
                            } else if is_direct {
                                "var(--px-wg)"
                            } else {
                                "var(--px-wire-idle)"
                            };
                            let dash = if is_direct {
                                "2 5"
                            } else if is_everyone {
                                "5 4"
                            } else {
                                ""
                            };
                            let stroke_w = if is_hov {
                                "3.2"
                            } else if w.lit {
                                "2.5"
                            } else {
                                "1.7"
                            };
                            let opacity = if w.dim && !is_hov { "0.14" } else { "1" };
                            rsx! {
                                g { key: "wire-{wkey}",
                                    path {
                                        d: "{d}",
                                        fill: "none",
                                        stroke: "{stroke}",
                                        stroke_width: "{stroke_w}",
                                        stroke_dasharray: "{dash}",
                                        stroke_linecap: "round",
                                        opacity: "{opacity}",
                                    }
                                    // Wide hit area for click-to-unwire (skipped for inherited `everyone` edges and during wiring)
                                    if cuttable {
                                        path {
                                            d: "{d}",
                                            fill: "none",
                                            stroke: "transparent",
                                            stroke_width: "14",
                                            class: "pointer-events-auto cursor-pointer",
                                            onmouseenter: move |_| hovered_wire.set(Some(wkey_enter.clone())),
                                            onmouseleave: move |_| {
                                                if hovered_wire.peek().as_deref() == Some(wkey_leave.as_str()) {
                                                    hovered_wire.set(None);
                                                }
                                            },
                                            onmousedown: move |ev: MouseEvent| {
                                                if matches!(ev.trigger_button(), Some(MouseButton::Primary)) && !space_pan {
                                                    ev.stop_propagation();
                                                }
                                            },
                                            onclick: move |ev: MouseEvent| {
                                                ev.stop_propagation();
                                                on_click_wire.call((from_id.clone(), to_id.clone()));
                                            },
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Active rubber-band wiring line
                    if let Some((sx, sy, tx, ty)) = rubber_band {
                        line {
                            x1: "{sx:.1}",
                            y1: "{sy:.1}",
                            x2: "{tx:.1}",
                            y2: "{ty:.1}",
                            stroke: "var(--px-crimson)",
                            stroke_width: "2.2",
                            stroke_dasharray: "5 4",
                            stroke_linecap: "round",
                        }
                    }

                    // Marquee selection box
                    if let Some(m) = marquee_rect {
                        rect {
                            x: "{m.x:.1}",
                            y: "{m.y:.1}",
                            width: "{m.w:.1}",
                            height: "{m.h:.1}",
                            fill: "var(--px-crimson-soft)",
                            stroke: "var(--px-crimson)",
                            stroke_width: "1.2",
                            stroke_dasharray: "4 3",
                            rx: "4",
                        }
                    }
                }

                // ── Peer cards ──────────────────────────────────────────────
                for p in &graph.peers {
                    if let Some(&rect) = rects.get(&p.id) {
                        {
                            let id = p.id.clone();
                        let pname = p.name.clone();
                        let is_sel = selected.contains(&id);
                        let is_linked = connected_nodes.is_some_and(|s| s.contains(&id));
                        let is_dim = connected_nodes.is_some() && !is_linked;
                        let meta = peer_meta.get(&p.name);
                        let accent_cls = peer_color_class(meta.and_then(|m| m.color.as_deref()));
                        let tags = meta.map(|m| m.tags.as_slice()).unwrap_or(&[]);
                        let icon = peer_icons.get(&p.name).cloned();
                        let badge_txt = if p.transport == "tailscale" { "TS" } else { "WG" };
                        let is_wiring_src = matches!(
                            &wiring_from,
                            Some(WireEndpoint::Peer { name }) if name == &p.name
                        );
                        let can_accept_wire = false;
                        let border_cls = if is_wiring_src || is_sel {
                            "border-px-crimson ring-1 ring-px-crimson/50 bg-px-hover"
                        } else if is_linked {
                            "border-px-crimson-ring bg-px-elevated"
                        } else {
                            "border-px-border bg-px-elevated hover:border-px-border-strong"
                        };
                        let opacity_cls = if is_dim { "opacity-30" } else { "opacity-100" };
                        let port_cls = match orientation {
                            Orientation::Horizontal => "-right-2 top-1/2 -translate-y-1/2",
                            Orientation::Vertical => "left-1/2 -bottom-2 -translate-x-1/2",
                        };

                        let id_down = id.clone();
                        let id_dbl = id.clone();
                        let rects_for_drag = rects.clone();
                        let sel_for_drag = selected.clone();
                        let pname_wire = pname.clone();

                        rsx! {
                            div {
                                key: "{id}",
                                class: "px-topo-card absolute rounded-lg border px-3 py-2 flex flex-col justify-center transition-colors {border_cls} {accent_cls} {opacity_cls}",
                                style: "left: {rect.x:.1}px; top: {rect.y:.1}px; width: {rect.w:.1}px; min-height: {rect.h:.1}px;",
                                role: "button",
                                tabindex: "0",
                                "aria-pressed": if is_sel { "true" } else { "false" },
                                onmousedown: move |ev: MouseEvent| {
                                    if matches!(ev.trigger_button(), Some(MouseButton::Auxiliary)) || space_pan {
                                        return;
                                    }
                                    if !matches!(ev.trigger_button(), Some(MouseButton::Primary)) {
                                        return;
                                    }
                                    ev.stop_propagation();
                                    if is_wiring {
                                        return;
                                    }
                                    let shift = ev.modifiers().shift();
                                    let mut next_sel = sel_for_drag.clone();
                                    if shift {
                                        if next_sel.contains(&id_down) {
                                            next_sel.remove(&id_down);
                                        } else {
                                            next_sel.insert(id_down.clone());
                                        }
                                        on_select.call(next_sel);
                                        return;
                                    }
                                    let drag_ids: Vec<String> = if next_sel.contains(&id_down) && next_sel.len() > 1 {
                                        next_sel.iter().cloned().collect()
                                    } else {
                                        let mut single = HashSet::new();
                                        single.insert(id_down.clone());
                                        on_select.call(single);
                                        vec![id_down.clone()]
                                    };
                                    let mut orig_positions = BTreeMap::new();
                                    for did in drag_ids {
                                        if let Some(r) = rects_for_drag.get(&did) {
                                            orig_positions.insert(did, (r.x, r.y));
                                        }
                                    }
                                    let coords = ev.client_coordinates();
                                    drag.set(Some(DragMode::Nodes {
                                        anchor_id: id_down.clone(),
                                        start_cx: coords.x,
                                        start_cy: coords.y,
                                        moved: false,
                                        orig_positions,
                                    }));
                                },
                                ondoubleclick: move |ev: MouseEvent| {
                                    ev.stop_propagation();
                                    on_focus_selection.call(Some(id_dbl.clone()));
                                },
                                onkeydown: {
                                    let id_key = id.clone();
                                    move |ev: KeyboardEvent| {
                                        if matches!(ev.key(), Key::Enter) || ev.key().to_string() == " " {
                                            ev.prevent_default();
                                            if can_accept_wire {
                                                on_complete_wire.call(id_key.clone());
                                            } else {
                                                let mut s = HashSet::new();
                                                s.insert(id_key.clone());
                                                on_select.call(s);
                                            }
                                        }
                                    }
                                },
                                div { class: "flex items-center justify-between gap-2",
                                    span { class: "flex items-center gap-2 min-w-0",
                                        super::super::components::DeviceIcon { icon }
                                        span { class: "font-semibold text-xs text-px-ink truncate", "{p.name}" }
                                    }
                                    span { class: "px-tag px-sm shrink-0", "{badge_txt}" }
                                }
                                super::super::components::MidClip {
                                    class: "text-[10.5px] text-px-muted tabular-mono mt-0.5",
                                    text: p.subtitle.clone(),
                                }
                                if show_tags && !tags.is_empty() {
                                    div { class: "flex flex-wrap gap-1 mt-1",
                                        for tag in tags.iter().take(3) {
                                            span { class: "text-[10px] px-1.5 py-0 rounded bg-px-canvas border border-px-border text-px-ink-2",
                                                "#{tag}"
                                            }
                                        }
                                        if tags.len() > 3 {
                                            span { class: "text-[10px] text-px-muted", "+{tags.len() - 3}" }
                                        }
                                    }
                                }
                                // Output wiring port dot
                                button {
                                    r#type: "button",
                                    title: "Wire from {p.name}",
                                    "aria-label": "Start wire from {p.name}",
                                    class: "px-topo-port absolute {port_cls} w-3.5 h-3.5 rounded-full border-2 flex items-center justify-center cursor-crosshair transition",
                                    class: if is_wiring_src { "bg-px-crimson border-px-crimson scale-110" } else { "bg-px-surface border-px-border-strong hover:border-px-crimson hover:bg-px-crimson-soft" },
                                    onmousedown: move |ev: MouseEvent| {
                                        ev.stop_propagation();
                                    },
                                    onkeydown: move |ev: KeyboardEvent| {
                                        ev.stop_propagation();
                                    },
                                    onclick: move |ev: MouseEvent| {
                                        ev.stop_propagation();
                                        if is_wiring_src {
                                            on_start_wire.call(None);
                                        } else {
                                            on_start_wire.call(Some(WireEndpoint::Peer {
                                                name: pname_wire.clone(),
                                            }));
                                        }
                                    },
                                }
                            }
                        }
                        }
                    }
                }

                // ── Shared Grant hub pills ──────────────────────────────────
                for g in &graph.grants {
                    if let Some(&rect) = rects.get(&g.id) {
                        {
                            let id = g.id.clone();
                        let gname = g.name.clone();
                        let is_sel = selected.contains(&id);
                        let is_linked = connected_nodes.is_some_and(|s| s.contains(&id));
                        let is_dim = connected_nodes.is_some() && !is_linked;
                        let is_wiring_src = matches!(
                            &wiring_from,
                            Some(WireEndpoint::Grant { name }) if name == &g.name
                        );
                        let can_accept_wire = matches!(&wiring_from, Some(WireEndpoint::Peer { .. })) && !g.everyone;
                        let cls = if can_accept_wire {
                            "border-px-wg ring-1 ring-px-wg/50 bg-px-wg-soft"
                        } else if is_wiring_src || is_sel {
                            "border-px-crimson bg-px-crimson-soft"
                        } else if is_linked {
                            "border-px-crimson-ring bg-px-elevated"
                        } else {
                            "border-px-border-strong bg-px-elevated hover:bg-px-hover"
                        };
                        let opacity_cls = if is_dim && !can_accept_wire { "opacity-30" } else { "opacity-100" };
                        let dot_cls = if is_linked || is_sel { "bg-px-crimson" } else { "bg-px-muted" };
                        let port_cls = match orientation {
                            Orientation::Horizontal => "-right-2 top-1/2 -translate-y-1/2",
                            Orientation::Vertical => "left-1/2 -bottom-2 -translate-x-1/2",
                        };

                        let id_down = id.clone();
                        let id_dbl = id.clone();
                        let id_complete = id.clone();
                        let rects_for_drag = rects.clone();
                        let sel_for_drag = selected.clone();
                        let gname_wire = gname.clone();

                        rsx! {
                            div {
                                key: "{id}",
                                title: "{g.subtitle}",
                                class: "absolute rounded-full border px-3 flex items-center gap-1.5 text-xs font-semibold text-px-ink transition-colors {cls} {opacity_cls}",
                                style: "left: {rect.x:.1}px; top: {rect.y:.1}px; width: {rect.w:.1}px; height: {rect.h:.1}px;",
                                role: "button",
                                tabindex: "0",
                                "aria-pressed": if is_sel { "true" } else { "false" },
                                onmousedown: move |ev: MouseEvent| {
                                    if matches!(ev.trigger_button(), Some(MouseButton::Auxiliary)) || space_pan {
                                        return;
                                    }
                                    if !matches!(ev.trigger_button(), Some(MouseButton::Primary)) {
                                        return;
                                    }
                                    ev.stop_propagation();
                                    if can_accept_wire {
                                        on_complete_wire.call(id_complete.clone());
                                        return;
                                    }
                                    if is_wiring {
                                        return;
                                    }
                                    let shift = ev.modifiers().shift();
                                    let mut next_sel = sel_for_drag.clone();
                                    if shift {
                                        if next_sel.contains(&id_down) {
                                            next_sel.remove(&id_down);
                                        } else {
                                            next_sel.insert(id_down.clone());
                                        }
                                        on_select.call(next_sel);
                                        return;
                                    }
                                    let drag_ids: Vec<String> = if next_sel.contains(&id_down) && next_sel.len() > 1 {
                                        next_sel.iter().cloned().collect()
                                    } else {
                                        let mut single = HashSet::new();
                                        single.insert(id_down.clone());
                                        on_select.call(single);
                                        vec![id_down.clone()]
                                    };
                                    let mut orig_positions = BTreeMap::new();
                                    for did in drag_ids {
                                        if let Some(r) = rects_for_drag.get(&did) {
                                            orig_positions.insert(did, (r.x, r.y));
                                        }
                                    }
                                    let coords = ev.client_coordinates();
                                    drag.set(Some(DragMode::Nodes {
                                        anchor_id: id_down.clone(),
                                        start_cx: coords.x,
                                        start_cy: coords.y,
                                        moved: false,
                                        orig_positions,
                                    }));
                                },
                                ondoubleclick: move |ev: MouseEvent| {
                                    ev.stop_propagation();
                                    on_focus_selection.call(Some(id_dbl.clone()));
                                },
                                onkeydown: {
                                    let id_key = id.clone();
                                    move |ev: KeyboardEvent| {
                                        if matches!(ev.key(), Key::Enter) || ev.key().to_string() == " " {
                                            ev.prevent_default();
                                            if can_accept_wire {
                                                on_complete_wire.call(id_key.clone());
                                            } else {
                                                let mut s = HashSet::new();
                                                s.insert(id_key.clone());
                                                on_select.call(s);
                                            }
                                        }
                                    }
                                },
                                span { class: "w-1.5 h-1.5 rounded-full shrink-0 {dot_cls}" }
                                span { class: "truncate", "{g.name}" }
                                span { class: "ml-auto text-[10.5px] font-medium text-px-muted tabular-mono shrink-0",
                                    if g.has_gui {
                                        "GUI"
                                    } else if g.everyone {
                                        "everyone"
                                    } else {
                                        "{g.attached_count}"
                                    }
                                }
                                // Output wiring port dot for shared grant -> target
                                button {
                                    r#type: "button",
                                    title: "Wire shared grant {g.name} to a target",
                                    "aria-label": "Start wire from grant {g.name}",
                                    class: "px-topo-port absolute {port_cls} w-3.5 h-3.5 rounded-full border-2 cursor-crosshair transition",
                                    class: if is_wiring_src { "bg-px-crimson border-px-crimson scale-110" } else { "bg-px-surface border-px-border-strong hover:border-px-crimson hover:bg-px-crimson-soft" },
                                    onmousedown: move |ev: MouseEvent| {
                                        ev.stop_propagation();
                                    },
                                    onkeydown: move |ev: KeyboardEvent| {
                                        ev.stop_propagation();
                                    },
                                    onclick: move |ev: MouseEvent| {
                                        ev.stop_propagation();
                                        if is_wiring_src {
                                            on_start_wire.call(None);
                                        } else {
                                            on_start_wire.call(Some(WireEndpoint::Grant {
                                                name: gname_wire.clone(),
                                            }));
                                        }
                                    },
                                }
                            }
                        }
                        }
                    }
                }

                // ── Destination target cards ────────────────────────────────
                for t in &graph.targets {
                    if let Some(&rect) = rects.get(&t.id) {
                        {
                            let id = t.id.clone();
                        let is_sel = selected.contains(&id);
                        let is_linked = connected_nodes.is_some_and(|s| s.contains(&id));
                        let is_dim = connected_nodes.is_some() && !is_linked;
                        let can_accept_wire = is_wiring;
                        let border_cls = if can_accept_wire {
                            "border-px-wg ring-1 ring-px-wg/50 bg-px-wg-soft"
                        } else if is_sel {
                            "border-px-crimson ring-1 ring-px-crimson/50 bg-px-hover"
                        } else if is_linked {
                            "border-px-crimson-ring bg-px-elevated"
                        } else {
                            "border-px-border bg-px-elevated hover:border-px-border-strong"
                        };
                        let opacity_cls = if is_dim && !can_accept_wire { "opacity-30" } else { "opacity-100" };
                        let in_port_cls = match orientation {
                            Orientation::Horizontal => "-left-1.5 top-1/2 -translate-y-1/2",
                            Orientation::Vertical => "left-1/2 -top-1.5 -translate-x-1/2",
                        };

                        let id_down = id.clone();
                        let id_dbl = id.clone();
                        let id_complete = id.clone();
                        let rects_for_drag = rects.clone();
                        let sel_for_drag = selected.clone();

                        rsx! {
                            div {
                                key: "{id}",
                                class: "px-topo-card absolute rounded-lg border px-3 py-2 flex flex-col justify-center transition-colors {border_cls} {opacity_cls}",
                                style: "left: {rect.x:.1}px; top: {rect.y:.1}px; width: {rect.w:.1}px; height: {rect.h:.1}px;",
                                role: "button",
                                tabindex: "0",
                                "aria-pressed": if is_sel { "true" } else { "false" },
                                onmousedown: move |ev: MouseEvent| {
                                    if matches!(ev.trigger_button(), Some(MouseButton::Auxiliary)) || space_pan {
                                        return;
                                    }
                                    if !matches!(ev.trigger_button(), Some(MouseButton::Primary)) {
                                        return;
                                    }
                                    ev.stop_propagation();
                                    if can_accept_wire {
                                        on_complete_wire.call(id_complete.clone());
                                        return;
                                    }
                                    let shift = ev.modifiers().shift();
                                    let mut next_sel = sel_for_drag.clone();
                                    if shift {
                                        if next_sel.contains(&id_down) {
                                            next_sel.remove(&id_down);
                                        } else {
                                            next_sel.insert(id_down.clone());
                                        }
                                        on_select.call(next_sel);
                                        return;
                                    }
                                    let drag_ids: Vec<String> = if next_sel.contains(&id_down) && next_sel.len() > 1 {
                                        next_sel.iter().cloned().collect()
                                    } else {
                                        let mut single = HashSet::new();
                                        single.insert(id_down.clone());
                                        on_select.call(single);
                                        vec![id_down.clone()]
                                    };
                                    let mut orig_positions = BTreeMap::new();
                                    for did in drag_ids {
                                        if let Some(r) = rects_for_drag.get(&did) {
                                            orig_positions.insert(did, (r.x, r.y));
                                        }
                                    }
                                    let coords = ev.client_coordinates();
                                    drag.set(Some(DragMode::Nodes {
                                        anchor_id: id_down.clone(),
                                        start_cx: coords.x,
                                        start_cy: coords.y,
                                        moved: false,
                                        orig_positions,
                                    }));
                                },
                                ondoubleclick: move |ev: MouseEvent| {
                                    ev.stop_propagation();
                                    on_focus_selection.call(Some(id_dbl.clone()));
                                },
                                onkeydown: {
                                    let id_key = id.clone();
                                    move |ev: KeyboardEvent| {
                                        if matches!(ev.key(), Key::Enter) || ev.key().to_string() == " " {
                                            ev.prevent_default();
                                            if can_accept_wire {
                                                on_complete_wire.call(id_key.clone());
                                            } else {
                                                let mut s = HashSet::new();
                                                s.insert(id_key.clone());
                                                on_select.call(s);
                                            }
                                        }
                                    }
                                },
                                span { class: "absolute {in_port_cls} w-2.5 h-2.5 rounded-full bg-px-surface border-2 border-px-border-strong pointer-events-none" }
                                div { class: "flex items-center justify-between gap-2",
                                    span { class: "font-semibold text-xs text-px-ink truncate", "{t.name}" }
                                    span { class: "px-tag px-sm shrink-0", "{t.kind}" }
                                }
                                super::super::components::MidClip {
                                    class: "text-[10.5px] text-px-muted tabular-mono mt-0.5",
                                    text: t.subtitle.clone(),
                                }
                            }
                        }
                        }
                    }
                }
            }

            // ── Floating HUD: Top-left ──────────────────────────────────────
            div {
                class: "absolute top-3 left-3 z-10 flex items-center gap-1.5 flex-wrap max-w-[calc(100%-8.5rem)]",
                onmousedown: move |ev: MouseEvent| ev.stop_propagation(),
                div { class: "px-topo-hud flex items-center gap-1 p-1 rounded-lg",
                    button {
                        r#type: "button",
                        class: "px-topo-hud-btn",
                        title: if orientation == Orientation::Horizontal {
                            "Switch to Vertical layout"
                        } else {
                            "Switch to Horizontal layout"
                        },
                        onclick: move |_| on_toggle_orientation.call(()),
                        if orientation == Orientation::Horizontal { "→ Horizontal" } else { "↓ Vertical" }
                    }
                    span { class: "w-px h-4 bg-px-border" }
                    button {
                        r#type: "button",
                        class: "px-topo-hud-btn",
                        title: "Reset nodes to tidy spacing",
                        onclick: move |_| on_cleanup.call(()),
                        "Clean up"
                        if layout_dirty {
                            span { class: "ml-1 w-1.5 h-1.5 rounded-full bg-px-amber inline-block" }
                        }
                    }
                    span { class: "w-px h-4 bg-px-border" }
                    button {
                        r#type: "button",
                        class: "px-topo-hud-btn text-px-ink",
                        title: "Add a direct IP or domain rule",
                        onclick: {
                            let src = wiring_from.clone();
                            move |_| on_open_quick_host.call(src.clone())
                        },
                        "+ IP / Domain"
                    }
                }

                if let Some(view_name) = active_view_name {
                    div { class: "px-topo-hud flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs text-px-ink",
                        span { class: "text-px-muted", "View:" }
                        span { class: "font-medium", "{view_name}" }
                        button {
                            r#type: "button",
                            class: "text-px-muted hover:text-px-ink cursor-pointer ml-0.5",
                            "aria-label": "Clear active filter view",
                            onclick: move |_| on_clear_filters.call(()),
                            "×"
                        }
                    }
                } else if active_filter_count > 0 {
                    div { class: "px-topo-hud flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs text-px-ink",
                        span { "{active_filter_count} filter(s)" }
                        button {
                            r#type: "button",
                            class: "text-px-crimson hover:underline cursor-pointer",
                            onclick: move |_| on_clear_filters.call(()),
                            "Reset"
                        }
                    }
                }

                if selected_count > 1 {
                    div { class: "px-topo-hud flex items-center gap-1 p-1 rounded-lg text-xs",
                        span { class: "px-1.5 font-medium text-px-ink tabular-mono", "{selected_count} selected" }
                        span { class: "w-px h-4 bg-px-border" }
                        button {
                            r#type: "button",
                            class: "px-topo-hud-btn",
                            title: "Align selected nodes in a row",
                            onclick: move |_| on_align.call(AlignAxis::Row),
                            "Align Row"
                        }
                        button {
                            r#type: "button",
                            class: "px-topo-hud-btn",
                            title: "Align selected nodes in a column",
                            onclick: move |_| on_align.call(AlignAxis::Column),
                            "Align Col"
                        }
                    }
                }
            }

            // ── Floating HUD: Active wiring banner ──────────────────────────
            if let Some(src_label) = wiring_src_label {
                div {
                    class: "absolute top-14 left-1/2 -translate-x-1/2 z-20 px-topo-hud px-3 py-1.5 rounded-full flex items-center gap-2 text-xs border-px-crimson",
                    onmousedown: move |ev: MouseEvent| ev.stop_propagation(),
                    span { class: "w-2 h-2 rounded-full bg-px-crimson" }
                    span { class: "text-px-ink",
                        "Wiring from "
                        strong { "{src_label}" }
                        " — click a highlighted target or "
                    }
                    button {
                        r#type: "button",
                        class: "text-px-crimson font-medium hover:underline cursor-pointer",
                        onclick: {
                            let src = wiring_from.clone();
                            move |_| on_open_quick_host.call(src.clone())
                        },
                        "+ IP / Domain"
                    }
                    button {
                        r#type: "button",
                        class: "text-px-muted hover:text-px-ink cursor-pointer ml-1",
                        onclick: move |_| on_start_wire.call(None),
                        "Cancel (Esc)"
                    }
                }
            }

            // ── Floating HUD: Top-right Panel toggle ────────────────────────
            div {
                class: "absolute top-3 right-3 z-10",
                onmousedown: move |ev: MouseEvent| ev.stop_propagation(),
                button {
                    id: "px-topo-panel-btn",
                    r#type: "button",
                    class: "px-topo-hud px-topo-hud-btn px-2.5 py-1.5 rounded-lg font-medium",
                    "aria-expanded": if panel_open { "true" } else { "false" },
                    onclick: move |_| on_toggle_panel.call(()),
                    if panel_open { "Hide panel" } else { "Panel" }
                }
            }

            // ── Floating HUD: Bottom-left Zoom / Fit / Focus ────────────────
            div {
                class: "absolute bottom-3 left-3 z-10 flex items-center gap-2",
                onmousedown: move |ev: MouseEvent| ev.stop_propagation(),
                div { class: "px-topo-hud flex items-center gap-0.5 p-1 rounded-lg",
                    button {
                        r#type: "button",
                        class: "px-topo-hud-btn w-7 text-center",
                        "aria-label": "Zoom out",
                        onclick: move |_| on_camera.call(camera.zoom_at(1.0 / 1.15, 320.0, 220.0)),
                        "−"
                    }
                    span { class: "text-[11px] tabular-mono text-px-ink-2 px-1.5 min-w-[44px] text-center",
                        "{zoom_pct}%"
                    }
                    button {
                        r#type: "button",
                        class: "px-topo-hud-btn w-7 text-center",
                        "aria-label": "Zoom in",
                        onclick: move |_| on_camera.call(camera.zoom_at(1.15, 320.0, 220.0)),
                        "+"
                    }
                    span { class: "w-px h-4 bg-px-border mx-0.5" }
                    button {
                        r#type: "button",
                        class: "px-topo-hud-btn",
                        title: "Fit all visible nodes (0)",
                        onclick: move |_| on_fit_all.call(()),
                        "Fit"
                    }
                    button {
                        r#type: "button",
                        class: if focused_nodes.is_some() {
                            "px-topo-hud-btn text-px-crimson font-semibold"
                        } else {
                            "px-topo-hud-btn"
                        },
                        disabled: selected.is_empty() && focused_nodes.is_none(),
                        title: "Focus selected subgraph (F)",
                        onclick: move |_| on_focus_selection.call(None),
                        if focused_nodes.is_some() { "Unfocus" } else { "Focus" }
                    }
                }
                span { class: "hidden xl:inline text-[11px] text-px-muted px-topo-hud px-2 py-1 rounded-md",
                    "Middle-drag or Space+drag to pan · Drag empty canvas to select · Click wire to cut"
                }
            }

            // ── Floating HUD: Bottom-right Minimap ──────────────────────────
            if show_minimap && !rects.is_empty() {
                button {
                    r#type: "button",
                    title: "Minimap (click to fit all)",
                    "aria-label": "Topology minimap, click to fit all",
                    class: "px-topo-minimap hidden sm:block absolute bottom-3 right-3 z-10 px-topo-hud rounded-lg p-1.5 cursor-pointer hover:border-px-border-strong",
                    onmousedown: move |ev: MouseEvent| ev.stop_propagation(),
                    onclick: move |_| on_fit_all.call(()),
                    svg {
                        width: "148",
                        height: "92",
                        view_box: "{min_x:.1} {min_y:.1} {world_w:.1} {world_h:.1}",
                        for (id, r) in &rects {
                            {
                                let fill = if selected.contains(id) {
                                    "var(--px-crimson)"
                                } else if let Some(pname) = id.strip_prefix("peer:") {
                                    peer_meta
                                        .get(pname)
                                        .and_then(|m| m.color.as_deref())
                                        .map(peer_color_var)
                                        .unwrap_or("var(--px-ink-2)")
                                } else if id.starts_with("grant:") {
                                    "var(--px-amber)"
                                } else {
                                    "var(--px-ts)"
                                };
                                rsx! {
                                    rect {
                                        key: "mm-{id}",
                                        x: "{r.x:.1}",
                                        y: "{r.y:.1}",
                                        width: "{r.w:.1}",
                                        height: "{r.h:.1}",
                                        rx: "12",
                                        fill: "{fill}",
                                        opacity: "0.78",
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
