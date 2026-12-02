//! Real addresses for the hosts our own `/etc/hosts` block points at this Mac.
//!
//! Order matters: resolve **first**, plant the block second. Once the block is in place the
//! system resolver answers `127.0.0.1` for those names, so a proxy that resolved lazily would
//! connect back to itself and loop. These addresses are captured before the edit and handed to
//! the proxy as its next hop.
//!
//! Nothing here is logged: the addresses are held in memory, used for `connect`, and never
//! written to a diagnostic, a log line or the UI. Only the host names are printable.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

use crate::netproxy::dns;

/// The hosts and the address each one really serves, for one port.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Upstreams {
    pairs: Vec<(String, SocketAddr)>,
}

impl Upstreams {
    /// Resolves every host. A host that cannot be resolved is left out, so [`Self::missing`]
    /// can refuse the redirect instead of pointing the block at a proxy with nowhere to go.
    ///
    /// WARP and VPN clients disagree about what `to_socket_addrs` returns, so the pick is by
    /// usefulness rather than by position: any global IPv4 first, then a global IPv6, and never
    /// a loopback, link-local or unspecified address — the last thing this must do is hand the
    /// proxy a route back to itself.
    pub fn resolve(hosts: &[&str], port: u16) -> Self {
        let mut pairs = Vec::new();
        for host in hosts {
            if let Ok(addrs) = (*host, port).to_socket_addrs() {
                if let Some(addr) = pick(addrs) {
                    pairs.push(((*host).to_string(), addr));
                }
            }
        }
        Self { pairs }
    }

    /// Replaces every captured address with a direct DNS answer (1.1.1.1, then 8.8.8.8), which
    /// has never seen the hosts block, and drops the hosts that got no answer.
    ///
    /// This is the address the relay splices to when the proxy cannot serve a host, so it is
    /// the one fact the safety net cannot do without: a stale or self-referential address would
    /// send Roblox's traffic back into the Mac.
    pub fn recheck_public(self, port: u16) -> (Self, Vec<String>) {
        let mut kept = Vec::new();
        let mut unanswered = Vec::new();
        for (host, _) in self.pairs {
            match dns::resolve(&host) {
                Ok(ip) => kept.push((host, SocketAddr::new(ip, port))),
                Err(_) => unanswered.push(host),
            }
        }
        (Self { pairs: kept }, unanswered)
    }

    /// Host → real address, for the relay's fallback route. Public addresses only, on the port
    /// the block points at.
    pub fn routes(&self) -> Vec<(String, IpAddr)> {
        self.pairs
            .iter()
            .filter(|(_, addr)| usable(addr.ip()))
            .map(|(host, addr)| (host.clone(), addr.ip()))
            .collect()
    }

    /// The address to use for `host`, if one was captured.
    pub fn get(&self, host: &str, port: u16) -> Option<SocketAddr> {
        self.pairs
            .iter()
            .find(|(name, addr)| name == host && addr.port() == port)
            .map(|(_, addr)| *addr)
    }

    /// Hosts from `wanted` that have no address: the redirect must not start with any of these.
    pub fn missing(&self, wanted: &[&str]) -> Vec<String> {
        wanted
            .iter()
            .filter(|host| !self.pairs.iter().any(|(name, _)| name == **host))
            .map(|host| (*host).to_string())
            .collect()
    }

    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    /// A test-only constructor: the resolver cannot be asked for a known answer.
    #[cfg(test)]
    pub fn from_pairs(pairs: Vec<(String, SocketAddr)>) -> Self {
        Self { pairs }
    }
}

/// An address this Mac can actually use as a next hop.
fn usable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified(),
        IpAddr::V6(v6) => {
            !v6.is_loopback()
                && !v6.is_unspecified()
                // fe80::/10 link-local, and the deprecated site-local fec0::/10.
                && !matches!(v6.segments()[0] & 0xffc0, 0xfe80 | 0xfec0)
        }
    }
}

fn pick(addrs: impl Iterator<Item = SocketAddr>) -> Option<SocketAddr> {
    let all: Vec<SocketAddr> = addrs.collect();
    all.iter()
        .find(|addr| addr.is_ipv4() && usable(addr.ip()))
        .or_else(|| all.iter().find(|addr| usable(addr.ip())))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(text: &str) -> SocketAddr {
        text.parse().expect("address")
    }

    #[test]
    fn loopback_is_never_picked() {
        let addrs = vec![addr("127.0.0.1:443"), addr("[::1]:443")];
        assert_eq!(pick(addrs.into_iter()), None);
    }

    #[test]
    fn a_global_ipv4_wins_over_ipv6() {
        let addrs = vec![addr("[2606:4700:10::1]:443"), addr("203.0.113.7:443")];
        assert_eq!(pick(addrs.into_iter()), Some(addr("203.0.113.7:443")));
    }

    #[test]
    fn a_mixed_answer_skips_the_loopback_entry() {
        let addrs = vec![addr("127.0.0.1:443"), addr("198.51.100.9:443")];
        assert_eq!(pick(addrs.into_iter()), Some(addr("198.51.100.9:443")));
    }

    #[test]
    fn link_local_addresses_are_not_upstreams() {
        assert!(!usable(addr("169.254.1.2:443").ip()));
        assert!(!usable(addr("[fe80::1]:443").ip()));
        assert!(usable(addr("[2606:4700:10::1]:443").ip()));
        assert!(usable(addr("203.0.113.7:443").ip()));
    }

    #[test]
    fn missing_names_are_reported() {
        let captured = Upstreams::from_pairs(vec![(
            "a.example".to_string(),
            addr("203.0.113.7:443"),
        )]);
        assert_eq!(captured.get("a.example", 443), Some(addr("203.0.113.7:443")));
        assert_eq!(captured.get("a.example", 80), None);
        assert_eq!(
            captured.missing(&["a.example", "b.example"]),
            vec!["b.example".to_string()]
        );
        assert!(captured.missing(&["a.example"]).is_empty());
    }
}
