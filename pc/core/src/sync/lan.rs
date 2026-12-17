//! Reaching the phone on the local network even when a VPN claims the same addresses.
//!
//! A VPN such as Tailscale can route the home network's range (192.168.1.0/24) into its tunnel,
//! ahead of the network card: then connections to the phone go into the tunnel and time out,
//! though the phone is right there on the LAN. Opening the connection from this PC's own address
//! on that network makes Windows send it through that card.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// An IPv4 address of this PC, with its network mask.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalAddr {
    pub ip: Ipv4Addr,
    pub mask: Ipv4Addr,
}

impl LocalAddr {
    /// `other` is on this address's network.
    pub fn same_network(&self, other: Ipv4Addr) -> bool {
        let m = u32::from(self.mask);
        m != 0 && m != u32::MAX && (u32::from(self.ip) & m) == (u32::from(other) & m)
    }
}

/// This PC's own address on the phone's network, if it has one (loopback and link-local left out).
pub fn source_for(dest: Ipv4Addr, local: &[LocalAddr]) -> Option<Ipv4Addr> {
    if dest.is_loopback() {
        return None;
    }
    local.iter().find(|l| !l.ip.is_loopback() && !l.ip.is_link_local() && l.same_network(dest)).map(|l| l.ip)
}

/// This PC's addresses on local networks, each with its network's broadcast address (VPN /32
/// addresses, loopback and link-local left out).
pub fn broadcasts(local: &[LocalAddr]) -> Vec<(Ipv4Addr, Ipv4Addr)> {
    local
        .iter()
        .filter(|l| !l.ip.is_loopback() && !l.ip.is_link_local() && !l.ip.is_unspecified())
        .filter(|l| {
            let m = u32::from(l.mask);
            m != 0 && m != u32::MAX && m != 0xFFFF_FFFE
        })
        .map(|l| (l.ip, Ipv4Addr::from(u32::from(l.ip) | !u32::from(l.mask))))
        .collect()
}

/// Connects to the phone, from this PC's address on its network when there is one (else as
/// Windows routes it).
pub fn connect(addr: &SocketAddr, timeout: Duration) -> std::io::Result<TcpStream> {
    if let IpAddr::V4(dest) = addr.ip()
        && let Some(src) = source_for(dest, &local_addrs())
    {
        if let Ok(s) = connect_from(src, addr, timeout) {
            return Ok(s);
        }
    }
    TcpStream::connect_timeout(addr, timeout)
}

fn connect_from(src: Ipv4Addr, addr: &SocketAddr, timeout: Duration) -> std::io::Result<TcpStream> {
    use socket2::{Domain, Protocol, SockAddr, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
    s.bind(&SockAddr::from(SocketAddr::new(IpAddr::V4(src), 0)))?;
    s.connect_timeout(&SockAddr::from(*addr), timeout)?;
    Ok(s.into())
}

/// This PC's IPv4 addresses and masks.
#[cfg(windows)]
pub fn local_addrs() -> Vec<LocalAddr> {
    #[repr(C)]
    struct Row {
        addr: u32,
        index: u32,
        mask: u32,
        bcast: u32,
        reasm: u32,
        unused: u16,
        kind: u16,
    }
    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetIpAddrTable(table: *mut u8, size: *mut u32, order: i32) -> u32;
    }
    let mut size = 0u32;
    unsafe { GetIpAddrTable(std::ptr::null_mut(), &mut size, 0) };
    if size == 0 {
        return Vec::new();
    }
    // u32-aligned buffer: a count, then the rows.
    let mut buf = vec![0u32; (size as usize).div_ceil(4)];
    if unsafe { GetIpAddrTable(buf.as_mut_ptr() as *mut u8, &mut size, 0) } != 0 {
        return Vec::new();
    }
    let n = buf[0] as usize;
    let rows = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(1) as *const Row, n) };
    // The addresses are in network byte order, as stored in memory.
    let v4 = |a: u32| Ipv4Addr::from(a.to_ne_bytes());
    rows.iter().map(|r| LocalAddr { ip: v4(r.addr), mask: v4(r.mask) }).filter(|l| !l.ip.is_unspecified()).collect()
}

#[cfg(not(windows))]
pub fn local_addrs() -> Vec<LocalAddr> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(ip: [u8; 4], mask: [u8; 4]) -> LocalAddr {
        LocalAddr { ip: Ipv4Addr::from(ip), mask: Ipv4Addr::from(mask) }
    }

    #[test]
    fn picks_the_card_on_the_phones_network() {
        // A VPN address (a /32) and a second virtual network next to the home network card.
        let local = [l([100, 64, 0, 7], [255, 255, 255, 255]), l([10, 147, 20, 5], [255, 255, 255, 0]), l([192, 168, 1, 10], [255, 255, 255, 0]), l([127, 0, 0, 1], [255, 0, 0, 0])];
        assert_eq!(Some(Ipv4Addr::new(192, 168, 1, 10)), source_for(Ipv4Addr::new(192, 168, 1, 50), &local));
        assert_eq!(None, source_for(Ipv4Addr::new(10, 0, 0, 5), &local));
        assert_eq!(None, source_for(Ipv4Addr::LOCALHOST, &local));
    }

    #[test]
    fn broadcasts_on_each_home_network_not_the_vpn() {
        let local = [l([100, 64, 0, 7], [255, 255, 255, 255]), l([192, 168, 1, 10], [255, 255, 255, 0]), l([172, 29, 0, 9], [255, 255, 0, 0]), l([127, 0, 0, 1], [255, 0, 0, 0])];
        assert_eq!(
            vec![(Ipv4Addr::new(192, 168, 1, 10), Ipv4Addr::new(192, 168, 1, 255)), (Ipv4Addr::new(172, 29, 0, 9), Ipv4Addr::new(172, 29, 255, 255))],
            broadcasts(&local)
        );
    }

    #[test]
    fn lists_this_pcs_addresses() {
        let all = local_addrs();
        if cfg!(windows) {
            assert!(all.iter().any(|a| a.ip.is_loopback()), "{all:?}");
        }
    }
}
