//! Collapsible right-hand Topology menu (`Filters` / `Layout` / `Inspect`)
//! on desktop (`>= md`), and slide-up bottom sheet on mobile (`< md`) (Step 17g-2).

use std::collections::{BTreeSet, HashSet};

use dioxus::prelude::*;

use crate::types::{
    BulkPeerMetaRequest, DashboardSnapshot, GrantRow, PeerIcons, PeerMetaDto, PeerMetaMap, PeerRow,
    SavedLayoutDto, SavedViewDto, WireEndpoint, WireTarget, PEER_COLORS,
};

use super::super::device_icons::{DEFAULT_DEVICE_ICON, DEVICE_ICONS};
use super::super::icons::IconClose;
use super::layout::{
    peer_color_var, AlignAxis, FilteredGraph, Orientation, TopologyFilter, ViewMode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    #[default]
    Filters,
    Layout,
    Inspect,
}

#[allow(clippy::too_many_arguments)]
#[component]
pub fn TopologySidebar(
    desktop_open: bool,
    mobile_open: bool,
    active_tab: SidebarTab,
    workspace_loaded: bool,
    snap: DashboardSnapshot,
    graph: FilteredGraph,
    peer_meta: PeerMetaMap,
    peer_icons: PeerIcons,
    views: Vec<SavedViewDto>,
    layouts: Vec<SavedLayoutDto>,
    active_view_name: Option<String>,
    active_layout_name: Option<String>,
    layout_dirty: bool,
    filter: TopologyFilter,
    view_mode: ViewMode,
    orientation: Orientation,
    show_tags: bool,
    show_minimap: bool,
    auto_fit_filter: bool,
    selected: HashSet<String>,
    on_close_desktop: EventHandler<()>,
    on_close_mobile: EventHandler<()>,
    on_tab: EventHandler<SidebarTab>,
    on_filter: EventHandler<TopologyFilter>,
    on_apply_view: EventHandler<SavedViewDto>,
    on_save_view: EventHandler<String>,
    on_delete_view: EventHandler<i64>,
    on_view_mode: EventHandler<(ViewMode, Orientation)>,
    on_apply_tidy: EventHandler<Orientation>,
    on_cleanup: EventHandler<()>,
    on_apply_layout: EventHandler<SavedLayoutDto>,
    on_save_layout: EventHandler<String>,
    on_delete_layout: EventHandler<i64>,
    on_toggle_show_tags: EventHandler<bool>,
    on_toggle_show_minimap: EventHandler<bool>,
    on_toggle_auto_fit: EventHandler<bool>,
    on_set_peer_icon: EventHandler<(String, Option<String>)>,
    on_patch_peer_meta: EventHandler<BulkPeerMetaRequest>,
    on_wire: EventHandler<(WireEndpoint, WireTarget)>,
    on_unwire: EventHandler<(String, String)>,
    on_copy_access: EventHandler<(String, String, bool, bool)>,
    on_promote_rules: EventHandler<(String, String, Vec<String>)>,
    on_bulk_attach_grant: EventHandler<(String, Vec<String>)>,
    on_start_canvas_wire: EventHandler<WireEndpoint>,
    on_open_quick_host: EventHandler<Option<WireEndpoint>>,
    on_focus_selection: EventHandler<Option<String>>,
    on_align: EventHandler<AlignAxis>,
    on_clear_selection: EventHandler<()>,
    on_jump_logs: EventHandler<String>,
) -> Element {
    // All hooks unconditionally at the top of the component body.
    let mut view_query = use_signal(String::new);
    let mut view_menu_open = use_signal(|| false);
    let mut layout_name_input = use_signal(String::new);
    let mut bulk_tag_input = use_signal(String::new);
    let mut bulk_grant_pick = use_signal(String::new);

    if !desktop_open && !mobile_open {
        return rsx! {};
    }

    let all_tags: Vec<String> = {
        let mut set = BTreeSet::new();
        for m in peer_meta.values() {
            for t in &m.tags {
                set.insert(t.clone());
            }
        }
        set.into_iter().collect()
    };
    let used_icons: Vec<(&'static str, &'static str)> = {
        let mut used = BTreeSet::new();
        for p in &snap.peers {
            let k = peer_icons
                .get(&p.name)
                .map(String::as_str)
                .unwrap_or(DEFAULT_DEVICE_ICON);
            used.insert(k);
        }
        DEVICE_ICONS
            .iter()
            .filter(|(k, _, _)| used.contains(*k))
            .map(|(k, label, _)| (*k, *label))
            .collect()
    };

    let q_view = view_query.read().trim().to_ascii_lowercase();
    let matching_views: Vec<SavedViewDto> = views
        .iter()
        .filter(|v| q_view.is_empty() || v.name.to_ascii_lowercase().contains(&q_view))
        .cloned()
        .collect();

    let sel_list: Vec<String> = {
        let mut v: Vec<String> = selected.iter().cloned().collect();
        v.sort();
        v
    };
    let single_sel = (sel_list.len() == 1).then(|| sel_list[0].clone());
    let selected_peers: Vec<String> = sel_list
        .iter()
        .filter_map(|id| id.strip_prefix("peer:").map(str::to_string))
        .collect();

    let make_body = |on_close: EventHandler<()>| {
        rsx! {
            // Tab header bar
            div { class: "px-3 py-2.5 border-b border-px-border flex items-center justify-between gap-2 shrink-0",
                div { class: "px-seg flex-1 grid grid-cols-3", role: "tablist", "aria-label": "Topology panel sections",
                    button {
                        r#type: "button",
                        role: "tab",
                        "aria-selected": if active_tab == SidebarTab::Filters { "true" } else { "false" },
                        class: if active_tab == SidebarTab::Filters { "px-seg-on text-xs font-semibold px-2 py-1" } else { "text-xs font-medium px-2 py-1" },
                        onclick: move |_| on_tab.call(SidebarTab::Filters),
                        "Filters"
                    }
                    button {
                        r#type: "button",
                        role: "tab",
                        "aria-selected": if active_tab == SidebarTab::Layout { "true" } else { "false" },
                        class: if active_tab == SidebarTab::Layout { "px-seg-on text-xs font-semibold px-2 py-1" } else { "text-xs font-medium px-2 py-1" },
                        onclick: move |_| on_tab.call(SidebarTab::Layout),
                        "Layout"
                    }
                    button {
                        r#type: "button",
                        role: "tab",
                        "aria-selected": if active_tab == SidebarTab::Inspect { "true" } else { "false" },
                        class: if active_tab == SidebarTab::Inspect { "px-seg-on text-xs font-semibold px-2 py-1" } else { "text-xs font-medium px-2 py-1" },
                        onclick: move |_| on_tab.call(SidebarTab::Inspect),
                        if sel_list.is_empty() {
                            "Inspect"
                        } else {
                            "Inspect ({sel_list.len()})"
                        }
                    }
                }
                button {
                    r#type: "button",
                    class: "px-icon-btn shrink-0",
                    "aria-label": "Close topology panel",
                    onclick: move |_| on_close.call(()),
                    IconClose {}
                }
            }

            div { class: "flex-1 overflow-y-auto overscroll-contain p-3.5 space-y-4 text-xs",
                match active_tab {
                    // ── FILTERS TAB ─────────────────────────────────────────
                    SidebarTab::Filters => rsx! {
                        div { class: "space-y-1.5",
                            div { class: "flex items-center justify-between",
                                span { class: "px-label", "Filter Views" }
                                if !filter.is_empty() {
                                    button {
                                        r#type: "button",
                                        class: "text-[11px] text-px-crimson hover:underline cursor-pointer",
                                        onclick: move |_| on_filter.call(TopologyFilter::default()),
                                        "Clear all"
                                    }
                                }
                            }
                            div { class: "relative",
                                div { class: "flex gap-1.5",
                                    input {
                                        r#type: "text",
                                        class: "flex-1 min-w-0 h-8 rounded-md bg-px-canvas border border-px-border px-2.5 text-xs text-px-ink placeholder:text-px-muted focus:outline-none focus:border-px-border-strong",
                                        placeholder: "Search or name a view…",
                                        role: "combobox",
                                        "aria-expanded": if *view_menu_open.read() { "true" } else { "false" },
                                        "aria-label": "Filter view name",
                                        value: "{view_query}",
                                        onfocus: move |_| view_menu_open.set(true),
                                        oninput: move |ev| {
                                            view_query.set(ev.value());
                                            view_menu_open.set(true);
                                        },
                                        onkeydown: {
                                            let matches = matching_views.clone();
                                            move |ev: KeyboardEvent| {
                                                if matches!(ev.key(), Key::Enter) {
                                                    ev.prevent_default();
                                                    let q = view_query.read().trim().to_string();
                                                    if let Some(exact) = matches.iter().find(|v| v.name.eq_ignore_ascii_case(&q)) {
                                                        on_apply_view.call(exact.clone());
                                                        view_menu_open.set(false);
                                                    } else if !q.is_empty() {
                                                        on_save_view.call(q);
                                                        view_query.set(String::new());
                                                        view_menu_open.set(false);
                                                    }
                                                } else if matches!(ev.key(), Key::Escape) {
                                                    view_menu_open.set(false);
                                                }
                                            }
                                        },
                                    }
                                    button {
                                        r#type: "button",
                                        class: "px-settings-btn h-8 px-2.5 text-xs shrink-0",
                                        disabled: view_query.read().trim().is_empty(),
                                        onclick: move |_| {
                                            let name = view_query.read().trim().to_string();
                                            if !name.is_empty() {
                                                on_save_view.call(name);
                                                view_query.set(String::new());
                                                view_menu_open.set(false);
                                            }
                                        },
                                        "Save"
                                    }
                                }
                                if *view_menu_open.read() && !matching_views.is_empty() {
                                    div { class: "mt-1 rounded-lg bg-px-elevated border border-px-border shadow-px-raised overflow-hidden divide-y divide-px-border",
                                        for v in &matching_views {
                                            {
                                                let v_apply = v.clone();
                                                let vid = v.id;
                                                let is_cur = active_view_name.as_deref() == Some(v.name.as_str());
                                                rsx! {
                                                    div {
                                                        key: "sv-{vid}",
                                                        class: "flex items-center justify-between gap-2 px-2.5 py-1.5 hover:bg-px-hover",
                                                        button {
                                                            r#type: "button",
                                                            class: "flex-1 text-left truncate cursor-pointer text-px-ink",
                                                            class: if is_cur { "font-semibold text-px-crimson" } else { "" },
                                                            onclick: move |_| {
                                                                on_apply_view.call(v_apply.clone());
                                                                view_menu_open.set(false);
                                                            },
                                                            "{v.name}"
                                                        }
                                                        button {
                                                            r#type: "button",
                                                            class: "text-px-muted hover:text-px-crimson cursor-pointer px-1",
                                                            "aria-label": "Delete view {v.name}",
                                                            onclick: move |ev: MouseEvent| {
                                                                ev.stop_propagation();
                                                                on_delete_view.call(vid);
                                                            },
                                                            "×"
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // Clients filter section
                        div { class: "space-y-2.5 pt-2 border-t border-px-border",
                            div { class: "px-label", "Clients ({graph.peers.len()}/{snap.topology.peers.len()})" }
                            input {
                                r#type: "search",
                                class: "w-full h-8 rounded-md bg-px-canvas border border-px-border px-2.5 text-xs text-px-ink placeholder:text-px-muted focus:outline-none focus:border-px-border-strong",
                                placeholder: "Filter by name, IP, or tag…",
                                "aria-label": "Search topology clients",
                                value: "{filter.search}",
                                oninput: {
                                    let f = filter.clone();
                                    move |ev| {
                                        let mut next = f.clone();
                                        next.search = ev.value();
                                        on_filter.call(next);
                                    }
                                },
                            }
                            div { class: "px-seg grid grid-cols-3",
                                for (val, label) in [("all", "All"), ("wireguard", "WG"), ("tailscale", "TS")] {
                                    {
                                        let f = filter.clone();
                                        let on = f.transport == val;
                                        rsx! {
                                            button {
                                                r#type: "button",
                                                key: "tr-{val}",
                                                class: if on { "px-seg-on text-xs font-semibold py-1" } else { "text-xs py-1" },
                                                onclick: move |_| {
                                                    let mut next = f.clone();
                                                    next.transport = val.to_string();
                                                    on_filter.call(next);
                                                },
                                                "{label}"
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "space-y-1",
                                div { class: "text-[11px] text-px-muted", "Color" }
                                div { class: "flex items-center gap-1.5 flex-wrap",
                                    for (key, label) in PEER_COLORS {
                                        {
                                            let f = filter.clone();
                                            let active = f.colors.iter().any(|c| c == key);
                                            let var = peer_color_var(key);
                                            rsx! {
                                                button {
                                                    r#type: "button",
                                                    key: "fc-{key}",
                                                    title: "{label}",
                                                    "aria-label": "Filter color {label}",
                                                    "aria-pressed": if active { "true" } else { "false" },
                                                    class: "w-6 h-6 rounded-full border flex items-center justify-center cursor-pointer transition",
                                                    class: if active { "border-px-ink scale-110" } else { "border-px-border hover:border-px-border-strong" },
                                                    onclick: move |_| {
                                                        let mut next = f.clone();
                                                        if let Some(pos) = next.colors.iter().position(|c| c == key) {
                                                            next.colors.remove(pos);
                                                        } else {
                                                            next.colors.push(key.to_string());
                                                        }
                                                        on_filter.call(next);
                                                    },
                                                    span { class: "w-3.5 h-3.5 rounded-full", style: "background: {var};" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            if !all_tags.is_empty() {
                                div { class: "space-y-1",
                                    div { class: "text-[11px] text-px-muted", "Tags" }
                                    div { class: "flex flex-wrap gap-1",
                                        for tag in &all_tags {
                                            {
                                                let f = filter.clone();
                                                let tag_s = tag.clone();
                                                let active = f.tags.contains(tag);
                                                rsx! {
                                                    button {
                                                        r#type: "button",
                                                        key: "ft-{tag}",
                                                        "aria-pressed": if active { "true" } else { "false" },
                                                        class: if active {
                                                            "px-2 py-0.5 rounded-full text-[11px] font-medium bg-px-crimson-soft border border-px-crimson-ring text-px-crimson cursor-pointer"
                                                        } else {
                                                            "px-2 py-0.5 rounded-full text-[11px] bg-px-elevated border border-px-border text-px-ink-2 hover:text-px-ink cursor-pointer"
                                                        },
                                                        onclick: move |_| {
                                                            let mut next = f.clone();
                                                            if let Some(pos) = next.tags.iter().position(|t| t == &tag_s) {
                                                                next.tags.remove(pos);
                                                            } else {
                                                                next.tags.push(tag_s.clone());
                                                            }
                                                            on_filter.call(next);
                                                        },
                                                        "#{tag}"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            if used_icons.len() > 1 {
                                div { class: "space-y-1",
                                    div { class: "text-[11px] text-px-muted", "Device type" }
                                    div { class: "flex flex-wrap gap-1",
                                        for (key, label) in &used_icons {
                                            {
                                                let key = *key;
                                                let label = *label;
                                                let f = filter.clone();
                                                let active = f.icons.iter().any(|i| i == key);
                                                rsx! {
                                                    button {
                                                        r#type: "button",
                                                        key: "fi-{key}",
                                                        "aria-pressed": if active { "true" } else { "false" },
                                                        class: if active {
                                                            "px-2 py-0.5 rounded-md text-[11px] font-medium bg-px-crimson-soft border border-px-crimson-ring text-px-crimson cursor-pointer"
                                                        } else {
                                                            "px-2 py-0.5 rounded-md text-[11px] bg-px-elevated border border-px-border text-px-ink-2 hover:text-px-ink cursor-pointer"
                                                        },
                                                        onclick: move |_| {
                                                            let mut next = f.clone();
                                                            if let Some(pos) = next.icons.iter().position(|i| i == key) {
                                                                next.icons.remove(pos);
                                                            } else {
                                                                next.icons.push(key.to_string());
                                                            }
                                                            on_filter.call(next);
                                                        },
                                                        "{label}"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // Shared Grants filter section
                        div { class: "space-y-2 pt-2 border-t border-px-border",
                            div { class: "px-label", "Shared Grants ({graph.grants.len()}/{snap.topology.grants.len()})" }
                            div { class: "px-seg grid grid-cols-3",
                                for (val, label) in [("all", "All"), ("shared", "Shared"), ("everyone", "Everyone")] {
                                    {
                                        let f = filter.clone();
                                        let on = f.grant_kind == val;
                                        rsx! {
                                            button {
                                                r#type: "button",
                                                key: "gk-{val}",
                                                class: if on { "px-seg-on text-xs font-semibold py-1" } else { "text-xs py-1" },
                                                onclick: move |_| {
                                                    let mut next = f.clone();
                                                    next.grant_kind = val.to_string();
                                                    on_filter.call(next);
                                                },
                                                "{label}"
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // Destinations filter section
                        div { class: "space-y-2 pt-2 border-t border-px-border",
                            div { class: "flex items-center justify-between",
                                span { class: "px-label", "Destinations ({graph.targets.len()}/{snap.topology.targets.len()})" }
                                button {
                                    r#type: "button",
                                    class: "text-[11px] text-px-crimson hover:underline cursor-pointer",
                                    onclick: move |_| on_open_quick_host.call(None),
                                    "+ IP / Domain"
                                }
                            }
                            div { class: "flex flex-wrap gap-1",
                                for (val, label) in [
                                    ("all", "All"),
                                    ("network", "Network"),
                                    ("service", "Service"),
                                    ("host", "Host"),
                                    ("gui", "GUI"),
                                    ("dns", "DNS"),
                                    ("internet", "Internet"),
                                ] {
                                    {
                                        let f = filter.clone();
                                        let on = f.target_kind == val;
                                        rsx! {
                                            button {
                                                r#type: "button",
                                                key: "tk-{val}",
                                                class: if on {
                                                    "px-2 py-0.5 rounded-md text-[11px] font-medium bg-px-crimson-soft border border-px-crimson-ring text-px-crimson cursor-pointer"
                                                } else {
                                                    "px-2 py-0.5 rounded-md text-[11px] bg-px-elevated border border-px-border text-px-ink-2 hover:text-px-ink cursor-pointer"
                                                },
                                                onclick: move |_| {
                                                    let mut next = f.clone();
                                                    next.target_kind = val.to_string();
                                                    on_filter.call(next);
                                                },
                                                "{label}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },

                    // ── LAYOUT TAB ──────────────────────────────────────────
                    SidebarTab::Layout => rsx! {
                        div { class: "space-y-2",
                            div { class: "px-label", "View Mode" }
                            div { class: "grid grid-cols-2 gap-1.5",
                                button {
                                    r#type: "button",
                                    class: if view_mode == ViewMode::Artboard && orientation == Orientation::Horizontal {
                                        "px-2.5 py-2 rounded-lg border border-px-crimson bg-px-crimson-soft text-px-ink font-medium text-left cursor-pointer"
                                    } else {
                                        "px-2.5 py-2 rounded-lg border border-px-border bg-px-elevated text-px-ink-2 hover:text-px-ink text-left cursor-pointer"
                                    },
                                    onclick: move |_| on_view_mode.call((ViewMode::Artboard, Orientation::Horizontal)),
                                    "→ Artboard"
                                    div { class: "text-[10.5px] text-px-muted font-normal", "Horizontal flow" }
                                }
                                button {
                                    r#type: "button",
                                    class: if view_mode == ViewMode::Artboard && orientation == Orientation::Vertical {
                                        "px-2.5 py-2 rounded-lg border border-px-crimson bg-px-crimson-soft text-px-ink font-medium text-left cursor-pointer"
                                    } else {
                                        "px-2.5 py-2 rounded-lg border border-px-border bg-px-elevated text-px-ink-2 hover:text-px-ink text-left cursor-pointer"
                                    },
                                    onclick: move |_| on_view_mode.call((ViewMode::Artboard, Orientation::Vertical)),
                                    "↓ Artboard"
                                    div { class: "text-[10.5px] text-px-muted font-normal", "Vertical flow" }
                                }
                                button {
                                    r#type: "button",
                                    class: if view_mode == ViewMode::TreeByPeer {
                                        "px-2.5 py-2 rounded-lg border border-px-crimson bg-px-crimson-soft text-px-ink font-medium text-left cursor-pointer"
                                    } else {
                                        "px-2.5 py-2 rounded-lg border border-px-border bg-px-elevated text-px-ink-2 hover:text-px-ink text-left cursor-pointer"
                                    },
                                    onclick: move |_| on_view_mode.call((ViewMode::TreeByPeer, orientation)),
                                    "Tree · By Peer"
                                    div { class: "text-[10.5px] text-px-muted font-normal", "Peer hierarchy" }
                                }
                                button {
                                    r#type: "button",
                                    class: if view_mode == ViewMode::TreeByTarget {
                                        "px-2.5 py-2 rounded-lg border border-px-crimson bg-px-crimson-soft text-px-ink font-medium text-left cursor-pointer"
                                    } else {
                                        "px-2.5 py-2 rounded-lg border border-px-border bg-px-elevated text-px-ink-2 hover:text-px-ink text-left cursor-pointer"
                                    },
                                    onclick: move |_| on_view_mode.call((ViewMode::TreeByTarget, orientation)),
                                    "Tree · By Target"
                                    div { class: "text-[10.5px] text-px-muted font-normal", "Reverse access" }
                                }
                            }
                            button {
                                r#type: "button",
                                class: "w-full px-settings-btn justify-center",
                                onclick: move |_| on_cleanup.call(()),
                                "Clean up layout"
                            }
                        }

                        div { class: "space-y-2 pt-2 border-t border-px-border",
                            div { class: "flex items-center justify-between",
                                span { class: "px-label", "Saved Layouts" }
                                if layout_dirty {
                                    span { class: "text-[11px] text-px-amber", "● modified" }
                                }
                            }
                            div { class: "flex gap-1.5",
                                input {
                                    r#type: "text",
                                    class: "flex-1 min-w-0 h-8 rounded-md bg-px-canvas border border-px-border px-2.5 text-xs text-px-ink placeholder:text-px-muted focus:outline-none focus:border-px-border-strong",
                                    placeholder: "Save current layout as…",
                                    "aria-label": "Saved layout name",
                                    value: "{layout_name_input}",
                                    oninput: move |ev| layout_name_input.set(ev.value()),
                                }
                                button {
                                    r#type: "button",
                                    class: "px-settings-btn h-8 px-2.5 text-xs shrink-0",
                                    disabled: layout_name_input.read().trim().is_empty(),
                                    onclick: move |_| {
                                        let name = layout_name_input.read().trim().to_string();
                                        if !name.is_empty() {
                                            on_save_layout.call(name);
                                            layout_name_input.set(String::new());
                                        }
                                    },
                                    "Save"
                                }
                            }
                            div { class: "space-y-1",
                                button {
                                    r#type: "button",
                                    class: "w-full flex items-center justify-between px-2.5 py-1.5 rounded-md bg-px-elevated border border-px-border hover:border-px-border-strong text-left cursor-pointer",
                                    onclick: move |_| on_apply_tidy.call(Orientation::Horizontal),
                                    span { class: "text-px-ink", "Tidy Horizontal" }
                                    span { class: "px-tag px-sm", "built-in" }
                                }
                                button {
                                    r#type: "button",
                                    class: "w-full flex items-center justify-between px-2.5 py-1.5 rounded-md bg-px-elevated border border-px-border hover:border-px-border-strong text-left cursor-pointer",
                                    onclick: move |_| on_apply_tidy.call(Orientation::Vertical),
                                    span { class: "text-px-ink", "Tidy Vertical" }
                                    span { class: "px-tag px-sm", "built-in" }
                                }
                                for l in &layouts {
                                    {
                                        let l_apply = l.clone();
                                        let lid = l.id;
                                        let is_cur = active_layout_name.as_deref() == Some(l.name.as_str());
                                        rsx! {
                                            div {
                                                key: "sl-{lid}",
                                                class: "flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-md bg-px-elevated border",
                                                class: if is_cur { "border-px-crimson" } else { "border-px-border" },
                                                button {
                                                    r#type: "button",
                                                    class: "flex-1 text-left truncate cursor-pointer text-px-ink",
                                                    onclick: move |_| on_apply_layout.call(l_apply.clone()),
                                                    "{l.name}"
                                                    span { class: "ml-1.5 text-[10.5px] text-px-muted", "({l.orientation})" }
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "text-px-muted hover:text-px-crimson cursor-pointer px-1",
                                                    "aria-label": "Delete layout {l.name}",
                                                    onclick: move |_| on_delete_layout.call(lid),
                                                    "×"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        div { class: "space-y-2 pt-2 border-t border-px-border",
                            div { class: "px-label", "Canvas Options" }
                            label { class: "flex items-center justify-between gap-2 cursor-pointer text-px-ink-2",
                                span { "Show tag pills on cards" }
                                input {
                                    r#type: "checkbox",
                                    checked: show_tags,
                                    onchange: move |ev| on_toggle_show_tags.call(ev.checked()),
                                }
                            }
                            label { class: "flex items-center justify-between gap-2 cursor-pointer text-px-ink-2",
                                span { "Show minimap" }
                                input {
                                    r#type: "checkbox",
                                    checked: show_minimap,
                                    onchange: move |ev| on_toggle_show_minimap.call(ev.checked()),
                                }
                            }
                            label { class: "flex items-center justify-between gap-2 cursor-pointer text-px-ink-2",
                                span { "Auto-fit when filtering" }
                                input {
                                    r#type: "checkbox",
                                    checked: auto_fit_filter,
                                    onchange: move |ev| on_toggle_auto_fit.call(ev.checked()),
                                }
                            }
                        }
                    },

                    // ── INSPECT TAB ─────────────────────────────────────────
                    SidebarTab::Inspect => rsx! {
                        if sel_list.is_empty() {
                            div { class: "px-well text-px-muted leading-relaxed",
                                "Click any peer, shared grant, or destination to inspect and wire access, or drag empty canvas to select multiple nodes."
                            }
                        } else if sel_list.len() > 1 {
                            div { class: "space-y-3",
                                div { class: "flex items-center justify-between",
                                    span { class: "px-label-lg", "{sel_list.len()} nodes selected" }
                                    button {
                                        r#type: "button",
                                        class: "text-[11px] text-px-muted hover:text-px-ink cursor-pointer",
                                        onclick: move |_| on_clear_selection.call(()),
                                        "Clear"
                                    }
                                }
                                div { class: "grid grid-cols-3 gap-1.5",
                                    button {
                                        r#type: "button",
                                        class: "px-settings-btn h-8 px-2 justify-center text-xs",
                                        onclick: move |_| on_align.call(AlignAxis::Row),
                                        "Align Row"
                                    }
                                    button {
                                        r#type: "button",
                                        class: "px-settings-btn h-8 px-2 justify-center text-xs",
                                        onclick: move |_| on_align.call(AlignAxis::Column),
                                        "Align Col"
                                    }
                                    button {
                                        r#type: "button",
                                        class: "px-settings-btn h-8 px-2 justify-center text-xs",
                                        onclick: move |_| on_focus_selection.call(None),
                                        "Focus"
                                    }
                                }

                                if selected_peers.len() >= 2 {
                                    div { class: "space-y-3 pt-2 border-t border-px-border",
                                        div { class: "px-label", "Bulk Client Actions ({selected_peers.len()} peers)" }
                                        div { class: "space-y-1",
                                            div { class: "text-[11px] text-px-muted", "Set accent color" }
                                            div { class: "flex items-center gap-1.5 flex-wrap",
                                                for (key, label) in PEER_COLORS {
                                                    {
                                                        let peers_c = selected_peers.clone();
                                                        let var = peer_color_var(key);
                                                        rsx! {
                                                            button {
                                                                r#type: "button",
                                                                key: "bc-{key}",
                                                                title: "Set all to {label}",
                                                                disabled: !workspace_loaded,
                                                                class: "w-6 h-6 rounded-full border border-px-border hover:border-px-ink flex items-center justify-center cursor-pointer disabled:opacity-40",
                                                                onclick: move |_| {
                                                                    on_patch_peer_meta.call(BulkPeerMetaRequest {
                                                                        peers: peers_c.clone(),
                                                                        color: Some(key.to_string()),
                                                                        clear_color: false,
                                                                        add_tags: vec![],
                                                                        remove_tags: vec![],
                                                                    })
                                                                },
                                                                span { class: "w-3.5 h-3.5 rounded-full", style: "background: {var};" }
                                                            }
                                                        }
                                                    }
                                                }
                                                button {
                                                    r#type: "button",
                                                    disabled: !workspace_loaded,
                                                    class: "px-2 py-0.5 rounded border border-px-border text-[11px] text-px-muted hover:text-px-ink cursor-pointer disabled:opacity-40",
                                                    onclick: {
                                                        let peers_c = selected_peers.clone();
                                                        move |_| {
                                                            on_patch_peer_meta.call(BulkPeerMetaRequest {
                                                                peers: peers_c.clone(),
                                                                color: None,
                                                                clear_color: true,
                                                                add_tags: vec![],
                                                                remove_tags: vec![],
                                                            })
                                                        }
                                                    },
                                                    "Clear"
                                                }
                                            }
                                        }

                                        div { class: "space-y-1",
                                            div { class: "text-[11px] text-px-muted", "Add tag to selected peers" }
                                            div { class: "flex gap-1.5",
                                                input {
                                                    r#type: "text",
                                                    class: "flex-1 min-w-0 h-8 rounded-md bg-px-canvas border border-px-border px-2 text-xs text-px-ink",
                                                    placeholder: "e.g. family",
                                                    disabled: !workspace_loaded,
                                                    value: "{bulk_tag_input}",
                                                    oninput: move |ev| bulk_tag_input.set(ev.value()),
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "px-settings-btn h-8 px-2.5 text-xs shrink-0",
                                                    disabled: !workspace_loaded || bulk_tag_input.read().trim().is_empty(),
                                                    onclick: {
                                                        let peers_t = selected_peers.clone();
                                                        move |_| {
                                                            let t = bulk_tag_input.read().trim().to_ascii_lowercase();
                                                            if !t.is_empty() {
                                                                on_patch_peer_meta.call(BulkPeerMetaRequest {
                                                                    peers: peers_t.clone(),
                                                                    color: None,
                                                                    clear_color: false,
                                                                    add_tags: vec![t],
                                                                    remove_tags: vec![],
                                                                });
                                                                bulk_tag_input.set(String::new());
                                                            }
                                                        }
                                                    },
                                                    "Tag"
                                                }
                                            }
                                        }

                                        if !snap.grants.is_empty() {
                                            div { class: "space-y-1",
                                                div { class: "text-[11px] text-px-muted", "Attach shared grant" }
                                                div { class: "flex gap-1.5",
                                                    select {
                                                        class: "flex-1 min-w-0 h-8 rounded-md bg-px-canvas border border-px-border px-2 text-xs text-px-ink",
                                                        value: "{bulk_grant_pick}",
                                                        onchange: move |ev| bulk_grant_pick.set(ev.value()),
                                                        option { value: "", "Choose grant…" }
                                                        for g in snap.grants.iter().filter(|g| !g.everyone) {
                                                            option { key: "bg-{g.name}", value: "{g.name}", "{g.name}" }
                                                        }
                                                    }
                                                    button {
                                                        r#type: "button",
                                                        class: "px-settings-btn h-8 px-2.5 text-xs shrink-0",
                                                        disabled: bulk_grant_pick.read().is_empty(),
                                                        onclick: {
                                                            let peers_g = selected_peers.clone();
                                                            move |_| {
                                                                let g = bulk_grant_pick.read().clone();
                                                                if !g.is_empty() {
                                                                    on_bulk_attach_grant.call((g, peers_g.clone()));
                                                                }
                                                            }
                                                        },
                                                        "Attach"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        } else if let Some(peer_name) = single_sel.as_deref().and_then(|id| id.strip_prefix("peer:")) {
                            if let Some(p) = snap.peers.iter().find(|p| p.name == peer_name) {
                                PeerInspector {
                                    key: "pinsp-{p.name}",
                                    peer: p.clone(),
                                    snap: snap.clone(),
                                    meta: peer_meta.get(&p.name).cloned().unwrap_or_default(),
                                    cur_icon: peer_icons.get(&p.name).cloned(),
                                    workspace_loaded,
                                    on_set_peer_icon,
                                    on_patch_peer_meta,
                                    on_wire,
                                    on_unwire,
                                    on_copy_access,
                                    on_promote_rules,
                                    on_start_canvas_wire,
                                    on_open_quick_host,
                                    on_focus_selection,
                                    on_jump_logs,
                                }
                            }
                        } else if let Some(grant_name) = single_sel.as_deref().and_then(|id| id.strip_prefix("grant:")) {
                            if let Some(g) = snap.grants.iter().find(|g| g.name == grant_name) {
                                GrantInspector {
                                    key: "ginsp-{g.name}",
                                    grant: g.clone(),
                                    snap: snap.clone(),
                                    on_wire,
                                    on_unwire,
                                    on_start_canvas_wire,
                                    on_open_quick_host,
                                    on_focus_selection,
                                }
                            }
                        } else if let Some(tid) = single_sel.as_deref().filter(|id| id.starts_with("target:")) {
                            if let Some(t) = snap.topology.targets.iter().find(|t| t.id == tid) {
                                {
                                    let direct_peers: Vec<&str> = snap
                                        .topology
                                        .edges
                                        .iter()
                                        .filter(|e| e.to == tid && e.from.starts_with("peer:"))
                                        .filter_map(|e| e.from.strip_prefix("peer:"))
                                        .collect();
                                    let grants_here: Vec<&str> = snap
                                        .topology
                                        .edges
                                        .iter()
                                        .filter(|e| e.to == tid && e.from.starts_with("grant:"))
                                        .filter_map(|e| e.from.strip_prefix("grant:"))
                                        .collect();
                                    let tid_focus = tid.to_string();
                                    rsx! {
                                        div { class: "space-y-3.5",
                                            div {
                                                div { class: "flex items-center gap-1.5",
                                                    span { class: "text-sm font-semibold text-px-ink truncate", "{t.name}" }
                                                    span { class: "px-tag px-sm", "{t.kind}" }
                                                }
                                                div { class: "text-[11px] tabular-mono text-px-muted break-all mt-0.5", "{t.subtitle}" }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "w-full px-settings-btn h-8 justify-center text-xs",
                                                onclick: move |_| on_focus_selection.call(Some(tid_focus.clone())),
                                                "Focus Who Reaches This"
                                            }
                                            div { class: "space-y-1.5 pt-2 border-t border-px-border",
                                                div { class: "px-label", "Direct Clients ({direct_peers.len()})" }
                                                if direct_peers.is_empty() {
                                                    div { class: "text-px-muted", "None." }
                                                } else {
                                                    for pn in direct_peers {
                                                        {
                                                            let pid = format!("peer:{pn}");
                                                            let tid_cut = tid.to_string();
                                                            rsx! {
                                                                div {
                                                                    key: "tdp-{pn}",
                                                                    class: "flex items-center justify-between gap-2 px-2 py-1 rounded bg-px-elevated border border-px-border",
                                                                    span { class: "text-px-ink", "{pn}" }
                                                                    button {
                                                                        r#type: "button",
                                                                        class: "text-[11px] text-px-muted hover:text-px-crimson cursor-pointer",
                                                                        onclick: move |_| on_unwire.call((pid.clone(), tid_cut.clone())),
                                                                        "Remove"
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            div { class: "space-y-1.5 pt-2 border-t border-px-border",
                                                div { class: "px-label", "Via Shared Grants ({grants_here.len()})" }
                                                if grants_here.is_empty() {
                                                    div { class: "text-px-muted", "None." }
                                                } else {
                                                    for gn in grants_here {
                                                        {
                                                            let gid = format!("grant:{gn}");
                                                            let tid_cut = tid.to_string();
                                                            rsx! {
                                                                div {
                                                                    key: "tdg-{gn}",
                                                                    class: "flex items-center justify-between gap-2 px-2 py-1 rounded bg-px-elevated border border-px-border",
                                                                    span { class: "text-px-ink", "{gn}" }
                                                                    button {
                                                                        r#type: "button",
                                                                        class: "text-[11px] text-px-muted hover:text-px-crimson cursor-pointer",
                                                                        onclick: move |_| on_unwire.call((gid.clone(), tid_cut.clone())),
                                                                        "Remove rule"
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
                    },
                }
            }
        }
    };

    rsx! {
        // Desktop docked right-hand panel (>= md)
        if desktop_open {
            aside {
                class: "hidden md:flex w-80 shrink-0 border-l border-px-border bg-px-surface flex-col h-full overflow-hidden",
                "aria-label": "Topology controls",
                {make_body(on_close_desktop)}
            }
        }

        // Mobile slide-up modal sheet (< md), controlled independently so
        // resizing never pops it open over the desktop canvas.
        if mobile_open {
            div {
                class: "md:hidden fixed inset-0 z-40 flex flex-col justify-end px-scrim-bg",
                role: "dialog",
                "aria-modal": "true",
                "aria-label": "Topology controls",
                onclick: move |_| on_close_mobile.call(()),
                aside {
                    id: "px-topo-mobile-sheet",
                    tabindex: "-1",
                    class: "px-insp-card w-full max-h-[82dvh] rounded-t-2xl bg-px-surface border-t border-px-border shadow-px-overlay flex flex-col overflow-hidden pb-safe outline-none",
                    onclick: move |ev: MouseEvent| ev.stop_propagation(),
                    div { class: "flex justify-center pt-2 pb-0.5 shrink-0",
                        span { class: "w-9 h-1 rounded-full bg-px-border-strong" }
                    }
                    {make_body(on_close_mobile)}
                }
            }
        }
    }
}

/// Keyed single-peer inspector so local form state resets whenever switching peers.
#[allow(clippy::too_many_arguments)]
#[component]
fn PeerInspector(
    peer: PeerRow,
    snap: DashboardSnapshot,
    meta: PeerMetaDto,
    cur_icon: Option<String>,
    workspace_loaded: bool,
    on_set_peer_icon: EventHandler<(String, Option<String>)>,
    on_patch_peer_meta: EventHandler<BulkPeerMetaRequest>,
    on_wire: EventHandler<(WireEndpoint, WireTarget)>,
    on_unwire: EventHandler<(String, String)>,
    on_copy_access: EventHandler<(String, String, bool, bool)>,
    on_promote_rules: EventHandler<(String, String, Vec<String>)>,
    on_start_canvas_wire: EventHandler<WireEndpoint>,
    on_open_quick_host: EventHandler<Option<WireEndpoint>>,
    on_focus_selection: EventHandler<Option<String>>,
    on_jump_logs: EventHandler<String>,
) -> Element {
    let mut picking_icon = use_signal(|| false);
    let mut new_tag_input = use_signal(String::new);
    let mut wire_target_pick = use_signal(String::new);
    let mut attach_grant_pick = use_signal(String::new);
    let mut copy_from_peer = use_signal(String::new);
    let mut copy_grants_chk = use_signal(|| true);
    let mut copy_rules_chk = use_signal(|| true);
    let mut promote_grant_name = use_signal(String::new);
    let mut promote_also_attach = use_signal(BTreeSet::<String>::new);

    let pname = peer.name.clone();
    let chosen_icon = cur_icon
        .clone()
        .unwrap_or_else(|| DEFAULT_DEVICE_ICON.to_string());
    let badge_txt = if peer.transport == "tailscale" {
        "TS"
    } else {
        "WG"
    };
    let target_options = build_wire_target_options(&snap);
    let unattached_grants: Vec<String> = snap
        .grants
        .iter()
        .filter(|g| !g.everyone && !peer.grants.contains(&g.name))
        .map(|g| g.name.clone())
        .collect();
    let other_peers: Vec<String> = snap
        .peers
        .iter()
        .filter(|op| op.name != peer.name)
        .map(|op| op.name.clone())
        .collect();

    rsx! {
        div { class: "space-y-3.5",
            div { class: "flex items-start gap-2.5",
                button {
                    r#type: "button",
                    class: "px-device-btn",
                    "aria-label": "Change {peer.name} device icon",
                    "aria-expanded": if *picking_icon.read() { "true" } else { "false" },
                    onclick: move |_| {
                        let cur = *picking_icon.peek();
                        picking_icon.set(!cur);
                    },
                    super::super::components::DeviceIcon { icon: cur_icon.clone() }
                }
                div { class: "min-w-0 flex-1",
                    div { class: "flex items-center gap-1.5",
                        span { class: "text-sm font-semibold text-px-ink truncate", "{peer.name}" }
                        span { class: "px-tag px-sm", "{badge_txt}" }
                    }
                    div { class: "text-[11px] tabular-mono text-px-muted truncate", "{peer.identity}" }
                }
            }

            if *picking_icon.read() {
                div { class: "px-device-grid", role: "group", "aria-label": "Device icon",
                    for (key, label, svg) in DEVICE_ICONS {
                        {
                            let pn = pname.clone();
                            rsx! {
                                button {
                                    r#type: "button",
                                    key: "di-{key}",
                                    class: if chosen_icon == key { "px-device-opt px-device-opt-on" } else { "px-device-opt" },
                                    onclick: move |_| {
                                        picking_icon.set(false);
                                        on_set_peer_icon.call((pn.clone(), Some(key.to_string())));
                                    },
                                    span { class: "px-device-art", aria_hidden: "true", dangerous_inner_html: svg }
                                    span { "{label}" }
                                }
                            }
                        }
                    }
                }
            }

            div { class: "grid grid-cols-2 gap-1.5",
                button {
                    r#type: "button",
                    class: "px-settings-btn h-8 px-2 justify-center text-xs",
                    onclick: {
                        let pn = pname.clone();
                        move |_| on_start_canvas_wire.call(WireEndpoint::Peer { name: pn.clone() })
                    },
                    "+ Wire on canvas"
                }
                button {
                    r#type: "button",
                    class: "px-settings-btn h-8 px-2 justify-center text-xs",
                    onclick: {
                        let pn = pname.clone();
                        move |_| on_open_quick_host.call(Some(WireEndpoint::Peer { name: pn.clone() }))
                    },
                    "+ IP / Domain"
                }
                button {
                    r#type: "button",
                    class: "px-settings-btn h-8 px-2 justify-center text-xs",
                    onclick: {
                        let pid = format!("peer:{pname}");
                        move |_| on_focus_selection.call(Some(pid.clone()))
                    },
                    "Focus"
                }
                button {
                    r#type: "button",
                    class: "px-settings-btn h-8 px-2 justify-center text-xs",
                    onclick: {
                        let pn = pname.clone();
                        move |_| on_jump_logs.call(pn.clone())
                    },
                    "Activity logs"
                }
            }

            // Appearance & Tags (atomic field-level patches)
            div { class: "space-y-2 pt-2 border-t border-px-border",
                div { class: "px-label", "Appearance & Tags" }
                div { class: "flex items-center gap-1.5 flex-wrap",
                    for (key, label) in PEER_COLORS {
                        {
                            let pn = pname.clone();
                            let active = meta.color.as_deref() == Some(key);
                            let var = peer_color_var(key);
                            rsx! {
                                button {
                                    r#type: "button",
                                    key: "pc-{key}",
                                    title: "{label}",
                                    disabled: !workspace_loaded,
                                    "aria-label": "Set peer color {label}",
                                    "aria-pressed": if active { "true" } else { "false" },
                                    class: "w-6 h-6 rounded-full border flex items-center justify-center cursor-pointer transition disabled:opacity-40",
                                    class: if active { "border-px-ink scale-110" } else { "border-px-border hover:border-px-border-strong" },
                                    onclick: move |_| {
                                        on_patch_peer_meta.call(BulkPeerMetaRequest {
                                            peers: vec![pn.clone()],
                                            color: (!active).then(|| key.to_string()),
                                            clear_color: active,
                                            add_tags: vec![],
                                            remove_tags: vec![],
                                        });
                                    },
                                    span { class: "w-3.5 h-3.5 rounded-full", style: "background: {var};" }
                                }
                            }
                        }
                    }
                }

                if !meta.tags.is_empty() {
                    div { class: "flex flex-wrap gap-1",
                        for tag in &meta.tags {
                            {
                                let pn = pname.clone();
                                let tag_rem = tag.clone();
                                rsx! {
                                    span {
                                        key: "pt-{tag}",
                                        class: "inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-px-elevated border border-px-border text-[11px] text-px-ink-2",
                                        "#{tag}"
                                        button {
                                            r#type: "button",
                                            disabled: !workspace_loaded,
                                            class: "text-px-muted hover:text-px-crimson cursor-pointer disabled:opacity-40",
                                            "aria-label": "Remove tag {tag}",
                                            onclick: move |_| {
                                                on_patch_peer_meta.call(BulkPeerMetaRequest {
                                                    peers: vec![pn.clone()],
                                                    color: None,
                                                    clear_color: false,
                                                    add_tags: vec![],
                                                    remove_tags: vec![tag_rem.clone()],
                                                });
                                            },
                                            "×"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "flex gap-1.5",
                    input {
                        r#type: "text",
                        disabled: !workspace_loaded,
                        class: "flex-1 min-w-0 h-7 rounded-md bg-px-canvas border border-px-border px-2 text-xs text-px-ink placeholder:text-px-muted disabled:opacity-40",
                        placeholder: "Add tag (lowercase)…",
                        "aria-label": "Add peer tag",
                        value: "{new_tag_input}",
                        oninput: move |ev| new_tag_input.set(ev.value()),
                    }
                    button {
                        r#type: "button",
                        class: "px-settings-btn h-7 px-2 text-xs shrink-0",
                        disabled: !workspace_loaded || new_tag_input.read().trim().is_empty(),
                        onclick: {
                            let pn = pname.clone();
                            move |_| {
                                let t = new_tag_input.read().trim().to_ascii_lowercase();
                                if !t.is_empty() {
                                    on_patch_peer_meta.call(BulkPeerMetaRequest {
                                        peers: vec![pn.clone()],
                                        color: None,
                                        clear_color: false,
                                        add_tags: vec![t],
                                        remove_tags: vec![],
                                    });
                                    new_tag_input.set(String::new());
                                }
                            }
                        },
                        "Add"
                    }
                }
            }

            // Direct rules (using canonical target IDs from the snapshot)
            div { class: "space-y-2 pt-2 border-t border-px-border",
                div { class: "px-label", "Add Direct Rule" }
                div { class: "flex gap-1.5",
                    select {
                        class: "flex-1 min-w-0 h-8 rounded-md bg-px-canvas border border-px-border px-2 text-xs text-px-ink",
                        "aria-label": "Choose direct target to wire",
                        value: "{wire_target_pick}",
                        onchange: move |ev| wire_target_pick.set(ev.value()),
                        option { value: "", "Choose destination…" }
                        for (val, label) in &target_options {
                            option { key: "wt-{val}", value: "{val}", "{label}" }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "px-settings-btn h-8 px-2.5 text-xs shrink-0",
                        disabled: wire_target_pick.read().is_empty(),
                        onclick: {
                            let pn = pname.clone();
                            move |_| {
                                let picked = wire_target_pick.read().clone();
                                if let Some(target) = parse_target_option(&picked) {
                                    on_wire.call((WireEndpoint::Peer { name: pn.clone() }, target));
                                    wire_target_pick.set(String::new());
                                }
                            }
                        },
                        "Wire"
                    }
                }
                if !peer.direct_rules.is_empty() {
                    div { class: "space-y-1",
                        for (r, tid) in peer.direct_rules.iter().zip(peer.direct_rule_targets.iter()) {
                            {
                                let pid = format!("peer:{pname}");
                                let tid_cut = tid.clone();
                                rsx! {
                                    div {
                                        key: "dr-{tid}-{r}",
                                        class: "flex items-center justify-between gap-2 px-2 py-1 rounded bg-px-canvas border border-px-border",
                                        span { class: "tabular-mono truncate text-px-ink", "{r}" }
                                        button {
                                            r#type: "button",
                                            class: "text-[11px] text-px-muted hover:text-px-crimson cursor-pointer shrink-0",
                                            onclick: move |_| on_unwire.call((pid.clone(), tid_cut.clone())),
                                            "Remove"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Shared grants
            div { class: "space-y-2 pt-2 border-t border-px-border",
                div { class: "px-label", "Shared Grants ({peer.grants.len()})" }
                if !unattached_grants.is_empty() {
                    div { class: "flex gap-1.5",
                        select {
                            class: "flex-1 min-w-0 h-8 rounded-md bg-px-canvas border border-px-border px-2 text-xs text-px-ink",
                            "aria-label": "Attach shared grant to peer",
                            value: "{attach_grant_pick}",
                            onchange: move |ev| attach_grant_pick.set(ev.value()),
                            option { value: "", "Attach shared grant…" }
                            for gname in &unattached_grants {
                                option { key: "ag-{gname}", value: "{gname}", "{gname}" }
                            }
                        }
                        button {
                            r#type: "button",
                            class: "px-settings-btn h-8 px-2.5 text-xs shrink-0",
                            disabled: attach_grant_pick.read().is_empty(),
                            onclick: {
                                let pn = pname.clone();
                                move |_| {
                                    let g = attach_grant_pick.read().clone();
                                    if !g.is_empty() {
                                        on_wire.call((
                                            WireEndpoint::Peer { name: pn.clone() },
                                            WireTarget::Grant { name: g },
                                        ));
                                        attach_grant_pick.set(String::new());
                                    }
                                }
                            },
                            "Attach"
                        }
                    }
                }
                if !peer.grants.is_empty() {
                    div { class: "space-y-1",
                        for gname in &peer.grants {
                            {
                                let is_everyone = peer.everyone_grants.contains(gname);
                                let pid = format!("peer:{pname}");
                                let gid = format!("grant:{gname}");
                                rsx! {
                                    div {
                                        key: "pg-{gname}",
                                        class: "flex items-center justify-between gap-2 px-2 py-1 rounded bg-px-elevated border border-px-border",
                                        span { class: "font-medium text-px-ink truncate", "{gname}" }
                                        if is_everyone {
                                            span { class: "px-tag px-sm", "everyone" }
                                        } else {
                                            button {
                                                r#type: "button",
                                                class: "text-[11px] text-px-muted hover:text-px-crimson cursor-pointer shrink-0",
                                                onclick: move |_| on_unwire.call((pid.clone(), gid.clone())),
                                                "Detach"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Copy access from another peer
            if !other_peers.is_empty() {
                div { class: "space-y-1.5 pt-2 border-t border-px-border",
                    div { class: "px-label", "Copy Access From…" }
                    div { class: "flex gap-1.5",
                        select {
                            class: "flex-1 min-w-0 h-8 rounded-md bg-px-canvas border border-px-border px-2 text-xs text-px-ink",
                            "aria-label": "Source peer to copy access from",
                            value: "{copy_from_peer}",
                            onchange: move |ev| copy_from_peer.set(ev.value()),
                            option { value: "", "Choose peer…" }
                            for op in &other_peers {
                                option { key: "cp-{op}", value: "{op}", "{op}" }
                            }
                        }
                        button {
                            r#type: "button",
                            class: "px-settings-btn h-8 px-2.5 text-xs shrink-0",
                            disabled: copy_from_peer.read().is_empty() || (!*copy_grants_chk.read() && !*copy_rules_chk.read()),
                            onclick: {
                                let to_p = pname.clone();
                                move |_| {
                                    let from_p = copy_from_peer.read().clone();
                                    if !from_p.is_empty() {
                                        on_copy_access.call((
                                            from_p,
                                            to_p.clone(),
                                            *copy_grants_chk.read(),
                                            *copy_rules_chk.read(),
                                        ));
                                    }
                                }
                            },
                            "Copy"
                        }
                    }
                    div { class: "flex items-center gap-3 text-[11px] text-px-ink-2",
                        label { class: "flex items-center gap-1 cursor-pointer",
                            input {
                                r#type: "checkbox",
                                checked: *copy_grants_chk.read(),
                                onchange: move |ev| copy_grants_chk.set(ev.checked()),
                            }
                            "Grants"
                        }
                        label { class: "flex items-center gap-1 cursor-pointer",
                            input {
                                r#type: "checkbox",
                                checked: *copy_rules_chk.read(),
                                onchange: move |ev| copy_rules_chk.set(ev.checked()),
                            }
                            "Direct rules"
                        }
                    }
                }
            }

            // Promote direct rules -> shared grant
            if !peer.direct_rules.is_empty() {
                div { class: "space-y-1.5 pt-2 border-t border-px-border",
                    div { class: "px-label", "Promote Direct Rules → Shared Grant" }
                    div { class: "flex gap-1.5",
                        input {
                            r#type: "text",
                            class: "flex-1 min-w-0 h-8 rounded-md bg-px-canvas border border-px-border px-2 text-xs text-px-ink placeholder:text-px-muted",
                            placeholder: "New grant name…",
                            "aria-label": "New shared grant name",
                            value: "{promote_grant_name}",
                            oninput: move |ev| promote_grant_name.set(ev.value()),
                        }
                        button {
                            r#type: "button",
                            class: "px-settings-btn h-8 px-2.5 text-xs shrink-0",
                            disabled: promote_grant_name.read().trim().is_empty(),
                            onclick: {
                                let pn = pname.clone();
                                let live_others = other_peers.clone();
                                move |_| {
                                    let gname = promote_grant_name.read().trim().to_string();
                                    if !gname.is_empty() {
                                        let extra: Vec<String> = promote_also_attach
                                            .read()
                                            .iter()
                                            .filter(|p| live_others.contains(p))
                                            .cloned()
                                            .collect();
                                        on_promote_rules.call((pn.clone(), gname, extra));
                                        promote_grant_name.set(String::new());
                                        promote_also_attach.write().clear();
                                    }
                                }
                            },
                            "Promote"
                        }
                    }
                    if !other_peers.is_empty() {
                        div { class: "space-y-1",
                            div { class: "text-[11px] text-px-muted", "Also attach to:" }
                            div { class: "flex flex-wrap gap-1.5",
                                for op in &other_peers {
                                    {
                                        let op_s = op.clone();
                                        let checked = promote_also_attach.read().contains(op);
                                        rsx! {
                                            label {
                                                key: "pa-{op}",
                                                class: "inline-flex items-center gap-1 text-[11px] text-px-ink-2 cursor-pointer",
                                                input {
                                                    r#type: "checkbox",
                                                    checked: checked,
                                                    onchange: move |ev| {
                                                        let mut set = promote_also_attach.write();
                                                        if ev.checked() {
                                                            set.insert(op_s.clone());
                                                        } else {
                                                            set.remove(&op_s);
                                                        }
                                                    },
                                                }
                                                "{op}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Provenance ("What can this peer reach?")
            div { class: "space-y-1.5 pt-2 border-t border-px-border",
                div { class: "px-label", "What can this peer reach?" }
                if peer.reaches.is_empty() {
                    div { class: "px-well text-px-muted", "Nothing granted (default deny)." }
                } else {
                    for r in &peer.reaches {
                        div { class: "px-well space-y-0.5",
                            div { class: "flex items-center justify-between gap-1",
                                span { class: "font-medium text-px-ink truncate", "{r.label}" }
                                span { class: "px-tag px-sm lowercase shrink-0", "{r.mode}" }
                            }
                            div { class: "tabular-mono text-px-ink-2 break-all text-[11px]", "{r.target} · {r.ports}" }
                            if !r.sources.is_empty() {
                                div { class: "flex flex-wrap gap-1 pt-0.5",
                                    for src in &r.sources {
                                        span { class: "text-[10px] px-1.5 py-0.5 rounded bg-px-surface border border-px-border text-px-muted", "{src}" }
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

/// Keyed single-grant inspector so form state resets cleanly when switching grants.
#[component]
fn GrantInspector(
    grant: GrantRow,
    snap: DashboardSnapshot,
    on_wire: EventHandler<(WireEndpoint, WireTarget)>,
    on_unwire: EventHandler<(String, String)>,
    on_start_canvas_wire: EventHandler<WireEndpoint>,
    on_open_quick_host: EventHandler<Option<WireEndpoint>>,
    on_focus_selection: EventHandler<Option<String>>,
) -> Element {
    let mut wire_target_pick = use_signal(String::new);
    let gname = grant.name.clone();
    let target_options = build_wire_target_options(&snap);

    rsx! {
        div { class: "space-y-3.5",
            div { class: "space-y-1",
                div { class: "flex items-center gap-1.5",
                    span { class: "text-sm font-semibold text-px-ink truncate", "{grant.name}" }
                    if grant.everyone {
                        span { class: "px-tag px-sm", "everyone" }
                    }
                    if grant.has_gui {
                        span { class: "px-tag px-sm", "GUI" }
                    }
                }
                if grant.peers.len() > 1 || grant.everyone {
                    div { class: "p-2 rounded-md bg-px-amber-soft border border-px-border text-[11px] text-px-ink",
                        "Shared grant · edits affect {grant.peers.len()} client(s): "
                        span { class: "tabular-mono", "{grant.peers.join(\", \")}" }
                    }
                }
            }

            div { class: "grid grid-cols-2 gap-1.5",
                button {
                    r#type: "button",
                    class: "px-settings-btn h-8 px-2 justify-center text-xs",
                    onclick: {
                        let gn = gname.clone();
                        move |_| on_start_canvas_wire.call(WireEndpoint::Grant { name: gn.clone() })
                    },
                    "+ Wire Shared"
                }
                button {
                    r#type: "button",
                    class: "px-settings-btn h-8 px-2 justify-center text-xs",
                    onclick: {
                        let gn = gname.clone();
                        move |_| on_open_quick_host.call(Some(WireEndpoint::Grant { name: gn.clone() }))
                    },
                    "+ IP / Domain"
                }
                button {
                    r#type: "button",
                    class: "col-span-2 px-settings-btn h-8 px-2 justify-center text-xs",
                    onclick: {
                        let gid = format!("grant:{gname}");
                        move |_| on_focus_selection.call(Some(gid.clone()))
                    },
                    "Focus Subgraph"
                }
            }

            div { class: "space-y-2 pt-2 border-t border-px-border",
                div { class: "px-label", "Rules ({grant.rules.len()})" }
                div { class: "flex gap-1.5",
                    select {
                        class: "flex-1 min-w-0 h-8 rounded-md bg-px-canvas border border-px-border px-2 text-xs text-px-ink",
                        value: "{wire_target_pick}",
                        onchange: move |ev| wire_target_pick.set(ev.value()),
                        option { value: "", "Add destination rule…" }
                        for (val, label) in &target_options {
                            option { key: "gwt-{val}", value: "{val}", "{label}" }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "px-settings-btn h-8 px-2.5 text-xs shrink-0",
                        disabled: wire_target_pick.read().is_empty(),
                        onclick: {
                            let gn = gname.clone();
                            move |_| {
                                let picked = wire_target_pick.read().clone();
                                if let Some(target) = parse_target_option(&picked) {
                                    on_wire.call((WireEndpoint::Grant { name: gn.clone() }, target));
                                    wire_target_pick.set(String::new());
                                }
                            }
                        },
                        "Add"
                    }
                }
                for (r, tid) in grant.rules.iter().zip(grant.rule_targets.iter()) {
                    {
                        let gid = format!("grant:{gname}");
                        let tid_cut = tid.clone();
                        rsx! {
                            div {
                                key: "gr-{tid}-{r}",
                                class: "flex items-center justify-between gap-2 px-2 py-1 rounded bg-px-canvas border border-px-border",
                                span { class: "tabular-mono truncate text-px-ink", "{r}" }
                                button {
                                    r#type: "button",
                                    class: "text-[11px] text-px-muted hover:text-px-crimson cursor-pointer shrink-0",
                                    onclick: move |_| on_unwire.call((gid.clone(), tid_cut.clone())),
                                    "Remove"
                                }
                            }
                        }
                    }
                }
            }

            div { class: "space-y-1.5 pt-2 border-t border-px-border",
                div { class: "px-label", "Holders ({grant.peers.len()})" }
                if grant.peers.is_empty() {
                    div { class: "text-px-muted", "No peer attached." }
                } else {
                    for pname in &grant.peers {
                        {
                            let pid = format!("peer:{pname}");
                            let gid = format!("grant:{gname}");
                            rsx! {
                                div {
                                    key: "gh-{pname}",
                                    class: "flex items-center justify-between gap-2 px-2 py-1 rounded bg-px-elevated border border-px-border",
                                    span { class: "text-px-ink", "{pname}" }
                                    if !grant.everyone {
                                        button {
                                            r#type: "button",
                                            class: "text-[11px] text-px-muted hover:text-px-crimson cursor-pointer",
                                            onclick: move |_| on_unwire.call((pid.clone(), gid.clone())),
                                            "Detach"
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

fn build_wire_target_options(snap: &DashboardSnapshot) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for n in &snap.networks {
        out.push((
            format!("network:{}", n.name),
            format!("Network: {} ({})", n.name, n.subnet),
        ));
    }
    for s in &snap.services {
        out.push((
            format!("service:{}", s.name),
            format!("Service: {}", s.name),
        ));
    }
    out.push(("all_networks".into(), "All configured networks".into()));
    out.push(("internet".into(), "Internet (public WAN)".into()));
    out.push(("public_dns".into(), "Public DNS".into()));
    out.push(("gui".into(), "Parallax GUI".into()));
    out
}

fn parse_target_option(val: &str) -> Option<WireTarget> {
    if let Some(name) = val.strip_prefix("network:") {
        Some(WireTarget::Network {
            name: name.to_string(),
        })
    } else if let Some(name) = val.strip_prefix("service:") {
        Some(WireTarget::Service {
            name: name.to_string(),
        })
    } else {
        match val {
            "all_networks" => Some(WireTarget::AllNetworks),
            "internet" => Some(WireTarget::Internet),
            "public_dns" => Some(WireTarget::PublicDns),
            "gui" => Some(WireTarget::Gui),
            _ => None,
        }
    }
}
