//! Access topology. Desktop (`>= md`): peers and targets in two columns with the
//! grants as pills on the SVG bezier wires between them (direct peer rules have no pill:
//! their wires run straight from peer to target), plus a mobile
//! tap-to-trace segmented view (`< md`) that requires no horizontal scrolling.

use std::collections::HashSet;

use dioxus::prelude::*;

use crate::types::TopologyDto;

use super::components::plural;
use super::icons::IconChevronRight;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MobileStage {
    Peers,
    Grants,
    Targets,
}

#[component]
pub fn TopologyPanel(
    topology: TopologyDto,
    selected_node: Option<String>,
    #[props(default)] inspector_open: bool,
    on_select: EventHandler<Option<String>>,
    on_open_inspector: EventHandler<()>,
) -> Element {
    let icons = use_context::<Signal<crate::types::PeerIcons>>();
    const ROW_H: i32 = 62;
    const ROW_GAP: i32 = 10;
    const STEP: i32 = ROW_H + ROW_GAP;
    const HALF: i32 = ROW_H / 2;
    // the lane between peers and targets, with the grant pills in its middle
    const LANE_W: i32 = 260;
    const HUB_X0: i32 = 64;
    const HUB_X1: i32 = LANE_W - HUB_X0;
    const HUB_H: i32 = 28;
    const HUB_GAP: i32 = 10;

    let mut mobile_stage = use_signal(|| MobileStage::Peers);

    let max_rows = topology.peers.len().max(topology.targets.len()).max(1);
    let rows_height = (max_rows as i32) * STEP - ROW_GAP;

    let trace = compute_connected(&topology, selected_node.as_deref());
    let connected = trace.as_ref().map(|(nodes, _)| nodes);
    let traced_edges = trace.as_ref().map(|(_, edges)| edges);

    let peer_idx = |id: &str| topology.peers.iter().position(|p| p.id == id);
    let target_idx = |id: &str| topology.targets.iter().position(|t| t.id == id);
    let row_y = |i: usize| (i as i32) * STEP + HALF;

    // Each shared grant sits in the lane level with the middle of what it joins, pushed down so no two
    // overlap. Direct peer rules run straight from peer to target in 1 hop.
    let mut hubs: Vec<(usize, i32)> = topology
        .grants
        .iter()
        .enumerate()
        .map(|(gi, g)| {
            let ys: Vec<i32> = topology
                .edges
                .iter()
                .filter_map(|e| {
                    if e.to == g.id {
                        peer_idx(&e.from).map(row_y)
                    } else if e.from == g.id {
                        target_idx(&e.to).map(row_y)
                    } else {
                        None
                    }
                })
                .collect();
            let pref = if ys.is_empty() {
                row_y(gi)
            } else {
                ys.iter().sum::<i32>() / ys.len() as i32
            };
            (gi, pref)
        })
        .collect();
    hubs.sort_by_key(|(_, y)| *y);
    let mut next_free = HUB_H / 2;
    for hub in hubs.iter_mut() {
        hub.1 = hub.1.max(next_free);
        next_free = hub.1 + HUB_H + HUB_GAP;
    }
    let hub_y = |id: &str| {
        hubs.iter()
            .find(|(gi, _)| topology.grants[*gi].id == id)
            .map(|(_, y)| *y)
    };
    let lane_height = hubs.last().map(|(_, y)| y + HUB_H / 2).unwrap_or(0);
    let svg_height = rows_height.max(lane_height);

    let lit_dim = |edge_idx: usize| {
        let lit = traced_edges.is_some_and(|edges| edges.contains(&edge_idx));
        (lit, traced_edges.is_some() && !lit)
    };
    // (path, colour, lit, dim, dash pattern)
    let mut wires: Vec<(String, &'static str, bool, bool, &'static str)> = Vec::new();
    for (ei, e) in topology.edges.iter().enumerate() {
        if let (Some(pi), Some(ti)) = (peer_idx(&e.from), target_idx(&e.to)) {
            // 1-hop direct wire from peer.rules straight to target
            let (y1, y2) = (row_y(pi), row_y(ti));
            let (lit, dim) = lit_dim(ei);
            let mid = LANE_W / 2;
            wires.push((
                format!("M 0 {y1} C {mid} {y1}, {mid} {y2}, {LANE_W} {y2}"),
                if lit {
                    wire_color(true)
                } else {
                    "var(--px-wg)"
                },
                lit,
                dim,
                "1.5 4.5",
            ));
        } else if let (Some(pi), Some(gy)) = (peer_idx(&e.from), hub_y(&e.to)) {
            let y1 = row_y(pi);
            let c = HUB_X0 / 2;
            let (lit, dim) = lit_dim(ei);
            let dash = if e.kind == "everyone" { "4 3" } else { "" };
            wires.push((
                format!("M 0 {y1} C {c} {y1}, {c} {gy}, {HUB_X0} {gy}"),
                wire_color(lit),
                lit,
                dim,
                dash,
            ));
        } else if let (Some(gy), Some(ti)) = (hub_y(&e.from), target_idx(&e.to)) {
            let y2 = row_y(ti);
            let c = HUB_X1 + (LANE_W - HUB_X1) / 2;
            let (lit, dim) = lit_dim(ei);
            wires.push((
                format!("M {HUB_X1} {gy} C {c} {gy}, {c} {y2}, {LANE_W} {y2}"),
                wire_color(lit),
                lit,
                dim,
                "",
            ));
        }
    }
    let shared_count = topology.grants.len();

    let trace_summary = selected_node
        .as_deref()
        .and_then(|sel| summarize_trace(&topology, sel, connected, traced_edges));

    let stage = *mobile_stage.read();
    let traced_peers_count = connected
        .as_ref()
        .map(|s| topology.peers.iter().filter(|p| s.contains(&p.id)).count());
    let traced_grants_count = connected
        .as_ref()
        .map(|s| topology.grants.iter().filter(|g| s.contains(&g.id)).count());
    let traced_targets_count = connected.as_ref().map(|s| {
        topology
            .targets
            .iter()
            .filter(|t| s.contains(&t.id))
            .count()
    });

    rsx! {
        // a click anywhere off the nodes clears the selection
        div { class: "space-y-3 min-h-full", onclick: move |_| on_select.call(None),
            // Toolbar / trace status strip
            div { class: "flex items-center justify-between gap-2 flex-wrap", onclick: move |e| e.stop_propagation(),
                if let Some((label, summary)) = trace_summary {
                    div { class: "flex items-center gap-2 min-w-0 flex-wrap",
                        span { class: "px-status px-status-trace",
                            "Tracing"
                        }
                        span { class: "text-xs font-medium text-px-ink truncate", "{label}" }
                        span { class: "text-xs text-px-muted", "· {summary}" }
                    }
                    div { class: "flex items-center gap-1.5 shrink-0",
                        if !inspector_open {
                            button {
                                r#type: "button",
                                class: "min-h-[40px] md:min-h-0 text-xs font-medium px-3 md:px-2.5 py-1.5 md:py-1 rounded-lg md:rounded-md bg-px-crimson text-white hover:brightness-110 transition cursor-pointer",
                                onclick: move |_| on_open_inspector.call(()),
                                "Inspect"
                            }
                        }
                        button {
                            r#type: "button",
                            class: "min-h-[40px] md:min-h-0 text-xs px-3 md:px-2.5 py-1.5 md:py-1 rounded-lg md:rounded-md bg-px-elevated border border-px-border text-px-ink-2 hover:text-px-ink cursor-pointer",
                            onclick: move |_| on_select.call(None),
                            "Clear"
                        }
                    }
                } else {
                    p { class: "text-xs text-px-ink-2",
                        "Tap or click any peer, grant, or target to trace effective access and open the inspector."
                    }
                }
            }

            // Mobile Tap-to-Trace segmented topology (< md)
            div { class: "md:hidden space-y-3", onclick: move |e| e.stop_propagation(),
                div {
                    class: "px-seg grid grid-cols-3",
                    role: "tablist",
                    "aria-label": "Topology stages",
                    button {
                        r#type: "button",
                        role: "tab",
                        "aria-selected": if stage == MobileStage::Peers { "true" } else { "false" },
                        class: if stage == MobileStage::Peers {
                            "px-seg-on min-h-[40px] text-xs font-semibold px-2"
                        } else {
                            "min-h-[40px] text-xs font-medium px-2"
                        },
                        onclick: move |_| mobile_stage.set(MobileStage::Peers),
                        if let Some(n) = traced_peers_count {
                            "Peers ({n}/{topology.peers.len()})"
                        } else {
                            "Peers ({topology.peers.len()})"
                        }
                    }
                    button {
                        r#type: "button",
                        role: "tab",
                        "aria-selected": if stage == MobileStage::Grants { "true" } else { "false" },
                        class: if stage == MobileStage::Grants {
                            "px-seg-on min-h-[40px] text-xs font-semibold px-2"
                        } else {
                            "min-h-[40px] text-xs font-medium px-2"
                        },
                        onclick: move |_| mobile_stage.set(MobileStage::Grants),
                        if let Some(n) = traced_grants_count {
                            "Grants ({n}/{topology.grants.len()})"
                        } else {
                            "Grants ({topology.grants.len()})"
                        }
                    }
                    button {
                        r#type: "button",
                        role: "tab",
                        "aria-selected": if stage == MobileStage::Targets { "true" } else { "false" },
                        class: if stage == MobileStage::Targets {
                            "px-seg-on min-h-[40px] text-xs font-semibold px-2"
                        } else {
                            "min-h-[40px] text-xs font-medium px-2"
                        },
                        onclick: move |_| mobile_stage.set(MobileStage::Targets),
                        if let Some(n) = traced_targets_count {
                            "Targets ({n}/{topology.targets.len()})"
                        } else {
                            "Targets ({topology.targets.len()})"
                        }
                    }
                }

                match stage {
                    MobileStage::Peers => rsx! {
                        div { class: "space-y-2",
                            for p in &topology.peers {
                                {
                                    let id = p.id.clone();
                                    let is_sel = selected_node.as_deref() == Some(id.as_str());
                                    let is_linked = connected.as_ref().is_some_and(|s| s.contains(&id));
                                    let is_dim = connected.is_some() && !is_linked;
                                    let card_cls = if is_sel {
                                        "border-px-crimson bg-px-crimson-soft"
                                    } else if is_linked {
                                        "border-px-crimson-ring bg-px-elevated"
                                    } else {
                                        "border-px-border bg-px-elevated hover:border-px-border-strong"
                                    };
                                    let opacity = if is_dim { "opacity-45" } else { "opacity-100" };
                                    let badge_txt = if p.transport == "tailscale" { "TS" } else { "WG" };
                                    let grant_count = topology.edges.iter().filter(|e| e.from == id).count();
                                    rsx! {
                                        button {
                                            key: "mp-{id}",
                                            r#type: "button",
                                            class: "w-full min-h-[60px] text-left rounded-lg border px-3 py-2.5 transition cursor-pointer flex items-center justify-between gap-3 {card_cls} {opacity}",
                                            onclick: move |e| {
                                            e.stop_propagation();
                                            on_select.call(Some(id.clone()));
                                        },
                                            div { class: "min-w-0 space-y-0.5",
                                                div { class: "flex items-center gap-2 min-w-0",
                                                    span { class: "text-sm font-semibold text-px-ink truncate", "{p.name}" }
                                                    span { class: "px-tag shrink-0", "{badge_txt}" }
                                                    if is_linked && !is_sel {
                                                        span { class: "px-status px-status-trace shrink-0", "traced" }
                                                    }
                                                }
                                                div { class: "text-xs tabular-mono text-px-muted break-all",
                                                    "{p.subtitle} · "
                                                    {plural(grant_count, "grant", "grants")}
                                                }
                                            }
                                            span { class: "text-px-muted shrink-0", IconChevronRight {} }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    MobileStage::Grants => rsx! {
                        div { class: "space-y-2",
                            for g in &topology.grants {
                                {
                                    let id = g.id.clone();
                                    let is_sel = selected_node.as_deref() == Some(id.as_str());
                                    let is_linked = connected.as_ref().is_some_and(|s| s.contains(&id));
                                    let is_dim = connected.is_some() && !is_linked;
                                    let card_cls = if is_sel {
                                        "border-px-crimson bg-px-crimson-soft"
                                    } else if is_linked {
                                        "border-px-crimson-ring bg-px-elevated"
                                    } else {
                                        "border-px-border bg-px-elevated hover:border-px-border-strong"
                                    };
                                    let opacity = if is_dim { "opacity-45" } else { "opacity-100" };
                                    rsx! {
                                        button {
                                            key: "mg-{id}",
                                            r#type: "button",
                                            class: "w-full min-h-[60px] text-left rounded-lg border px-3 py-2.5 transition cursor-pointer flex items-center justify-between gap-3 {card_cls} {opacity}",
                                            onclick: move |e| {
                                            e.stop_propagation();
                                            on_select.call(Some(id.clone()));
                                        },
                                            div { class: "min-w-0 space-y-0.5",
                                                div { class: "flex items-center gap-1.5 flex-wrap",
                                                    span { class: "text-sm font-semibold text-px-ink truncate", "{g.name}" }
                                                    if g.has_gui {
                                                        span { class: "px-tag", "GUI" }
                                                    } else if g.everyone {
                                                        span { class: "px-tag", "everyone" }
                                                    } else {
                                                        span { class: "px-tag", "{g.attached_count} peer(s)" }
                                                    }
                                                    if is_linked && !is_sel {
                                                        span { class: "px-status px-status-trace", "traced" }
                                                    }
                                                }
                                                div { class: "text-xs text-px-muted truncate", "{g.subtitle}" }
                                            }
                                            span { class: "text-px-muted shrink-0", IconChevronRight {} }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    MobileStage::Targets => rsx! {
                        div { class: "space-y-2",
                            for t in &topology.targets {
                                {
                                    let id = t.id.clone();
                                    let is_sel = selected_node.as_deref() == Some(id.as_str());
                                    let is_linked = connected.as_ref().is_some_and(|s| s.contains(&id));
                                    let is_dim = connected.is_some() && !is_linked;
                                    let card_cls = if is_sel {
                                        "border-px-crimson bg-px-crimson-soft"
                                    } else if is_linked {
                                        "border-px-crimson-ring bg-px-elevated"
                                    } else {
                                        "border-px-border bg-px-elevated hover:border-px-border-strong"
                                    };
                                    let opacity = if is_dim { "opacity-45" } else { "opacity-100" };
                                    rsx! {
                                        button {
                                            key: "mt-{id}",
                                            r#type: "button",
                                            class: "w-full min-h-[60px] text-left rounded-lg border px-3 py-2.5 transition cursor-pointer flex items-center justify-between gap-3 {card_cls} {opacity}",
                                            onclick: move |e| {
                                            e.stop_propagation();
                                            on_select.call(Some(id.clone()));
                                        },
                                            div { class: "min-w-0 space-y-0.5",
                                                div { class: "flex items-center gap-1.5 flex-wrap",
                                                    span { class: "text-sm font-semibold text-px-ink truncate", "{t.name}" }
                                                    span { class: "px-tag", "{t.kind}" }
                                                    if is_linked && !is_sel {
                                                        span { class: "px-status px-status-trace", "traced" }
                                                    }
                                                }
                                                super::components::MidClip { class: "text-xs tabular-mono text-px-muted", text: t.subtitle.clone() }
                                            }
                                            span { class: "text-px-muted shrink-0", IconChevronRight {} }
                                        }
                                    }
                                }
                            }
                        }
                    },
                }
            }

            // Desktop (>= md): peers | the grants as pills on the wires | targets
            // straight on the page, not in a card of its own: the nodes are the cards
            div { class: "hidden md:block",
                div { class: "min-w-[720px] grid grid-cols-[minmax(0,1fr)_260px_minmax(0,1fr)] items-start",
                    // Column headers
                    div { class: "px-label mb-2.5 flex justify-between",
                        span { "Peers" }
                        span { class: "tabular-mono", "{topology.peers.len()}" }
                    }
                    div { class: "px-label mb-2.5 flex justify-center gap-1.5",
                        span { "Grants" }
                        span { class: "tabular-mono", "{shared_count}" }
                    }
                    div { class: "px-label mb-2.5 flex justify-between",
                        span { "Targets" }
                        span { class: "tabular-mono", "{topology.targets.len()}" }
                    }

                    // Peers column
                    div { class: "space-y-[10px]",
                        for p in &topology.peers {
                            {
                                let id = p.id.clone();
                                let is_sel = selected_node.as_deref() == Some(id.as_str());
                                let is_dim = connected.as_ref().is_some_and(|s| !s.contains(&id));
                                let border = if is_sel {
                                    "border-px-crimson bg-px-hover"
                                } else {
                                    "border-px-border bg-px-elevated hover:border-px-border-strong"
                                };
                                let opacity = if is_dim { "opacity-35" } else { "opacity-100" };
                                let badge_txt = if p.transport == "tailscale" { "TS" } else { "WG" };
                                rsx! {
                                    button {
                                        r#type: "button",
                                        key: "{id}",
                                        class: "px-node {border} {opacity}",
                                        onclick: move |e| {
                                            e.stop_propagation();
                                            on_select.call(Some(id.clone()));
                                        },
                                        div { class: "flex items-center justify-between gap-2",
                                            span { class: "flex items-center gap-2 min-w-0",
                                                super::components::DeviceIcon { icon: icons.read().get(&p.name).cloned() }
                                                span { class: "font-semibold text-xs text-px-ink truncate", "{p.name}" }
                                            }
                                            span { class: "px-tag", "{badge_txt}" }
                                        }
                                        super::components::MidClip { class: "text-[10.5px] text-px-muted tabular-mono mt-0.5", text: p.subtitle.clone() }
                                        span { class: "absolute -right-1 top-1/2 -translate-y-1/2 w-2 h-2 rounded-full bg-px-surface border-2 border-px-border-strong" }
                                    }
                                }
                            }
                        }
                    }

                    // The lane: every wire and the shared grants as pills on them.
                    div { class: "px-wires relative", style: "height: {svg_height}px;",
                        svg {
                            class: "absolute inset-0 overflow-visible",
                            width: "{LANE_W}",
                            height: "{svg_height}",
                            view_box: "0 0 {LANE_W} {svg_height}",
                            // the lit path is drawn last, over the others
                            for (i, (d, color, lit, dim, dash)) in wires.iter().enumerate().filter(|(_, w)| !w.2).chain(wires.iter().enumerate().filter(|(_, w)| w.2)) {
                                path {
                                    key: "w-{i}",
                                    d: "{d}",
                                    fill: "none",
                                    stroke: "{color}",
                                    stroke_width: if *lit { "2.5" } else { "1.6" },
                                    stroke_dasharray: "{dash}",
                                    stroke_linecap: "round",
                                    opacity: if *dim { "0.14" } else { "1" },
                                }
                            }
                        }
                        for (gi, y) in hubs.iter().copied() {
                            {
                                let g = &topology.grants[gi];
                                let id = g.id.clone();
                                let is_sel = selected_node.as_deref() == Some(id.as_str());
                                let is_linked = connected.as_ref().is_some_and(|s| s.contains(&id));
                                let is_dim = connected.is_some() && !is_linked;
                                let cls = if is_sel {
                                    "border-px-crimson bg-px-crimson-soft"
                                } else if is_linked {
                                    "border-px-crimson-ring bg-px-elevated"
                                } else {
                                    "border-px-border-strong bg-px-elevated hover:bg-px-hover"
                                };
                                let opacity = if is_dim { "opacity-35" } else { "opacity-100" };
                                let dot = if is_linked { "bg-px-crimson" } else { "bg-px-muted" };
                                let top = y - HUB_H / 2;
                                let width = HUB_X1 - HUB_X0;
                                rsx! {
                                    button {
                                        r#type: "button",
                                        key: "{id}",
                                        title: "{g.subtitle}",
                                        class: "absolute h-7 rounded-full border px-2.5 flex items-center gap-1.5 text-xs font-semibold text-px-ink transition cursor-pointer {cls} {opacity}",
                                        style: "top: {top}px; left: {HUB_X0}px; width: {width}px;",
                                        onclick: move |e| {
                                            e.stop_propagation();
                                            on_select.call(Some(id.clone()));
                                        },
                                        span { class: "w-1.5 h-1.5 rounded-full shrink-0 {dot}" }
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
                                    }
                                }
                            }
                        }
                    }

                    // Targets column
                    div { class: "space-y-[10px]",
                        for t in &topology.targets {
                            {
                                let id = t.id.clone();
                                let is_sel = selected_node.as_deref() == Some(id.as_str());
                                let is_dim = connected.as_ref().is_some_and(|s| !s.contains(&id));
                                let border = if is_sel {
                                    "border-px-crimson bg-px-hover"
                                } else {
                                    "border-px-border bg-px-elevated hover:border-px-border-strong"
                                };
                                let opacity = if is_dim { "opacity-35" } else { "opacity-100" };
                                rsx! {
                                    button {
                                        r#type: "button",
                                        key: "{id}",
                                        class: "px-node {border} {opacity}",
                                        onclick: move |e| {
                                            e.stop_propagation();
                                            on_select.call(Some(id.clone()));
                                        },
                                        span { class: "absolute -left-1 top-1/2 -translate-y-1/2 w-2 h-2 rounded-full bg-px-surface border-2 border-px-border-strong" }
                                        div { class: "flex items-center justify-between gap-2",
                                            span { class: "font-semibold text-xs text-px-ink truncate", "{t.name}" }
                                            span { class: "px-tag", "{t.kind}" }
                                        }
                                        super::components::MidClip { class: "text-[10.5px] text-px-muted tabular-mono mt-0.5", text: t.subtitle.clone() }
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

fn summarize_trace(
    topology: &TopologyDto,
    selected: &str,
    connected: Option<&HashSet<String>>,
    traced_edges: Option<&HashSet<usize>>,
) -> Option<(String, String)> {
    let set = connected?;
    let direct_edges = traced_edges.map_or(0, |edges| {
        edges
            .iter()
            .filter(|&&i| topology.edges.get(i).is_some_and(|e| e.kind == "direct"))
            .count()
    });
    if let Some(p) = topology.peers.iter().find(|p| p.id == selected) {
        let grants = topology
            .grants
            .iter()
            .filter(|g| set.contains(&g.id))
            .count();
        let targets = topology
            .targets
            .iter()
            .filter(|t| set.contains(&t.id))
            .count();
        let via = match (grants, direct_edges) {
            (g, d) if g > 0 && d > 0 => {
                format!("{} + {d} direct", plural(g, "grant", "grants"))
            }
            (0, d) if d > 0 => format!("{d} direct"),
            (g, _) => plural(g, "grant", "grants"),
        };
        return Some((
            p.name.clone(),
            format!("{via} → {}", plural(targets, "target", "targets")),
        ));
    }
    if let Some(g) = topology.grants.iter().find(|g| g.id == selected) {
        let peers = topology
            .peers
            .iter()
            .filter(|p| set.contains(&p.id))
            .count();
        let targets = topology
            .targets
            .iter()
            .filter(|t| set.contains(&t.id))
            .count();
        return Some((
            g.name.clone(),
            format!(
                "{} → {}",
                plural(peers, "peer", "peers"),
                plural(targets, "target", "targets")
            ),
        ));
    }
    if let Some(t) = topology.targets.iter().find(|t| t.id == selected) {
        let grants = topology
            .grants
            .iter()
            .filter(|g| set.contains(&g.id))
            .count();
        let peers = topology
            .peers
            .iter()
            .filter(|p| set.contains(&p.id))
            .count();
        let summary = match (grants, direct_edges) {
            (g, d) if g > 0 && d > 0 => format!(
                "{} via {} + direct",
                plural(peers, "peer", "peers"),
                plural(g, "grant", "grants")
            ),
            (0, d) if d > 0 => format!("{} (direct)", plural(peers, "peer", "peers")),
            (g, _) => format!(
                "{} via {}",
                plural(peers, "peer", "peers"),
                plural(g, "grant", "grants")
            ),
        };
        return Some((t.name.clone(), summary));
    }
    None
}

fn compute_connected(
    topology: &TopologyDto,
    selected: Option<&str>,
) -> Option<(HashSet<String>, HashSet<usize>)> {
    let id = selected?;
    let mut nodes = HashSet::new();
    let mut edges = HashSet::new();
    nodes.insert(id.to_string());
    if id.starts_with("peer:") {
        for (i, e) in topology.edges.iter().enumerate() {
            if e.from == id {
                nodes.insert(e.to.clone());
                edges.insert(i);
                for (j, e2) in topology.edges.iter().enumerate() {
                    if e2.from == e.to {
                        nodes.insert(e2.to.clone());
                        edges.insert(j);
                    }
                }
            }
        }
    } else if id.starts_with("grant:") {
        for (i, e) in topology.edges.iter().enumerate() {
            if e.to == id {
                nodes.insert(e.from.clone());
                edges.insert(i);
            }
            if e.from == id {
                nodes.insert(e.to.clone());
                edges.insert(i);
            }
        }
    } else if id.starts_with("target:") {
        for (i, e) in topology.edges.iter().enumerate() {
            if e.to == id {
                nodes.insert(e.from.clone());
                edges.insert(i);
                for (j, e2) in topology.edges.iter().enumerate() {
                    if e2.to == e.from {
                        nodes.insert(e2.from.clone());
                        edges.insert(j);
                    }
                }
            }
        }
    }
    Some((nodes, edges))
}

fn wire_color(lit: bool) -> &'static str {
    // one colour for the selected path, grey otherwise; what kind of link it is shows in the line itself
    // (dashed for the routes that skip a grant), not in its colour
    if lit {
        "var(--px-crimson)"
    } else {
        "var(--px-wire-idle)"
    }
}
