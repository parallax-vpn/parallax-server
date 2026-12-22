//! Tailscale transport through Headscale. A peer is a Headscale user, and
//! its members are that user's nodes (ADR 0016). Creating users, pre-auth
//! keys and logins go through the Headscale API (`parallax_core::headscale`),
//! not through [`Transport::provision`] and [`Transport::export`], which
//! have no API to call. `generate` gives Headscale's policy (ADR 0017).

use ipnet::Ipv4Net;

use super::{ProvisionOptions, Transport};
use crate::generate::{Artifact, Export};
use crate::io::{FileSystem, KeyGenerator, System};
use crate::model::{Peer, Platform, ServerConfig, TailscalePeer, TransportKind};
use crate::tier::Tier;
use crate::validate::Model;
use crate::{Error, Result, TAILSCALE_CGNAT};

#[derive(Debug, Clone, Copy, Default)]
pub struct TailscaleTransport;

impl TailscaleTransport {
    /// A Tailscale peer's addresses: those of every node its Headscale
    /// user has logged in, wherever Headscale says they are. None until
    /// Headscale has answered.
    pub fn addresses(model: &Model<'_>, peer: &Peer) -> Vec<std::net::Ipv4Addr> {
        match (peer.tailscale.as_ref(), model.tailnet()) {
            (Some(ts), Some(tailnet)) => crate::headscale::addresses_of(tailnet, &ts.user),
            _ => Vec::new(),
        }
    }
}

impl Transport for TailscaleTransport {
    fn kind(&self) -> TransportKind {
        TransportKind::Tailscale
    }

    fn ingress_interface(&self, server: &ServerConfig) -> String {
        server.headscale.interface.clone()
    }

    fn source_range(&self, _server: &ServerConfig) -> Ipv4Net {
        TAILSCALE_CGNAT
    }

    fn set_prefix(&self) -> &'static str {
        "ts"
    }

    fn members_known(&self) -> bool {
        false
    }

    fn tier_members(&self, model: &Model<'_>, tier: &Tier<'_>) -> Vec<Ipv4Net> {
        let mut members: Vec<Ipv4Net> = model
            .members_on(tier, TransportKind::Tailscale)
            .flat_map(|p| Self::addresses(model, p))
            .map(Ipv4Net::from)
            .collect();
        // An address twice would be a conflicting interval to nft.
        members.sort();
        members.dedup();
        members
    }

    /// The peer only: creating its Headscale user is the caller's, after
    /// the configuration with it validates.
    fn provision(
        &self,
        model: &Model<'_>,
        grants: &[String],
        name: &str,
        _keys: &dyn KeyGenerator,
        opts: &ProvisionOptions,
    ) -> Result<Peer> {
        if model.config().peer(name).is_some() {
            return Err(Error::Malformed {
                what: "peer",
                detail: format!("a peer named '{name}' already exists"),
            });
        }
        for g in grants {
            model.grant(g)?;
        }
        Ok(Peer {
            name: name.to_string(),
            grants: grants.to_vec(),
            rules: Vec::new(),
            log: None,
            log_dns: None,
            transport: TransportKind::Tailscale,
            enabled: true,
            expires: opts.expires,
            wireguard: None,
            tailscale: Some(TailscalePeer {
                user: opts.user.clone().unwrap_or_else(|| name.to_string()),
            }),
        })
    }

    /// Headscale's policy and DNS settings (ADR 0017), which the daemon
    /// keeps in place; the routes are the subnet router's (ADR 0015).
    fn generate(&self, model: &Model<'_>, _fs: &dyn FileSystem) -> Result<Vec<Artifact>> {
        crate::generate::headscale::render(model)
    }

    fn export(&self, _model: &Model<'_>, _peer: &Peer, _platform: Platform) -> Result<Export> {
        Err(Error::NotImplemented(
            "a Tailscale login needs a pre-auth key from Headscale: `parallax export` asks for one (headscale::login)",
        ))
    }

    fn apply(
        &self,
        _model: &Model<'_>,
        _artifacts: &[Artifact],
        _sys: System<'_>,
    ) -> Result<Vec<String>> {
        // Headscale's users and nodes are asked for, not applied; the
        // subnet router is the daemon's (ADR 0015).
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;
    use crate::headscale::{Member, Tailnet};
    use crate::testing::{canonical_config, today};

    const PHONE: Ipv4Addr = Ipv4Addr::new(100, 64, 0, 1);
    const TABLET: Ipv4Addr = Ipv4Addr::new(100, 64, 0, 2);
    const STRANGER: Ipv4Addr = Ipv4Addr::new(100, 64, 0, 3);

    /// The canonical scenario plus a Tailscale twin of its first peer, as
    /// Headscale user `grandma`.
    fn with_tailscale_peer() -> crate::Config {
        let mut config = canonical_config();
        let mut peer = config.peers[0].clone();
        peer.name = "grandma".into();
        peer.transport = TransportKind::Tailscale;
        peer.wireguard = None;
        peer.tailscale = Some(TailscalePeer {
            user: "grandma".into(),
        });
        config.peers.push(peer);
        config
    }

    fn member(user_id: u64, user: &str, address: Ipv4Addr) -> Member {
        Member {
            user_id,
            user: user.into(),
            address,
            name: format!("{user}-device"),
            routes: Vec::new(),
        }
    }

    /// Grandma's phone and tablet, and someone else's laptop.
    fn tailnet() -> Tailnet {
        Tailnet::from([
            (1, member(4, "grandma", PHONE)),
            (2, member(4, "grandma", TABLET)),
            (3, member(5, "stranger", STRANGER)),
        ])
    }

    fn members(model: &Model<'_>) -> Vec<Ipv4Net> {
        let config = model.config();
        let peer = config.peers.last().unwrap();
        let tier = model.tier_of(peer).unwrap();
        TailscaleTransport.tier_members(model, tier)
    }

    #[test]
    fn every_node_of_the_user_is_the_peer() {
        let config = with_tailscale_peer();
        // Headscale hasn't answered: no address yet.
        let model = Model::resolve(&config, today()).unwrap();
        assert!(members(&model).is_empty());

        let model = Model::resolve(&config, today())
            .unwrap()
            .with_tailnet(Some(tailnet()));
        assert_eq!(
            members(&model),
            vec![Ipv4Net::from(PHONE), Ipv4Net::from(TABLET)]
        );

        // The user has no nodes (or is gone): no address, no access.
        let model = Model::resolve(&config, today())
            .unwrap()
            .with_tailnet(Some(Tailnet::new()));
        assert!(members(&model).is_empty());
    }

    #[test]
    fn a_name_two_users_share_gets_nothing() {
        let config = with_tailscale_peer();
        let mut tailnet = tailnet();
        tailnet.insert(9, member(6, "grandma", STRANGER));
        let model = Model::resolve(&config, today())
            .unwrap()
            .with_tailnet(Some(tailnet));
        assert!(members(&model).is_empty());
    }

    #[test]
    fn the_firewall_set_follows_headscale() {
        let config = with_tailscale_peer();
        let model = Model::resolve(&config, today())
            .unwrap()
            .with_tailnet(Some(tailnet()));
        let rs = crate::generate::firewall::build(&model).unwrap();
        let ts: Vec<_> = rs
            .sets
            .iter()
            .filter(|s| s.name.starts_with("ts_"))
            .collect();
        assert!(
            ts.iter()
                .any(|s| s.elements == vec![Ipv4Net::from(PHONE), Ipv4Net::from(TABLET)]),
            "{ts:?}"
        );
        assert!(!ts
            .iter()
            .any(|s| s.elements.contains(&Ipv4Net::from(STRANGER))));
    }
}
