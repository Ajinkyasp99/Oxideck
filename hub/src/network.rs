//! Which computers count as "on the same network".

use if_addrs::{IfAddr, Interface};
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

/// Wi-Fi and cable networks only. VPNs, ZeroTier and Docker are left out on purpose.
fn real_networks() -> Vec<Interface> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|network| {
            Path::new("/sys/class/net")
                .join(&network.name)
                .join("device")
                .exists()
        })
        .collect()
}

/// This laptop's addresses that a phone could use.
pub fn own_addresses() -> Vec<Ipv4Addr> {
    real_networks()
        .iter()
        .filter_map(|network| match &network.addr {
            IfAddr::V4(v4) if !v4.ip.is_link_local() => Some(v4.ip),
            _ => None,
        })
        .collect()
}

/// True for this laptop itself and for devices on the same Wi-Fi or cable network.
pub fn is_local(peer: IpAddr) -> bool {
    let networks: Vec<_> = real_networks()
        .iter()
        .filter_map(|network| match &network.addr {
            IfAddr::V4(v4) => Some((v4.ip, v4.netmask)),
            IfAddr::V6(_) => None,
        })
        .collect();
    is_on(peer, &networks)
}

fn is_on(peer: IpAddr, networks: &[(Ipv4Addr, Ipv4Addr)]) -> bool {
    match peer.to_canonical() {
        IpAddr::V4(peer) => {
            peer.is_loopback()
                || networks
                    .iter()
                    .any(|(ip, mask)| *ip & *mask == peer & *mask)
        }
        IpAddr::V6(peer) => peer.is_loopback(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_laptop_and_its_network_are_local() {
        let networks = [(
            Ipv4Addr::new(192, 168, 1, 20),
            Ipv4Addr::new(255, 255, 255, 0),
        )];
        for (peer, expected) in [
            ("127.0.0.1", true),
            ("::1", true),
            ("192.168.1.55", true),
            ("::ffff:192.168.1.55", true),
            ("192.168.2.55", false),
            ("10.0.0.5", false),
            ("8.8.8.8", false),
            ("2001:db8::1", false),
        ] {
            assert_eq!(is_on(peer.parse().unwrap(), &networks), expected, "{peer}");
        }
    }
}
