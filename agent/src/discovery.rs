//! LAN discovery: advertise `_easyremote._tcp` over mDNS and work out the PC's LAN address.

use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::net::{IpAddr, UdpSocket};

pub const SERVICE_TYPE: &str = "_easyremote._tcp.local.";

/// Primary LAN address. Connecting a UDP socket sends no packets; it only asks the OS which
/// interface would be used to reach the internet / default gateway.
pub fn local_ip() -> Option<IpAddr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    if ip.is_unspecified() || ip.is_loopback() {
        None
    } else {
        Some(ip)
    }
}

/// An address of this PC that a phone may be able to use.
#[derive(Debug, Clone, PartialEq)]
pub struct HostAddr {
    pub ip: std::net::Ipv4Addr,
    /// In the Tailscale range (100.64.0.0/10): reachable from anywhere the phone has Tailscale.
    pub tailscale: bool,
}

pub fn is_tailscale(ip: std::net::Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

/// Virtual interfaces of containers and VMs: addresses on them are useless to a phone.
fn is_virtual_interface(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    (n == "lo" || ["docker", "br-", "veth", "virbr", "vmnet", "vboxnet", "podman", "cni", "flannel"].iter().any(|p| n.starts_with(p)))
        && !n.contains("tailscale")
}

/// Every IPv4 address a phone could try: the local network ones (private ranges) and the Tailscale one.
/// Loopback, link-local and container/VM interfaces are left out. Private addresses come first.
pub fn host_addresses() -> Vec<HostAddr> {
    let mut out: Vec<HostAddr> = Vec::new();
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        let IpAddr::V4(ip) = i.ip() else { continue };
        let ts = is_tailscale(ip);
        let usable = ts || ip.is_private();
        if !usable || ip.is_loopback() || ip.is_link_local() {
            continue;
        }
        if !ts && is_virtual_interface(&i.name) {
            continue;
        }
        if !out.iter().any(|a| a.ip == ip) {
            out.push(HostAddr { ip, tailscale: ts });
        }
    }
    out.sort_by_key(|a| a.tailscale);
    out
}

/// The Tailscale address of this PC, if Tailscale is installed and connected.
pub fn tailscale_ip() -> Option<std::net::Ipv4Addr> {
    host_addresses().into_iter().find(|a| a.tailscale).map(|a| a.ip)
}

fn host_label(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "easyremote-pc".to_string()
    } else {
        s
    }
}

/// Start advertising. The returned daemon must be kept alive; dropping it stops the advertisement.
pub fn advertise(name: &str, port: u16, fingerprint: &str) -> Result<ServiceDaemon, String> {
    let daemon = ServiceDaemon::new().map_err(|e| e.to_string())?;
    let id: String = fingerprint.chars().take(16).collect();
    let props = [("v", "1"), ("id", id.as_str())];
    let host = format!("{}.local.", host_label(name));
    let info = ServiceInfo::new(SERVICE_TYPE, name, &host, (), port, &props[..])
        .map_err(|e| e.to_string())?
        .enable_addr_auto();
    daemon.register(info).map_err(|e| e.to_string())?;
    Ok(daemon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailscale_range() {
        assert!(is_tailscale("100.64.0.1".parse().unwrap()));
        assert!(is_tailscale("100.101.102.103".parse().unwrap()));
        assert!(is_tailscale("100.127.255.254".parse().unwrap()));
        assert!(!is_tailscale("100.63.255.255".parse().unwrap()));
        assert!(!is_tailscale("100.128.0.1".parse().unwrap()));
        assert!(!is_tailscale("192.168.1.2".parse().unwrap()));
    }

    #[test]
    fn container_interfaces_are_skipped() {
        assert!(is_virtual_interface("docker0"));
        assert!(is_virtual_interface("virbr0"));
        assert!(is_virtual_interface("br-1a2b3c"));
        assert!(!is_virtual_interface("wlan0"));
        assert!(!is_virtual_interface("enp3s0"));
        assert!(!is_virtual_interface("Wi-Fi"));
        assert!(!is_virtual_interface("Local Area Connection"));
        assert!(is_virtual_interface("lo"));
        assert!(!is_virtual_interface("tailscale0"));
    }
}
