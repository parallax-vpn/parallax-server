//! Tiers: grant-only peers with the same effective grants (their own plus every
//! `everyone` grant) form one tier (preserving ADR 0010 labels and numbering),
//! while peers with direct `peer.rules` (ADR 0020) are grouped by their
//! canonical effective rule set. Every generator works per tier, not per peer:
//! one firewall chain, one DNS and one proxy entry, built from the union of
//! its rules, so a hundred peers with the same access cost what one does.
//!
//! Tiers come from the configuration alone (every peer, enabled or not), so
//! they and their numbering don't change when a peer expires. Which
//! addresses are members is the generators' business: active peers only.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{ranges, Config, Grant, Peer, PortRange, PortSpec, Rule};

/// Canonical sorted, merged `(proto, first, last)` representation of port ranges.
pub(crate) fn canonical_port_ranges(ports: &[PortRange]) -> Vec<(&'static str, u16, u16)> {
    let mut sorted: Vec<(&'static str, u16, u16)> = ports
        .iter()
        .map(|r| (r.proto.as_str(), r.first, r.last))
        .collect();
    sorted.sort_unstable();
    let mut merged: Vec<(&'static str, u16, u16)> = Vec::new();
    for (proto, first, last) in sorted {
        match merged.last_mut() {
            Some(prev) if prev.0 == proto && u32::from(first) <= u32::from(prev.2) + 1 => {
                prev.2 = prev.2.max(last);
            }
            _ => merged.push((proto, first, last)),
        }
    }
    merged
}

/// Canonical sorted, merged `(proto, first, last)` representation of port specs.
pub(crate) fn canonical_ports(ports: &[PortSpec]) -> Vec<(&'static str, u16, u16)> {
    canonical_port_ranges(&ranges(ports))
}

/// Canonical form of a [`Rule`] for deduplicating and grouping peers by their
/// effective rule set (independent of rule or port listing order).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CanonicalRule {
    AllNetworks,
    Network(String),
    Host {
        host: String,
        /// Sorted, merged `(proto, first, last)` ranges; empty means all ports.
        ports: Vec<(&'static str, u16, u16)>,
    },
    Service(String),
    Internet,
    PublicDns,
    Gui,
}

pub(crate) fn canonical_rule(rule: &Rule) -> CanonicalRule {
    match rule {
        Rule::AllNetworks => CanonicalRule::AllNetworks,
        Rule::Network { name } => CanonicalRule::Network(name.clone()),
        Rule::Host { host, ports } => CanonicalRule::Host {
            host: host.to_string(),
            ports: canonical_ports(ports),
        },
        Rule::Service { name } => CanonicalRule::Service(name.clone()),
        Rule::Internet => CanonicalRule::Internet,
        Rule::PublicDns => CanonicalRule::PublicDns,
        Rule::Gui => CanonicalRule::Gui,
    }
}

/// One effective access tier in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tier<'a> {
    /// Position among the tiers: names its firewall chain and sets.
    pub index: usize,
    /// Shared and `everyone` grants held by peers in this tier, in configuration order.
    pub grants: Vec<&'a Grant>,
    /// The union of their rules (from grants and direct peer rules), each once.
    pub rules: Vec<&'a Rule>,
    /// Its peers, in configuration order, enabled or not.
    pub peers: Vec<&'a Peer>,
}

impl Tier<'_> {
    /// Human-readable, unique tier label for comments and logs:
    /// - pure grant tiers: grant names joined by `+` (`family+photos`);
    /// - tiers with direct peer rules: `family+direct(dad-phone)`,
    ///   `direct(laptop,travel-router)`, or `direct(dev1,dev2 +3)` when more
    ///   than two peers share the direct tier so firewall comments stay short.
    ///
    /// Grant and peer names hold no `+`, `(`, `)`, or `,`, and each peer
    /// belongs to at most one tier, so even the shortened label is unique
    /// across tiers.
    pub fn label(&self) -> String {
        let grants = self
            .grants
            .iter()
            .map(|g| g.name.as_str())
            .collect::<Vec<_>>()
            .join("+");
        let direct: Vec<&str> = self
            .peers
            .iter()
            .filter(|p| !p.rules.is_empty())
            .map(|p| p.name.as_str())
            .collect();
        let format_direct = |names: &[&str]| match names {
            [] => String::new(),
            [a] => format!("direct({a})"),
            [a, b] => format!("direct({a},{b})"),
            [a, b, rest @ ..] => format!("direct({a},{b} +{})", rest.len()),
        };
        match (grants.is_empty(), direct.is_empty()) {
            (false, true) => grants,
            (false, false) => format!("{grants}+{}", format_direct(&direct)),
            (true, false) => format_direct(&direct),
            (true, true) => {
                let all: Vec<&str> = self.peers.iter().map(|p| p.name.as_str()).collect();
                format_direct(&all)
            }
        }
    }

    /// 16 hex digits naming the tier by its full grants and direct peer list
    /// (not truncated), so the firewall can tell its sets apart while it builds
    /// the rules. It then renames each set after its members and rules (#35).
    pub fn key(&self) -> String {
        let grants = self
            .grants
            .iter()
            .map(|g| g.name.as_str())
            .collect::<Vec<_>>()
            .join("+");
        let direct: Vec<&str> = self
            .peers
            .iter()
            .filter(|p| !p.rules.is_empty())
            .map(|p| p.name.as_str())
            .collect();
        let full = match (grants.is_empty(), direct.is_empty()) {
            (false, true) => grants,
            (false, false) => format!("{grants}+direct({})", direct.join(",")),
            (true, false) => format!("direct({})", direct.join(",")),
            (true, true) => self
                .peers
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(","),
        };
        fnv64(&full)
    }

    pub fn has(&self, rule: &Rule) -> bool {
        self.rules.contains(&rule)
    }

    /// Reaches every configured network and the internet: the owner's own
    /// devices. The home's public IP is no different from any public
    /// address for these, so its limits ([`crate::names::public_ip_refusal`])
    /// and the hairpin drop don't apply.
    pub fn reaches_everything(&self) -> bool {
        self.has(&Rule::AllNetworks) && self.has(&Rule::Internet)
    }

    /// Who a message is about: `peer 'sister-phone' (grant 'family')`,
    /// `peers 'laptop', 'router' (grants 'lan', 'photos')`, or
    /// `peer 'dad-phone' (grant 'family', direct rules)`.
    pub fn context(&self) -> String {
        let peers = quoted(self.peers.iter().map(|p| p.name.as_str()));
        format!(
            "{} {peers} ({})",
            if self.peers.len() == 1 {
                "peer"
            } else {
                "peers"
            },
            self.grant_context()
        )
    }

    /// The grants and/or direct-rule provenance: `grant 'family'`,
    /// `grants 'lan', 'photos'`, `grant 'family', direct rules`, `direct rules`,
    /// or `mixed grants and direct rules` when merged peers hold different grants.
    fn grant_context(&self) -> String {
        let has_direct = self.peers.iter().any(|p| !p.rules.is_empty());
        if self.grants.is_empty() {
            return "direct rules".into();
        }
        // Check whether every peer in the tier holds every non-`everyone` grant
        // listed on the tier; if not, avoid crediting a grant to a peer that
        // doesn't hold it.
        let shared_by_all = self
            .grants
            .iter()
            .all(|g| g.everyone || self.peers.iter().all(|p| p.grants.contains(&g.name)));
        if !shared_by_all {
            return "mixed grants and direct rules".into();
        }
        let grants = format!(
            "{} {}",
            if self.grants.len() == 1 {
                "grant"
            } else {
                "grants"
            },
            quoted(self.grants.iter().map(|g| g.name.as_str()))
        );
        if has_direct {
            format!("{grants}, direct rules")
        } else {
            grants
        }
    }
}

/// 16 hex digits of FNV-1a: fixed across builds, no dependency.
pub(crate) fn fnv64(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

fn quoted<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names
        .map(|n| format!("'{n}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Names of the grants `peer` has, its own and every `everyone` grant, in
/// configuration order.
pub fn grant_names<'a>(config: &'a Config, peer: &Peer) -> Vec<&'a str> {
    effective(config, peer)
        .into_iter()
        .map(|i| config.grants[i].name.as_str())
        .collect()
}

/// Positions in `config.grants` of what `peer` has: its own grants and
/// every `everyone` grant, sorted, each once. Unknown names are left out
/// (validation reports them).
fn effective(config: &Config, peer: &Peer) -> Vec<usize> {
    let mut out: Vec<usize> = config
        .grants
        .iter()
        .enumerate()
        .filter(|(_, g)| g.everyone || peer.grants.contains(&g.name))
        .map(|(i, _)| i)
        .collect();
    // Two grants of one name: the first counts, as in `Config::grant`.
    out.retain(|&i| {
        config
            .grants
            .iter()
            .position(|g| g.name == config.grants[i].name)
            == Some(i)
    });
    out
}

/// Canonical effective rule set for `peer`: all rules from its effective
/// grants plus its direct `peer.rules`.
fn effective_rule_key(
    config: &Config,
    grant_positions: &[usize],
    peer: &Peer,
) -> BTreeSet<CanonicalRule> {
    let mut set = BTreeSet::new();
    for &i in grant_positions {
        if let Some(g) = config.grants.get(i) {
            for r in &g.rules {
                set.insert(canonical_rule(r));
            }
        }
    }
    for r in &peer.rules {
        set.insert(canonical_rule(r));
    }
    set
}

/// Grouping key for [`tiers`].
///
/// Grant-only peers (empty `peer.rules`) stay grouped by their grant positions
/// (preserving ADR 0010 tier labels and numbering even when two distinct grants
/// happen to contain identical rules). Peers with direct `peer.rules` group by
/// their canonical effective rule set so copied direct rules share one tier.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum TierKey {
    Grants(Vec<usize>),
    EffectiveRules(BTreeSet<CanonicalRule>),
}

/// Every tier in use, ordered deterministically (pure-grant tiers first in
/// grant-position order, then tiers with direct peer rules), so the same
/// configuration always numbers them alike. Peers with no grants and no direct
/// rules are in none: they reach nothing.
pub fn tiers(config: &Config) -> Vec<Tier<'_>> {
    struct Group<'a> {
        grant_positions: BTreeSet<usize>,
        peers: Vec<(usize, &'a Peer)>,
    }

    let mut by_key: BTreeMap<TierKey, Group<'_>> = BTreeMap::new();
    for (peer_pos, peer) in config.peers.iter().enumerate() {
        let grant_positions = effective(config, peer);
        if grant_positions.is_empty() && peer.rules.is_empty() {
            continue;
        }
        let key = if peer.rules.is_empty() {
            TierKey::Grants(grant_positions.clone())
        } else {
            TierKey::EffectiveRules(effective_rule_key(config, &grant_positions, peer))
        };
        let group = by_key.entry(key).or_insert_with(|| Group {
            grant_positions: BTreeSet::new(),
            peers: Vec::new(),
        });
        group.grant_positions.extend(grant_positions);
        group.peers.push((peer_pos, peer));
    }

    let mut groups: Vec<Group<'_>> = by_key.into_values().collect();
    groups.sort_by(|a, b| {
        let a_direct = a.peers.iter().any(|(_, p)| !p.rules.is_empty());
        let b_direct = b.peers.iter().any(|(_, p)| !p.rules.is_empty());
        let a_grants: Vec<usize> = a.grant_positions.iter().copied().collect();
        let b_grants: Vec<usize> = b.grant_positions.iter().copied().collect();
        let a_peer = a.peers.first().map_or(usize::MAX, |(pos, _)| *pos);
        let b_peer = b.peers.first().map_or(usize::MAX, |(pos, _)| *pos);
        (a_direct, a_grants, a_peer).cmp(&(b_direct, b_grants, b_peer))
    });

    groups
        .into_iter()
        .enumerate()
        .map(|(index, group)| {
            let grants: Vec<&Grant> = group
                .grant_positions
                .into_iter()
                .filter_map(|i| config.grants.get(i))
                .collect();
            let peers: Vec<&Peer> = group.peers.into_iter().map(|(_, p)| p).collect();
            let mut seen = BTreeSet::new();
            let mut rules: Vec<&Rule> = Vec::new();
            for rule in grants
                .iter()
                .flat_map(|g| &g.rules)
                .chain(peers.iter().flat_map(|p| &p.rules))
            {
                if seen.insert(canonical_rule(rule)) {
                    rules.push(rule);
                }
            }
            Tier {
                index,
                grants,
                rules,
                peers,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::canonical_config;

    fn labels(config: &Config) -> Vec<(String, Vec<String>)> {
        tiers(config)
            .iter()
            .map(|t| (t.label(), t.peers.iter().map(|p| p.name.clone()).collect()))
            .collect()
    }

    #[test]
    fn peers_with_the_same_grants_share_a_tier() {
        let cfg = canonical_config();
        assert_eq!(
            labels(&cfg),
            [
                ("personal".into(), vec!["router".into(), "laptop".into()]),
                ("family".into(), vec!["sister-phone".into()]),
            ]
        );
    }

    #[test]
    fn grants_combine_in_configuration_order_and_everyone_joins_all() {
        let mut cfg = canonical_config();
        // Order and duplicates in the peer's list don't make another tier.
        cfg.peers[0].grants = vec!["family".into(), "personal".into(), "family".into()];
        cfg.peers[1].grants = vec!["personal".into(), "family".into()];
        cfg.grants.push(Grant {
            name: "public".into(),
            everyone: true,
            log: None,
            log_dns: None,
            rules: vec![Rule::PublicDns],
        });
        cfg.peers[2].grants.clear();
        let all = tiers(&cfg);
        assert_eq!(
            labels(&cfg),
            [
                (
                    "personal+family+public".into(),
                    vec!["router".into(), "laptop".into()]
                ),
                ("public".into(), vec!["sister-phone".into()]),
            ]
        );
        // The union, each rule once.
        assert_eq!(
            all[0].rules,
            [
                &Rule::AllNetworks,
                &Rule::PublicDns,
                &Rule::Service {
                    name: "immich".into()
                },
            ]
        );
        assert_eq!(
            all[0].context(),
            "peers 'router', 'laptop' (grants 'personal', 'family', 'public')"
        );
        assert_eq!(all[1].context(), "peer 'sister-phone' (grant 'public')");
    }

    #[test]
    fn a_peer_without_grants_is_in_no_tier() {
        let mut cfg = canonical_config();
        cfg.peers[2].grants.clear();
        assert_eq!(tiers(&cfg).len(), 1);
    }

    #[test]
    fn direct_peer_rules_form_and_deduplicate_tiers() {
        let mut cfg = canonical_config();
        // Peer with only direct rules (no shared grants) forms its own tier.
        cfg.peers[2].grants.clear();
        cfg.peers[2].rules = vec![
            "host:192.168.1.9:445/tcp,139/tcp".parse().unwrap(),
            Rule::PublicDns,
        ];
        // A second peer with the same direct rules in different order and port order
        // collapses into the exact same tier.
        let mut copy = cfg.peers[2].clone();
        copy.name = "mom-phone".into();
        copy.rules = vec![
            Rule::PublicDns,
            "host:192.168.1.9:139/tcp,445/tcp".parse().unwrap(),
        ];
        cfg.peers.push(copy);

        let all = tiers(&cfg);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].label(), "personal");
        assert_eq!(all[1].label(), "direct(sister-phone,mom-phone)");
        assert_eq!(
            all[1].context(),
            "peers 'sister-phone', 'mom-phone' (direct rules)"
        );
        assert!(all[1].has(&Rule::PublicDns));

        // Combining a shared grant with direct rules keeps the grant name + direct peer list.
        cfg.peers[2].grants = vec!["family".into()];
        let all = tiers(&cfg);
        assert_eq!(all.len(), 3);
        let mixed = all
            .iter()
            .find(|t| t.peers.iter().any(|p| p.name == "sister-phone"))
            .unwrap();
        assert_eq!(mixed.label(), "family+direct(sister-phone)");
        assert_eq!(
            mixed.context(),
            "peer 'sister-phone' (grant 'family', direct rules)"
        );
        assert!(mixed.has(&Rule::Service {
            name: "immich".into()
        }));
    }

    #[test]
    fn distinct_grants_with_identical_rules_stay_separate_tiers() {
        let mut cfg = canonical_config();
        cfg.grants.push(Grant {
            name: "guests".into(),
            everyone: false,
            log: None,
            log_dns: None,
            rules: cfg.grants[1].rules.clone(),
        });
        let mut guest = cfg.peers[2].clone();
        guest.name = "dad-phone".into();
        guest.grants = vec!["guests".into()];
        cfg.peers.push(guest);

        let all = tiers(&cfg);
        assert_eq!(
            labels(&cfg),
            [
                ("personal".into(), vec!["router".into(), "laptop".into()]),
                ("family".into(), vec!["sister-phone".into()]),
                ("guests".into(), vec!["dad-phone".into()]),
            ]
        );
        assert_eq!(all.len(), 3);
    }

    #[test]
    fn direct_peer_matching_a_grant_keeps_pure_grant_tier_intact() {
        let mut cfg = canonical_config();
        let mut copy = cfg.peers[2].clone();
        copy.name = "dad-phone".into();
        copy.grants.clear();
        copy.rules = vec![Rule::Service {
            name: "immich".into(),
        }];
        let mut copy2 = copy.clone();
        copy2.name = "mom-phone".into();
        cfg.peers.push(copy);
        cfg.peers.push(copy2);

        let all = tiers(&cfg);
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(all[0].label(), "personal");
        assert_eq!(all[1].label(), "family");
        assert_eq!(all[2].label(), "direct(dad-phone,mom-phone)");
    }

    #[test]
    fn direct_label_truncates_many_peers_while_key_hashes_all_and_context_handles_mixed_grants() {
        let mut cfg = canonical_config();
        let base = cfg.peers[2].clone();
        for name in ["guest-a", "guest-b", "guest-c", "guest-d"] {
            let mut p = base.clone();
            p.name = name.into();
            p.grants.clear();
            p.rules = vec![Rule::PublicDns];
            cfg.peers.push(p);
        }
        let all = tiers(&cfg);
        let direct_tier = all
            .iter()
            .find(|t| t.peers.iter().any(|p| p.name == "guest-a"))
            .unwrap();
        assert_eq!(direct_tier.label(), "direct(guest-a,guest-b +2)");
        let key_before = direct_tier.key();

        // Changing a truncated peer name keeps the short label but changes the hashed key.
        cfg.peers.last_mut().unwrap().name = "guest-e".into();
        let all2 = tiers(&cfg);
        let direct_tier2 = all2
            .iter()
            .find(|t| t.peers.iter().any(|p| p.name == "guest-a"))
            .unwrap();
        assert_eq!(direct_tier2.label(), "direct(guest-a,guest-b +2)");
        assert_ne!(direct_tier2.key(), key_before);

        // Two peers in the same direct tier with different grant sets get a non-misleading context.
        let mut mixed_cfg = canonical_config();
        mixed_cfg.peers[2].rules = vec![Rule::PublicDns]; // family + public_dns
        let mut peer2 = mixed_cfg.peers[2].clone();
        peer2.name = "dad-phone".into();
        peer2.grants.clear();
        peer2.rules = vec![
            Rule::Service {
                name: "immich".into(),
            },
            Rule::PublicDns,
        ];
        mixed_cfg.peers.push(peer2);
        let mixed_all = tiers(&mixed_cfg);
        let mixed_tier = mixed_all
            .iter()
            .find(|t| t.peers.iter().any(|p| p.name == "dad-phone"))
            .unwrap();
        assert_eq!(
            mixed_tier.context(),
            "peers 'sister-phone', 'dad-phone' (mixed grants and direct rules)"
        );
    }
}
