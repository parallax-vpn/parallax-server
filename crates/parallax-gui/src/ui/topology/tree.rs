//! Tree · By Peer and Tree · By Target views for the Topology page (Step 17g-2).
//!
//! Uses the same filtered graph, selection, and wiring/unwiring actions as the
//! interactive artboard, and provides an ergonomic narrow-screen alternative.

use std::collections::HashSet;

use dioxus::prelude::*;

use crate::types::{DashboardSnapshot, PeerIcons, PeerMetaMap, WireEndpoint};

use super::super::components::plural;
use super::layout::{peer_color_class, FilteredGraph, ViewMode};

fn toggle_collapsed(mut collapsed: Signal<HashSet<String>>, id: String) {
    let mut set = collapsed.write();
    if !set.remove(&id) {
        set.insert(id);
    }
}

#[allow(clippy::too_many_arguments)]
#[component]
pub fn TopologyTreeView(
    mode: ViewMode,
    snap: DashboardSnapshot,
    graph: FilteredGraph,
    peer_meta: PeerMetaMap,
    peer_icons: PeerIcons,
    selected: HashSet<String>,
    on_select_node: EventHandler<String>,
    on_unwire: EventHandler<(String, String)>,
    on_open_quick_host: EventHandler<Option<WireEndpoint>>,
) -> Element {
    let collapsed = use_signal(HashSet::<String>::new);

    if mode == ViewMode::TreeByPeer {
        return rsx! {
            div { class: "flex-1 overflow-y-auto p-4 md:p-5 space-y-3",
                div { class: "flex items-center justify-between gap-2 flex-wrap",
                    div { class: "text-xs text-px-ink-2",
                        "Tree · By Peer ({graph.peers.len()} shown)"
                    }
                    button {
                        r#type: "button",
                        class: "px-settings-btn h-8 text-xs",
                        onclick: move |_| on_open_quick_host.call(None),
                        "+ IP / Domain"
                    }
                }

                if graph.peers.is_empty() {
                    div { class: "px-panel p-6 text-center text-xs text-px-muted",
                        "No peers match the current filters."
                    }
                } else {
                    div { class: "space-y-2.5",
                        for p in &graph.peers {
                            {
                                let pid = p.id.clone();
                                let pname = p.name.clone();
                                let is_open = !collapsed.read().contains(&pid);
                                let is_sel = selected.contains(&pid);
                                let meta = peer_meta.get(&p.name);
                                let accent_cls = peer_color_class(meta.and_then(|m| m.color.as_deref()));
                                let icon = peer_icons.get(&p.name).cloned();
                                let badge_txt = if p.transport == "tailscale" { "TS" } else { "WG" };

                                let direct_targets: Vec<_> = graph
                                    .edges
                                    .iter()
                                    .filter(|e| e.from == pid && e.to.starts_with("target:"))
                                    .filter_map(|e| graph.targets.iter().find(|t| t.id == e.to))
                                    .collect();
                                let peer_grants: Vec<_> = graph
                                    .edges
                                    .iter()
                                    .filter(|e| e.from == pid && e.to.starts_with("grant:"))
                                    .filter_map(|e| graph.grants.iter().find(|g| g.id == e.to))
                                    .collect();

                                let id_toggle = pid.clone();
                                let id_sel = pid.clone();
                                let pname_quick = pname.clone();

                                rsx! {
                                    div {
                                        key: "tp-{pid}",
                                        class: "px-panel overflow-hidden {accent_cls}",
                                        class: if is_sel { "ring-1 ring-px-crimson" } else { "" },
                                        div { class: "flex items-center justify-between gap-2 px-3.5 py-2.5 border-b border-px-border",
                                            div { class: "flex items-center gap-2 min-w-0",
                                                button {
                                                    r#type: "button",
                                                    class: "px-icon-btn text-xs w-6 h-6",
                                                    "aria-expanded": if is_open { "true" } else { "false" },
                                                    onclick: move |_| toggle_collapsed(collapsed, id_toggle.clone()),
                                                    if is_open { "▾" } else { "▸" }
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "flex items-center gap-2 min-w-0 text-left cursor-pointer",
                                                    onclick: move |_| on_select_node.call(id_sel.clone()),
                                                    super::super::components::DeviceIcon { icon }
                                                    div { class: "min-w-0",
                                                        div { class: "flex items-center gap-1.5",
                                                            span { class: "text-xs font-semibold text-px-ink truncate", "{p.name}" }
                                                            span { class: "px-tag px-sm", "{badge_txt}" }
                                                        }
                                                        div { class: "text-[11px] tabular-mono text-px-muted truncate", "{p.subtitle}" }
                                                    }
                                                }
                                            }
                                            div { class: "flex items-center gap-2 shrink-0",
                                                span { class: "text-[11px] text-px-muted hidden sm:inline",
                                                    {plural(peer_grants.len(), "grant", "grants")}
                                                    " · {direct_targets.len()} direct"
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "px-link-quiet text-[11px]",
                                                    onclick: move |_| on_open_quick_host.call(Some(WireEndpoint::Peer { name: pname_quick.clone() })),
                                                    "+ Rule"
                                                }
                                            }
                                        }

                                        if is_open {
                                            div { class: "p-3 space-y-2.5 text-xs bg-px-canvas/40",
                                                // Direct 1-hop wires
                                                div { class: "space-y-1",
                                                    div { class: "px-label text-[11px]", "Direct rules ({direct_targets.len()})" }
                                                    if direct_targets.is_empty() {
                                                        div { class: "text-[11px] text-px-muted", "No direct rules on this peer." }
                                                    } else {
                                                        for t in direct_targets {
                                                            {
                                                                let tid = t.id.clone();
                                                                let tid_sel = tid.clone();
                                                                let from_cut = pid.clone();
                                                                let to_cut = tid.clone();
                                                                rsx! {
                                                                    div {
                                                                        key: "td-{pid}-{tid}",
                                                                        class: "flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-md bg-px-elevated border border-px-border",
                                                                        button {
                                                                            r#type: "button",
                                                                            class: "flex items-center gap-2 min-w-0 text-left cursor-pointer",
                                                                            onclick: move |_| on_select_node.call(tid_sel.clone()),
                                                                            span { class: "w-1.5 h-1.5 rounded-full bg-px-wg shrink-0" }
                                                                            span { class: "font-medium text-px-ink truncate", "{t.name}" }
                                                                            span { class: "px-tag px-sm", "{t.kind}" }
                                                                            span { class: "text-[11px] tabular-mono text-px-muted truncate hidden sm:inline", "{t.subtitle}" }
                                                                        }
                                                                        button {
                                                                            r#type: "button",
                                                                            class: "text-[11px] text-px-muted hover:text-px-crimson cursor-pointer shrink-0",
                                                                            onclick: move |_| on_unwire.call((from_cut.clone(), to_cut.clone())),
                                                                            "Remove"
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }

                                                // Shared grants
                                                div { class: "space-y-1",
                                                    div { class: "px-label text-[11px]", "Shared grants ({peer_grants.len()})" }
                                                    if peer_grants.is_empty() {
                                                        div { class: "text-[11px] text-px-muted", "No shared grants attached." }
                                                    } else {
                                                        for g in peer_grants {
                                                            {
                                                                let gid = g.id.clone();
                                                                let gid_sel = gid.clone();
                                                                let from_cut = pid.clone();
                                                                let to_cut = gid.clone();
                                                                let g_targets: Vec<_> = graph
                                                                    .edges
                                                                    .iter()
                                                                    .filter(|e| e.from == gid)
                                                                    .filter_map(|e| graph.targets.iter().find(|t| t.id == e.to))
                                                                    .collect();
                                                                rsx! {
                                                                    div {
                                                                        key: "tg-{pid}-{gid}",
                                                                        class: "rounded-md bg-px-elevated border border-px-border p-2 space-y-1.5",
                                                                        div { class: "flex items-center justify-between gap-2",
                                                                            button {
                                                                                r#type: "button",
                                                                                class: "flex items-center gap-1.5 min-w-0 text-left cursor-pointer",
                                                                                onclick: move |_| on_select_node.call(gid_sel.clone()),
                                                                                span { class: "font-semibold text-px-ink truncate", "{g.name}" }
                                                                                if g.everyone {
                                                                                    span { class: "px-tag px-sm", "everyone" }
                                                                                }
                                                                                if g.has_gui {
                                                                                    span { class: "px-tag px-sm", "GUI" }
                                                                                }
                                                                            }
                                                                            if !g.everyone {
                                                                                button {
                                                                                    r#type: "button",
                                                                                    class: "text-[11px] text-px-muted hover:text-px-crimson cursor-pointer shrink-0",
                                                                                    onclick: move |_| on_unwire.call((from_cut.clone(), to_cut.clone())),
                                                                                    "Detach"
                                                                                }
                                                                            }
                                                                        }
                                                                        if !g_targets.is_empty() {
                                                                            div { class: "flex flex-wrap gap-1.5 pl-2",
                                                                                for t in g_targets {
                                                                                    {
                                                                                        let tid_btn = t.id.clone();
                                                                                        rsx! {
                                                                                            button {
                                                                                                r#type: "button",
                                                                                                key: "tgt-{gid}-{t.id}",
                                                                                                class: "px-value px-sm hover:border-px-border-strong cursor-pointer",
                                                                                                onclick: move |_| on_select_node.call(tid_btn.clone()),
                                                                                                "{t.name}"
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
            }
        };
    }

    // Tree · By Target
    let _ = snap;
    rsx! {
        div { class: "flex-1 overflow-y-auto p-4 md:p-5 space-y-3",
            div { class: "flex items-center justify-between gap-2 flex-wrap",
                div { class: "text-xs text-px-ink-2",
                    "Tree · By Target ({graph.targets.len()} shown)"
                }
                button {
                    r#type: "button",
                    class: "px-settings-btn h-8 text-xs",
                    onclick: move |_| on_open_quick_host.call(None),
                    "+ IP / Domain"
                }
            }
            if graph.targets.is_empty() {
                div { class: "px-panel p-6 text-center text-xs text-px-muted",
                    "No destinations match the current filters."
                }
            } else {
                div { class: "space-y-2.5",
                    for t in &graph.targets {
                        {
                            let tid = t.id.clone();
                            let is_open = !collapsed.read().contains(&tid);
                            let is_sel = selected.contains(&tid);
                            let direct_peers: Vec<_> = graph
                                .edges
                                .iter()
                                .filter(|e| e.to == tid && e.from.starts_with("peer:"))
                                .filter_map(|e| graph.peers.iter().find(|p| p.id == e.from))
                                .collect();
                            let grants_here: Vec<_> = graph
                                .edges
                                .iter()
                                .filter(|e| e.to == tid && e.from.starts_with("grant:"))
                                .filter_map(|e| graph.grants.iter().find(|g| g.id == e.from))
                                .collect();
                            let id_toggle = tid.clone();
                            let id_sel = tid.clone();
                            rsx! {
                                div {
                                    key: "tt-{tid}",
                                    class: "px-panel overflow-hidden",
                                    class: if is_sel { "ring-1 ring-px-crimson" } else { "" },
                                    div { class: "flex items-center justify-between gap-2 px-3.5 py-2.5 border-b border-px-border",
                                        div { class: "flex items-center gap-2 min-w-0",
                                            button {
                                                r#type: "button",
                                                class: "px-icon-btn text-xs w-6 h-6",
                                                "aria-expanded": if is_open { "true" } else { "false" },
                                                onclick: move |_| toggle_collapsed(collapsed, id_toggle.clone()),
                                                if is_open { "▾" } else { "▸" }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "min-w-0 text-left cursor-pointer",
                                                onclick: move |_| on_select_node.call(id_sel.clone()),
                                                div { class: "flex items-center gap-1.5",
                                                    span { class: "text-xs font-semibold text-px-ink truncate", "{t.name}" }
                                                    span { class: "px-tag px-sm", "{t.kind}" }
                                                }
                                                div { class: "text-[11px] tabular-mono text-px-muted truncate", "{t.subtitle}" }
                                            }
                                        }
                                        span { class: "text-[11px] text-px-muted shrink-0",
                                            "{direct_peers.len()} direct · "
                                            {plural(grants_here.len(), "grant", "grants")}
                                        }
                                    }
                                    if is_open {
                                        div { class: "p-3 space-y-2 text-xs bg-px-canvas/40",
                                            if direct_peers.is_empty() && grants_here.is_empty() {
                                                div { class: "text-[11px] text-px-muted", "No peer currently reaches this destination." }
                                            }
                                            for p in direct_peers {
                                                {
                                                    let pid_sel = p.id.clone();
                                                    let from_cut = p.id.clone();
                                                    let to_cut = tid.clone();
                                                    rsx! {
                                                        div {
                                                            key: "ttp-{tid}-{p.id}",
                                                            class: "flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-md bg-px-elevated border border-px-border",
                                                            button {
                                                                r#type: "button",
                                                                class: "flex items-center gap-2 min-w-0 text-left cursor-pointer",
                                                                onclick: move |_| on_select_node.call(pid_sel.clone()),
                                                                span { class: "w-1.5 h-1.5 rounded-full bg-px-wg shrink-0" }
                                                                span { class: "font-medium text-px-ink truncate", "{p.name}" }
                                                                span { class: "px-tag px-sm", "direct" }
                                                            }
                                                            button {
                                                                r#type: "button",
                                                                class: "text-[11px] text-px-muted hover:text-px-crimson cursor-pointer shrink-0",
                                                                onclick: move |_| on_unwire.call((from_cut.clone(), to_cut.clone())),
                                                                "Remove"
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            for g in grants_here {
                                                {
                                                    let gid = g.id.clone();
                                                    let gid_sel = gid.clone();
                                                    let from_cut = gid.clone();
                                                    let to_cut = tid.clone();
                                                    let members: Vec<_> = graph
                                                        .edges
                                                        .iter()
                                                        .filter(|e| e.to == gid)
                                                        .filter_map(|e| graph.peers.iter().find(|p| p.id == e.from))
                                                        .collect();
                                                    rsx! {
                                                        div {
                                                            key: "ttg-{tid}-{gid}",
                                                            class: "rounded-md bg-px-elevated border border-px-border p-2 space-y-1.5",
                                                            div { class: "flex items-center justify-between gap-2",
                                                                button {
                                                                    r#type: "button",
                                                                    class: "flex items-center gap-1.5 min-w-0 text-left cursor-pointer",
                                                                    onclick: move |_| on_select_node.call(gid_sel.clone()),
                                                                    span { class: "font-semibold text-px-ink truncate", "via {g.name}" }
                                                                    span { class: "px-tag px-sm", "{members.len()} peer(s)" }
                                                                }
                                                                button {
                                                                    r#type: "button",
                                                                    class: "text-[11px] text-px-muted hover:text-px-crimson cursor-pointer shrink-0",
                                                                    onclick: move |_| on_unwire.call((from_cut.clone(), to_cut.clone())),
                                                                    "Remove rule"
                                                                }
                                                            }
                                                            if !members.is_empty() {
                                                                div { class: "flex flex-wrap gap-1.5 pl-2",
                                                                    for m in members {
                                                                        {
                                                                            let mid = m.id.clone();
                                                                            rsx! {
                                                                                button {
                                                                                    r#type: "button",
                                                                                    key: "ttm-{gid}-{m.id}",
                                                                                    class: "px-value px-sm hover:border-px-border-strong cursor-pointer",
                                                                                    onclick: move |_| on_select_node.call(mid.clone()),
                                                                                    "{m.name}"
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
}
