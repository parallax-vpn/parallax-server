# ADR 0020: Direct peer rules and topology workspace storage

Status: accepted (step 17g-1).

## Context

[ADR 0010](0010-named-grants.md) replaced templates with named grants so peers
could compose reusable bundles of rules without encoding access in addresses.
That works well for shared roles (`personal`, `family`), but the simplest case
— letting one peer reach a single host, IP, or service — still forced the
operator to create a single-use grant just for that peer. Earlier GUI drafts
worked around this by reserving a synthetic `direct:<peer>` naming convention,
which leaked fake grants into `parallax.toml`, the CLI, and the topology view.

At the same time, the interactive topology workspace needs per-peer styling
(accent color and tags alongside the device icons from migration `0011`) as
well as saved filter views and saved node layouts. None of that presentation
state affects packet forwarding, DNS, the proxy, or Headscale policy.

## Decision

### 1. First-class `Peer.rules`

`Peer` gains an optional `rules: Vec<Rule>` field (`#[serde(default,
skip_serializing_if = "Vec::is_empty")]`), accepting the exact same `Rule`
variants and validation checks as `Grant.rules`:

- A peer's effective access is the union of every `everyone` grant, its
  attached `peer.grants`, and its direct `peer.rules`. Access remains
  union-only (no deny rules).
- Named `[[grant]]` entries are for reusable shared bundles (and `everyone`
  grants). Synthetic `direct:<peer>` grants are removed.
- Peers with empty `rules` serialize identically to before (`rules` is omitted
  from `parallax.toml`), keeping existing configurations and golden tests
  unchanged.
- Direct rules live in `peer_rules` and `peer_rule_ports` (migration `0012`),
  mirroring `grant_rules` and `grant_rule_ports`.

### 2. Tier deduplication by effective rule set

`parallax_core::tier::tiers` preserves ADR 0010 grant-combination grouping for
peers without direct rules (keeping distinct named grants separate even if they
currently carry identical rules, so existing grant-only configurations keep
identical labels and numbering), while grouping peers that have direct
`peer.rules` by their canonical effective rule set (normalizing rule and
port-range order):

- Peers with identical copied direct rules share one tier — one firewall chain
  and verdict-map target, one DNS route entry, one proxy entry, and one
  Headscale policy entry.
- Peers with no shared grants and no `everyone` grants still form a tier when
  `peer.rules` is non-empty; peers with neither grants nor direct rules stay in
  no tier and reach nothing.
- Pure-grant tiers keep their existing ordering, labels (`personal`,
  `family+photos`), and context strings. Tiers involving direct rules receive
  deterministic, unique labels (`family+direct(dad-phone)`,
  `direct(laptop,travel-router)`).
- Per-grant nginx snippets (`nginx/snippets/parallax-<grant>.conf`) check
  `grant.everyone || peer.grants.contains(&grant.name)` directly rather than
  assuming every peer in a tier holds that named grant.

### 3. CLI and GUI operations

Pure mutations in `parallax_core::grants` back both the CLI and the upcoming
interactive topology UI:

- `parallax peer rules <peer> add|remove|set <rule>...`
- `parallax peer copy-access <from> <to> [--grants-only | --rules-only]`
- `parallax peer promote <peer> --grant <name> [--attach <peer,...>]`
- `parallax peer show` and `parallax_core::gui::peer_access` report direct
  rules and per-reach provenance (`direct`, `via <grant>`, `via everyone:
  <grant>`).
- `parallax_core::gui::topology` emits 1-hop `EdgeKind::Direct` edges straight
  from `peer:<name>` to `target:<id>` and deduplicates inline `Rule::Host`
  targets across grants and peers.

### 4. Presentation-only workspace storage

Following migration `0011`'s `gui_peer_icons`, peer accent colors
(`gui_peer_meta`), peer tags (`gui_peer_tags`), saved topology filter views
(`gui_topology_views`), and saved node layouts (`gui_topology_layouts`) live in
GUI-only tables in `parallax.db` (migration `0012`), accessed through
`parallax_store::gui_workspace::GuiWorkspaceStore`:

- They never appear in `parallax.toml` and never trigger firewall, DNS, proxy,
  or Headscale applies.
- Peer metadata cascades on peer removal (`ON DELETE CASCADE`).
- All workspace tables travel automatically in encrypted backups and restores.

## Consequences

- Operators can wire a single peer directly to a host, service, network, or
  the GUI without creating throwaway grants, and later promote those rules into
  a shared grant with one command when a second device needs the same access.
- Existing configs, CLI flags, and golden artifacts remain unchanged when
  `peer.rules` is empty.
- Re-running `parallax config export` preserves all policy (`grants` and
  `peer.rules`) while keeping GUI styling and layout state cleanly separated in
  the database.
