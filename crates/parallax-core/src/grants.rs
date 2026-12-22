//! Changing grants and who has them: the operations behind `parallax grant`
//! and `parallax peer grants` (and later the GUI). Each edits a [`Config`];
//! the caller validates and saves the result in one write, so a refused
//! change leaves nothing half done.
//!
//! Adding what's already there changes nothing and says so. Removing what
//! isn't there is refused: it's usually a typo, and going ahead would leave
//! the access in place while the operator thinks it's gone.

use crate::model::{Config, Grant, Peer, Rule};
use crate::{Error, Result};

/// What an addition did: the items it added, and those already there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Added {
    pub added: Vec<String>,
    pub already: Vec<String>,
}

impl Added {
    /// Record one item, once however often it was named.
    fn note(&mut self, item: String, added: bool) {
        if self.added.contains(&item) || self.already.contains(&item) {
            return;
        }
        if added {
            self.added.push(item);
        } else {
            self.already.push(item);
        }
    }
}

/// A new grant, after every existing one.
pub fn create(config: &mut Config, name: &str, everyone: bool, rules: &[Rule]) -> Result<()> {
    if config.grant(name).is_some() {
        return Err(Error::Refused(format!("grant '{name}' already exists")));
    }
    let mut grant = Grant {
        name: name.to_string(),
        everyone,
        log: None,
        log_dns: None,
        rules: Vec::new(),
    };
    for rule in rules {
        if !grant.rules.contains(rule) {
            grant.rules.push(rule.clone());
        }
    }
    config.grants.push(grant);
    Ok(())
}

/// Remove a grant and detach it from every peer. Returns who had it
/// ([`holders`], before the removal).
pub fn remove(config: &mut Config, name: &str) -> Result<Vec<String>> {
    let had = names(&holders(config, name)?);
    config.grants.retain(|g| g.name != name);
    for peer in &mut config.peers {
        peer.grants.retain(|g| g != name);
    }
    Ok(had)
}

/// Rename a grant, and every peer's reference to it. Returns the peers
/// whose list changed.
pub fn rename(config: &mut Config, from: &str, to: &str) -> Result<Vec<String>> {
    known_grant(config, from)?;
    if config.grant(to).is_some() {
        return Err(Error::Refused(format!(
            "can't rename grant '{from}' to '{to}': grant '{to}' already exists"
        )));
    }
    grant_mut(config, from)?.name = to.to_string();
    let mut changed = Vec::new();
    for peer in &mut config.peers {
        for g in &mut peer.grants {
            if g == from {
                *g = to.to_string();
                changed.push(peer.name.clone());
            }
        }
    }
    Ok(changed)
}

/// Add rules to a grant, after its own. Equivalent host-port spellings count
/// as already present so duplicate spellings cannot coexist.
pub fn add_rules(config: &mut Config, grant: &str, rules: &[Rule]) -> Result<Added> {
    let grant = grant_mut(config, grant)?;
    let mut out = Added::default();
    for rule in rules {
        let key = crate::tier::canonical_rule(rule);
        let new = !grant
            .rules
            .iter()
            .any(|r| crate::tier::canonical_rule(r) == key);
        if new {
            grant.rules.push(rule.clone());
        }
        out.note(rule.to_string(), new);
    }
    Ok(out)
}

/// Remove rules from a grant. Every one must be there, written as the
/// grant holds it (a host rule with the same ports in the same order).
pub fn remove_rules(config: &mut Config, grant: &str, rules: &[Rule]) -> Result<()> {
    let g = grant_mut(config, grant)?;
    let missing: Vec<String> = rules
        .iter()
        .filter(|r| !g.rules.contains(r))
        .map(ToString::to_string)
        .collect();
    if !missing.is_empty() {
        let has = if g.rules.is_empty() {
            "it has none".to_string()
        } else {
            format!(
                "its rules: {}",
                list(g.rules.iter().map(ToString::to_string))
            )
        };
        return Err(Error::Refused(format!(
            "grant '{grant}' has no rule {}; nothing removed ({has})",
            list(missing.into_iter())
        )));
    }
    g.rules.retain(|r| !rules.contains(r));
    Ok(())
}

/// Switch whether a grant applies to every peer, current and future.
/// Returns whether that changed anything.
pub fn set_everyone(config: &mut Config, grant: &str, on: bool) -> Result<bool> {
    let g = grant_mut(config, grant)?;
    let changed = g.everyone != on;
    g.everyone = on;
    Ok(changed)
}

/// Attach a grant to peers.
pub fn attach(config: &mut Config, grant: &str, peers: &[String]) -> Result<Added> {
    known_grant(config, grant)?;
    known_peers(config, peers)?;
    let mut out = Added::default();
    for name in peers {
        let peer = peer_mut(config, name)?;
        let new = !peer.grants.iter().any(|g| g == grant);
        if new {
            peer.grants.push(grant.to_string());
        }
        out.note(name.clone(), new);
    }
    Ok(out)
}

/// Detach a grant from peers. Each must have it attached; if one doesn't,
/// none changes. A grant for everyone stays in effect for them anyway.
pub fn detach(config: &mut Config, grant: &str, peers: &[String]) -> Result<()> {
    let everyone = known_grant(config, grant)?.everyone;
    known_peers(config, peers)?;
    if let Some(peer) = config
        .peers
        .iter()
        .find(|p| peers.contains(&p.name) && !p.grants.iter().any(|g| g == grant))
    {
        return Err(not_attached(peer, grant, everyone));
    }
    for peer in config.peers.iter_mut().filter(|p| peers.contains(&p.name)) {
        peer.grants.retain(|g| g != grant);
    }
    Ok(())
}

/// Give a peer exactly these grants (besides grants for everyone).
pub fn set_peer(config: &mut Config, peer: &str, grants: &[String]) -> Result<()> {
    for g in grants {
        known_grant(config, g)?;
    }
    let mut list: Vec<String> = Vec::new();
    for g in grants {
        if !list.contains(g) {
            list.push(g.clone());
        }
    }
    peer_mut(config, peer)?.grants = list;
    Ok(())
}

/// Attach grants to one peer. An unknown grant among them changes nothing.
pub fn peer_add(config: &mut Config, peer: &str, grants: &[String]) -> Result<Added> {
    for g in grants {
        known_grant(config, g)?;
    }
    let p = peer_mut(config, peer)?;
    let mut out = Added::default();
    for g in grants {
        let new = !p.grants.contains(g);
        if new {
            p.grants.push(g.clone());
        }
        out.note(g.clone(), new);
    }
    Ok(out)
}

/// Detach grants from one peer. It must have each attached; if it lacks
/// one, none is detached.
pub fn peer_remove(config: &mut Config, peer: &str, grants: &[String]) -> Result<()> {
    for g in grants {
        let everyone = known_grant(config, g)?.everyone;
        let p = config.peer(peer).ok_or_else(|| Error::NotFound {
            kind: "peer",
            name: peer.to_string(),
        })?;
        if !p.grants.contains(g) {
            return Err(not_attached(p, g, everyone));
        }
    }
    peer_mut(config, peer)?
        .grants
        .retain(|g| !grants.contains(g));
    Ok(())
}

/// Outcome of [`copy_peer_access`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyAccessOutcome {
    pub grants: Added,
    pub rules: Added,
}

/// Outcome of [`promote_direct_rules`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromoteOutcome {
    pub grant: String,
    pub rules: Vec<String>,
    pub attached: Vec<String>,
}

/// Add direct rules to a peer, after its existing direct rules. Equivalent
/// host-port spellings (such as `80/tcp,81/tcp` and `80-81/tcp`) count as
/// already present so duplicate spellings cannot coexist.
pub fn peer_add_rules(config: &mut Config, peer: &str, rules: &[Rule]) -> Result<Added> {
    let p = peer_mut(config, peer)?;
    let mut out = Added::default();
    for rule in rules {
        let key = crate::tier::canonical_rule(rule);
        let new = !p
            .rules
            .iter()
            .any(|r| crate::tier::canonical_rule(r) == key);
        if new {
            p.rules.push(rule.clone());
        }
        out.note(rule.to_string(), new);
    }
    Ok(out)
}

/// Remove direct rules from a peer. Every one must be present on `peer.rules`,
/// written as it holds it; if one is missing, nothing is removed.
pub fn peer_remove_rules(config: &mut Config, peer: &str, rules: &[Rule]) -> Result<()> {
    let p = peer_mut(config, peer)?;
    let missing: Vec<String> = rules
        .iter()
        .filter(|r| !p.rules.contains(r))
        .map(ToString::to_string)
        .collect();
    if !missing.is_empty() {
        let has = if p.rules.is_empty() {
            "it has no direct rules".to_string()
        } else {
            format!(
                "its direct rules: {}",
                list(p.rules.iter().map(ToString::to_string))
            )
        };
        return Err(Error::Refused(format!(
            "peer '{peer}' has no direct rule {}; nothing removed ({has})",
            list(missing.into_iter())
        )));
    }
    p.rules.retain(|r| !rules.contains(r));
    Ok(())
}

/// Replace a peer's direct rules with `rules` (deduplicated by canonical rule,
/// preserving order).
pub fn peer_set_rules(config: &mut Config, peer: &str, rules: &[Rule]) -> Result<()> {
    let mut list: Vec<Rule> = Vec::new();
    for r in rules {
        let key = crate::tier::canonical_rule(r);
        if !list
            .iter()
            .any(|existing| crate::tier::canonical_rule(existing) == key)
        {
            list.push(r.clone());
        }
    }
    peer_mut(config, peer)?.rules = list;
    Ok(())
}

/// Copy `from_peer`'s shared grants and/or direct rules onto `to_peer` as an
/// independent additive copy (never revokes existing access on `to_peer`).
pub fn copy_peer_access(
    config: &mut Config,
    from_peer: &str,
    to_peer: &str,
    copy_grants: bool,
    copy_rules: bool,
) -> Result<CopyAccessOutcome> {
    if !copy_grants && !copy_rules {
        return Err(Error::Refused(
            "nothing to copy: enable copying grants, direct rules, or both".into(),
        ));
    }
    if from_peer == to_peer {
        return Err(Error::Refused(format!(
            "cannot copy access from peer '{from_peer}' onto itself"
        )));
    }
    let src = config.peer(from_peer).ok_or_else(|| Error::NotFound {
        kind: "peer",
        name: from_peer.to_string(),
    })?;
    let src_grants = src.grants.clone();
    let src_rules = src.rules.clone();
    if config.peer(to_peer).is_none() {
        return Err(Error::NotFound {
            kind: "peer",
            name: to_peer.to_string(),
        });
    }
    let grants = if copy_grants && !src_grants.is_empty() {
        peer_add(config, to_peer, &src_grants)?
    } else {
        Added::default()
    };
    let rules = if copy_rules && !src_rules.is_empty() {
        peer_add_rules(config, to_peer, &src_rules)?
    } else {
        Added::default()
    };
    Ok(CopyAccessOutcome { grants, rules })
}

/// Promote `peer`'s direct rules into a new named shared grant `grant_name`,
/// clear `peer.rules`, and attach `grant_name` to `peer` plus every peer in
/// `also_attach`.
pub fn promote_direct_rules(
    config: &mut Config,
    peer: &str,
    grant_name: &str,
    also_attach: &[String],
) -> Result<PromoteOutcome> {
    let source = config.peer(peer).ok_or_else(|| Error::NotFound {
        kind: "peer",
        name: peer.to_string(),
    })?;
    if source.rules.is_empty() {
        return Err(Error::Refused(format!(
            "peer '{peer}' has no direct rules to promote"
        )));
    }
    if config.grant(grant_name).is_some() {
        return Err(Error::Refused(format!(
            "grant '{grant_name}' already exists"
        )));
    }
    known_peers(config, also_attach)?;

    let rules = source.rules.clone();
    create(config, grant_name, false, &rules)?;
    let created_rules: Vec<String> = config
        .grant(grant_name)
        .map(|g| g.rules.iter().map(ToString::to_string).collect())
        .unwrap_or_default();

    peer_mut(config, peer)?.rules.clear();
    let mut targets = Vec::with_capacity(1 + also_attach.len());
    targets.push(peer.to_string());
    for extra in also_attach {
        if !targets.contains(extra) {
            targets.push(extra.clone());
        }
    }
    attach(config, grant_name, &targets)?;
    Ok(PromoteOutcome {
        grant: grant_name.to_string(),
        rules: created_rules,
        attached: targets,
    })
}

/// The peers a grant is attached to, in configuration order. For a grant
/// for everyone, those keep it when it's switched off.
pub fn attached<'a>(config: &'a Config, grant: &str) -> Result<Vec<&'a Peer>> {
    known_grant(config, grant)?;
    Ok(config
        .peers
        .iter()
        .filter(|p| p.grants.iter().any(|g| g == grant))
        .collect())
}

/// Who has a grant: every peer when it applies to everyone, otherwise the
/// peers it's attached to, in configuration order.
pub fn holders<'a>(config: &'a Config, grant: &str) -> Result<Vec<&'a Peer>> {
    let everyone = known_grant(config, grant)?.everyone;
    Ok(config
        .peers
        .iter()
        .filter(|p| everyone || p.grants.iter().any(|g| g == grant))
        .collect())
}

fn names(peers: &[&Peer]) -> Vec<String> {
    peers.iter().map(|p| p.name.clone()).collect()
}

fn not_attached(peer: &Peer, grant: &str, everyone: bool) -> Error {
    if everyone {
        return Error::Refused(format!(
            "peer '{}' has grant '{grant}' because it applies to everyone, not attached; switch that off to take it away",
            peer.name
        ));
    }
    let has = if peer.grants.is_empty() {
        "it has none attached".to_string()
    } else {
        format!(
            "its grants: {}",
            list(peer.grants.iter().map(|g| format!("'{g}'")))
        )
    };
    Error::Refused(format!(
        "peer '{}' doesn't have grant '{grant}'; nothing detached ({has})",
        peer.name
    ))
}

fn list(items: impl Iterator<Item = String>) -> String {
    items.collect::<Vec<_>>().join(", ")
}

fn known_grant<'a>(config: &'a Config, name: &str) -> Result<&'a Grant> {
    config.grant(name).ok_or_else(|| Error::NotFound {
        kind: "grant",
        name: name.to_string(),
    })
}

/// Every peer named must exist, so a typo among several changes none.
fn known_peers(config: &Config, peers: &[String]) -> Result<()> {
    match peers.iter().find(|p| config.peer(p).is_none()) {
        Some(p) => Err(Error::NotFound {
            kind: "peer",
            name: p.clone(),
        }),
        None => Ok(()),
    }
}

fn grant_mut<'a>(config: &'a mut Config, name: &str) -> Result<&'a mut Grant> {
    config
        .grants
        .iter_mut()
        .find(|g| g.name == name)
        .ok_or_else(|| Error::NotFound {
            kind: "grant",
            name: name.to_string(),
        })
}

fn peer_mut<'a>(config: &'a mut Config, name: &str) -> Result<&'a mut Peer> {
    config.peer_mut(name).ok_or_else(|| Error::NotFound {
        kind: "peer",
        name: name.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::canonical_config;

    fn rule(s: &str) -> Rule {
        s.parse().unwrap()
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    fn grants_of(config: &Config, peer: &str) -> Vec<String> {
        config.peer(peer).unwrap().grants.clone()
    }

    #[test]
    fn create_refuses_a_taken_name_and_drops_repeated_rules() {
        let mut cfg = canonical_config();
        create(
            &mut cfg,
            "photos",
            false,
            &[rule("service:immich"), rule("service:immich")],
        )
        .unwrap();
        assert_eq!(cfg.grant("photos").unwrap().rules, [rule("service:immich")]);
        assert_eq!(cfg.grants.last().unwrap().name, "photos");
        let e = create(&mut cfg, "family", false, &[]).unwrap_err();
        assert_eq!(e.to_string(), "grant 'family' already exists");
    }

    #[test]
    fn remove_detaches_and_says_who_had_it() {
        let mut cfg = canonical_config();
        assert_eq!(
            remove(&mut cfg, "personal").unwrap(),
            strings(&["router", "laptop"])
        );
        assert!(cfg.grant("personal").is_none());
        assert!(grants_of(&cfg, "router").is_empty());
        let e = remove(&mut cfg, "personal").unwrap_err();
        assert_eq!(e.to_string(), "grant 'personal' not found");
    }

    #[test]
    fn rename_follows_into_every_peer() {
        let mut cfg = canonical_config();
        assert_eq!(
            rename(&mut cfg, "personal", "own").unwrap(),
            strings(&["router", "laptop"])
        );
        assert_eq!(grants_of(&cfg, "laptop"), ["own"]);
        assert!(cfg.grant("own").is_some());
        let e = rename(&mut cfg, "own", "family").unwrap_err();
        assert_eq!(
            e.to_string(),
            "can't rename grant 'own' to 'family': grant 'family' already exists"
        );
        let e = rename(&mut cfg, "ghost", "own").unwrap_err();
        assert_eq!(e.to_string(), "grant 'ghost' not found");
    }

    #[test]
    fn rules_add_once_and_remove_only_what_is_there() {
        let mut cfg = canonical_config();
        let added = add_rules(
            &mut cfg,
            "family",
            &[rule("service:immich"), rule("host:192.168.1.9:445/tcp")],
        )
        .unwrap();
        assert_eq!(added.added, ["host:192.168.1.9:445/tcp"]);
        assert_eq!(added.already, ["service:immich"]);

        // A typo in the ports must not look like success: the rule stays.
        let before = cfg.clone();
        let e = remove_rules(
            &mut cfg,
            "family",
            &[rule("service:immich"), rule("host:192.168.1.9:445/udp")],
        )
        .unwrap_err();
        assert_eq!(
            e.to_string(),
            "grant 'family' has no rule host:192.168.1.9:445/udp; nothing removed (its rules: service:immich, host:192.168.1.9:445/tcp)"
        );
        assert_eq!(cfg, before);
        remove_rules(&mut cfg, "family", &[rule("host:192.168.1.9:445/tcp")]).unwrap();
        assert_eq!(cfg.grant("family").unwrap().rules, [rule("service:immich")]);
    }

    #[test]
    fn attach_and_detach_from_the_grant_side() {
        let mut cfg = canonical_config();
        let added = attach(
            &mut cfg,
            "family",
            &strings(&["laptop", "sister-phone", "laptop"]),
        )
        .unwrap();
        assert_eq!(added.added, ["laptop"]);
        assert_eq!(added.already, ["sister-phone"]);
        assert_eq!(grants_of(&cfg, "laptop"), ["personal", "family"]);

        // One unknown peer among several changes none.
        let before = cfg.clone();
        let e = attach(&mut cfg, "personal", &strings(&["sister-phone", "mom"])).unwrap_err();
        assert_eq!(e.to_string(), "peer 'mom' not found");
        assert_eq!(cfg, before);

        // One peer without it among several detaches it from none.
        let before = cfg.clone();
        let e = detach(&mut cfg, "family", &strings(&["laptop", "router"])).unwrap_err();
        assert!(e.to_string().contains("peer 'router' doesn't have"), "{e}");
        assert_eq!(cfg, before);

        detach(&mut cfg, "family", &strings(&["laptop", "sister-phone"])).unwrap();
        assert_eq!(grants_of(&cfg, "laptop"), ["personal"]);
        assert!(grants_of(&cfg, "sister-phone").is_empty());
        let e = detach(&mut cfg, "family", &strings(&["router"])).unwrap_err();
        assert_eq!(
            e.to_string(),
            "peer 'router' doesn't have grant 'family'; nothing detached (its grants: 'personal')"
        );
    }

    #[test]
    fn grants_for_everyone_have_every_peer_and_cannot_be_detached() {
        let mut cfg = canonical_config();
        create(&mut cfg, "public", false, &[Rule::PublicDns]).unwrap();
        assert!(holders(&cfg, "public").unwrap().is_empty());
        assert!(set_everyone(&mut cfg, "public", true).unwrap());
        assert!(!set_everyone(&mut cfg, "public", true).unwrap());
        assert_eq!(
            names(&holders(&cfg, "public").unwrap()),
            ["router", "laptop", "sister-phone"]
        );
        let e = detach(&mut cfg, "public", &strings(&["laptop"])).unwrap_err();
        assert!(
            e.to_string().contains("because it applies to everyone"),
            "{e}"
        );
        assert_eq!(names(&holders(&cfg, "family").unwrap()), ["sister-phone"]);
    }

    #[test]
    fn from_the_peer_side() {
        let mut cfg = canonical_config();
        let added = peer_add(&mut cfg, "laptop", &strings(&["family", "personal"])).unwrap();
        assert_eq!(added.added, ["family"]);
        assert_eq!(added.already, ["personal"]);
        let before = cfg.clone();
        let e = peer_add(&mut cfg, "laptop", &strings(&["family", "ghost"])).unwrap_err();
        assert_eq!(e.to_string(), "grant 'ghost' not found");
        let e = peer_remove(&mut cfg, "laptop", &strings(&["family", "ghost"])).unwrap_err();
        assert_eq!(e.to_string(), "grant 'ghost' not found");
        let e = peer_remove(&mut cfg, "router", &strings(&["personal", "family"])).unwrap_err();
        assert!(e.to_string().contains("doesn't have grant 'family'"), "{e}");
        assert_eq!(cfg, before);
        peer_remove(&mut cfg, "laptop", &strings(&["personal"])).unwrap();
        assert_eq!(grants_of(&cfg, "laptop"), ["family"]);
        set_peer(
            &mut cfg,
            "laptop",
            &strings(&["personal", "family", "personal"]),
        )
        .unwrap();
        assert_eq!(grants_of(&cfg, "laptop"), ["personal", "family"]);
        set_peer(&mut cfg, "laptop", &[]).unwrap();
        assert!(grants_of(&cfg, "laptop").is_empty());
        let e = set_peer(&mut cfg, "laptop", &strings(&["familly"])).unwrap_err();
        assert_eq!(e.to_string(), "grant 'familly' not found");
        let e = peer_remove(&mut cfg, "laptop", &strings(&["family"])).unwrap_err();
        assert!(e.to_string().contains("it has none attached"), "{e}");
    }

    #[test]
    fn grants_never_touch_an_address() {
        let mut cfg = canonical_config();
        let address = |c: &Config| c.peer("laptop").unwrap().wireguard.clone();
        let before = address(&cfg);
        set_peer(&mut cfg, "laptop", &strings(&["family"])).unwrap();
        rename(&mut cfg, "family", "photos").unwrap();
        remove(&mut cfg, "photos").unwrap();
        assert_eq!(address(&cfg), before);
    }

    #[test]
    fn peer_direct_rules_add_remove_and_set() {
        let mut cfg = canonical_config();
        let added = peer_add_rules(
            &mut cfg,
            "sister-phone",
            &[
                rule("host:192.168.1.9:445/tcp"),
                rule("public_dns"),
                rule("public_dns"),
            ],
        )
        .unwrap();
        assert_eq!(added.added, ["host:192.168.1.9:445/tcp", "public_dns"]);
        assert!(added.already.is_empty());

        let again = peer_add_rules(&mut cfg, "sister-phone", &[rule("public_dns")]).unwrap();
        assert!(again.added.is_empty());
        assert_eq!(again.already, ["public_dns"]);

        let before = cfg.clone();
        let err = peer_remove_rules(
            &mut cfg,
            "sister-phone",
            &[rule("public_dns"), rule("internet")],
        )
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("peer 'sister-phone' has no direct rule internet; nothing removed"),
            "{err}"
        );
        assert_eq!(cfg, before);

        peer_remove_rules(&mut cfg, "sister-phone", &[rule("public_dns")]).unwrap();
        assert_eq!(
            cfg.peer("sister-phone").unwrap().rules,
            [rule("host:192.168.1.9:445/tcp")]
        );

        peer_set_rules(
            &mut cfg,
            "sister-phone",
            &[rule("gui"), rule("public_dns"), rule("gui")],
        )
        .unwrap();
        assert_eq!(
            cfg.peer("sister-phone").unwrap().rules,
            [rule("gui"), rule("public_dns")]
        );

        peer_set_rules(&mut cfg, "sister-phone", &[]).unwrap();
        assert!(cfg.peer("sister-phone").unwrap().rules.is_empty());

        // Equivalent port spellings deduplicate on add and set.
        let added = peer_add_rules(
            &mut cfg,
            "sister-phone",
            &[
                rule("host:192.168.1.9:80/tcp,81/tcp"),
                rule("host:192.168.1.9:80-81/tcp"),
            ],
        )
        .unwrap();
        assert_eq!(added.added, ["host:192.168.1.9:80/tcp,81/tcp"]);
        assert_eq!(added.already, ["host:192.168.1.9:80-81/tcp"]);
        assert_eq!(cfg.peer("sister-phone").unwrap().rules.len(), 1);
    }

    #[test]
    fn copy_peer_access_and_promote_direct_rules() {
        let mut cfg = canonical_config();
        peer_add_rules(
            &mut cfg,
            "sister-phone",
            &[rule("host:192.168.1.9:445/tcp"), rule("public_dns")],
        )
        .unwrap();

        // Copy rules only onto laptop (keeps laptop's `personal` grant).
        let copied = copy_peer_access(&mut cfg, "sister-phone", "laptop", false, true).unwrap();
        assert!(copied.grants.added.is_empty());
        assert_eq!(
            copied.rules.added,
            ["host:192.168.1.9:445/tcp", "public_dns"]
        );
        assert_eq!(grants_of(&cfg, "laptop"), ["personal"]);
        assert_eq!(
            cfg.peer("laptop").unwrap().rules,
            [rule("host:192.168.1.9:445/tcp"), rule("public_dns")]
        );

        // Copy both grants and rules onto router.
        let copied = copy_peer_access(&mut cfg, "sister-phone", "router", true, true).unwrap();
        assert_eq!(copied.grants.added, ["family"]);
        assert_eq!(
            copied.rules.added,
            ["host:192.168.1.9:445/tcp", "public_dns"]
        );

        // Self-copy and no-op flags are refused.
        assert!(copy_peer_access(&mut cfg, "laptop", "laptop", true, true).is_err());
        assert!(copy_peer_access(&mut cfg, "laptop", "router", false, false).is_err());

        // Promote sister-phone's direct rules into a shared grant and attach to laptop.
        let outcome =
            promote_direct_rules(&mut cfg, "sister-phone", "nas-smb", &strings(&["laptop"]))
                .unwrap();
        assert_eq!(outcome.grant, "nas-smb");
        assert_eq!(outcome.rules, ["host:192.168.1.9:445/tcp", "public_dns"]);
        assert_eq!(outcome.attached, ["sister-phone", "laptop"]);
        assert!(cfg.peer("sister-phone").unwrap().rules.is_empty());
        assert!(grants_of(&cfg, "sister-phone").contains(&"nas-smb".to_string()));
        assert!(grants_of(&cfg, "laptop").contains(&"nas-smb".to_string()));
        assert_eq!(
            cfg.grant("nas-smb").unwrap().rules,
            [rule("host:192.168.1.9:445/tcp"), rule("public_dns")]
        );

        // Promoting a peer with no direct rules or colliding grant name is refused.
        let err = promote_direct_rules(&mut cfg, "sister-phone", "other", &[]).unwrap_err();
        assert!(err.to_string().contains("no direct rules"), "{err}");
        let err = promote_direct_rules(&mut cfg, "router", "nas-smb", &[]).unwrap_err();
        assert!(err.to_string().contains("already exists"), "{err}");
    }
}
