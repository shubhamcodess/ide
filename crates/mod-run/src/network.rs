//! Where others on the same network reach an application of this computer.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use serde::Serialize;

/// Long enough for an address of this very computer.
const ANSWER: Duration = Duration::from_millis(400);

/// An address of this computer that other computers may use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Address {
    pub ip: Ipv4Addr,
    /// The system's name for the connection, `en0`.
    pub name: String,
    /// A tunnel: only who is in it can use the address.
    pub vpn: bool,
    /// Something listens there, not on `localhost` alone.
    pub answers: bool,
}

/// Networks that exist only for containers and virtual machines here.
#[cfg_attr(not(unix), allow(dead_code))]
fn inner(name: &str) -> bool {
    [
        "docker", "br-", "bridge", "veth", "virbr", "vmnet", "vmenet", "cni", "podman",
    ]
    .iter()
    .any(|p| name.starts_with(p))
}

/// Networks first, tunnels after them.
#[cfg_attr(not(unix), allow(dead_code))]
fn sorted(mut all: Vec<Address>) -> Vec<Address> {
    all.retain(|a| !a.ip.is_loopback() && !a.ip.is_link_local() && !a.ip.is_unspecified());
    all.sort_by(|a, b| (a.vpn, &a.name, a.ip).cmp(&(b.vpn, &b.name, b.ip)));
    all.dedup_by(|a, b| a.ip == b.ip);
    all
}

#[cfg(unix)]
fn own() -> Vec<Address> {
    use nix::net::if_::InterfaceFlags;
    let Ok(all) = nix::ifaddrs::getifaddrs() else {
        return Vec::new();
    };
    let up = InterfaceFlags::IFF_UP | InterfaceFlags::IFF_RUNNING;
    let found = all
        .filter(|i| i.flags.contains(up) && !inner(&i.interface_name))
        .filter_map(|i| {
            Some(Address {
                ip: i.address?.as_sockaddr_in()?.ip(),
                name: i.interface_name,
                vpn: i.flags.contains(InterfaceFlags::IFF_POINTOPOINT),
                answers: false,
            })
        })
        .collect();
    sorted(found)
}

/// The address the system would send from. Nothing is sent: a UDP socket only
/// notes where it would go.
#[cfg(not(unix))]
fn own() -> Vec<Address> {
    let ip = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).and_then(|s| {
        s.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
        s.local_addr()
    });
    match ip {
        Ok(SocketAddr::V4(a)) if !a.ip().is_loopback() && !a.ip().is_unspecified() => {
            vec![Address {
                ip: *a.ip(),
                name: String::new(),
                vpn: false,
                answers: false,
            }]
        }
        _ => Vec::new(),
    }
}

/// The addresses of this computer, each asked whether `port` listens on it.
pub async fn addresses(port: u16) -> Vec<Address> {
    let asked: Vec<_> = own()
        .into_iter()
        .map(|mut a| {
            tokio::spawn(async move {
                let to = tokio::net::TcpStream::connect(SocketAddr::from((a.ip, port)));
                a.answers = matches!(tokio::time::timeout(ANSWER, to).await, Ok(Ok(_)));
                a
            })
        })
        .collect();
    let mut out = Vec::with_capacity(asked.len());
    for a in asked {
        out.extend(a.await);
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn at(ip: [u8; 4], name: &str, vpn: bool) -> Address {
        Address {
            ip: ip.into(),
            name: name.to_owned(),
            vpn,
            answers: false,
        }
    }

    #[test]
    fn networks_come_before_tunnels_and_useless_ones_not_at_all() {
        let all = sorted(vec![
            at([10, 8, 0, 2], "utun4", true),
            at([127, 0, 0, 1], "lo0", false),
            at([169, 254, 3, 4], "en5", false),
            at([192, 168, 1, 7], "en0", false),
            at([192, 168, 1, 7], "en0", false),
        ]);
        let ips: Vec<_> = all.iter().map(|a| a.ip.to_string()).collect();
        assert_eq!(ips, ["192.168.1.7", "10.8.0.2"]);
        assert!(inner("bridge100") && inner("docker0") && !inner("en0") && !inner("wlp3s0"));
    }

    /// A port only this computer hears is not offered to others.
    #[tokio::test]
    async fn an_address_answers_only_when_it_is_listened_on() {
        let here = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = here.local_addr().unwrap().port();
        assert!(addresses(port).await.iter().all(|a| !a.answers));
        let all = tokio::net::TcpListener::bind(("0.0.0.0", 0)).await.unwrap();
        let port = all.local_addr().unwrap().port();
        // A machine without a network has none; those there are answer.
        assert!(addresses(port).await.iter().all(|a| a.answers));
    }
}
