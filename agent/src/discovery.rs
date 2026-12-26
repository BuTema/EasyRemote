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

/// `aa-bb-cc-dd-ee-ff` or `AA:BB:CC:DD:EE:FF` → `aa:bb:cc:dd:ee:ff`. Rejects anything else, the all-zero and the broadcast address.
pub fn normalize_mac(text: &str) -> Option<String> {
    let hex: String = text.trim().chars().filter(|c| *c != ':' && *c != '-').collect();
    if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) || text.trim().len() != 17 {
        return None;
    }
    let hex = hex.to_ascii_lowercase();
    if hex == "000000000000" || hex == "ffffffffffff" {
        return None;
    }
    Some(hex.as_bytes().chunks(2).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(":"))
}

/// Lines `ip|mac|description` (the Windows adapter listing) → `(ip, mac)` of real adapters: no VPN / virtual ones.
pub fn parse_ip_mac_lines(text: &str) -> Vec<(std::net::Ipv4Addr, String)> {
    const VIRTUAL: [&str; 9] = ["virtual", "vpn", "tap", "hyper-v", "vmware", "virtualbox", "tailscale", "wireguard", "loopback"];
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.trim().splitn(3, '|');
        let (Some(ip), Some(mac)) = (parts.next(), parts.next()) else { continue };
        let desc = parts.next().unwrap_or("").to_ascii_lowercase();
        let (Ok(ip), Some(mac)) = (ip.trim().parse::<std::net::Ipv4Addr>(), normalize_mac(mac)) else { continue };
        if VIRTUAL.iter().any(|v| desc.contains(v)) {
            continue;
        }
        out.push((ip, mac));
    }
    out
}

#[cfg(target_os = "linux")]
fn adapter_macs() -> Vec<(std::net::Ipv4Addr, String)> {
    let mut out = Vec::new();
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        let IpAddr::V4(ip) = i.ip() else { continue };
        if is_virtual_interface(&i.name) {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(format!("/sys/class/net/{}/address", i.name)) {
            if let Some(mac) = normalize_mac(&text) {
                out.push((ip, mac));
            }
        }
    }
    out
}

#[cfg(windows)]
fn adapter_macs() -> Vec<(std::net::Ipv4Addr, String)> {
    use std::os::windows::process::CommandExt;
    let script = "Get-NetIPAddress -AddressFamily IPv4 | ForEach-Object { \
        $a = Get-NetAdapter -InterfaceIndex $_.InterfaceIndex -ErrorAction SilentlyContinue; \
        if ($a -and $a.MacAddress) { \"$($_.IPAddress)|$($a.MacAddress)|$($a.InterfaceDescription)\" } }";
    std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .map(|o| parse_ip_mac_lines(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn adapter_macs() -> Vec<(std::net::Ipv4Addr, String)> {
    Vec::new()
}

pub fn compute_lan_macs() -> Vec<String> {
    let lan: Vec<std::net::Ipv4Addr> = host_addresses().iter().filter(|a| !a.tailscale).map(|a| a.ip).collect();
    let mut macs: Vec<String> = Vec::new();
    for (ip, mac) in adapter_macs() {
        if lan.contains(&ip) && !macs.contains(&mac) {
            macs.push(mac);
        }
    }
    macs
}

/// MAC addresses of this PC's network cards on the local network (the ones with a private address), so that a
/// phone can send a Wake-on-LAN "magic packet" while the PC sleeps.
///
/// Never blocks: finding them runs PowerShell on Windows (seconds), which must not stall a phone that is
/// connecting. The cached answer is returned at once (empty until the first lookup, which the agent starts
/// at launch) and an old one is refreshed in the background.
pub fn lan_macs() -> Vec<String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    static REFRESHING: AtomicBool = AtomicBool::new(false);
    let (fresh, value) = match CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some((at, v)) => (at.elapsed() < Duration::from_secs(600), v.clone()),
        None => (false, Vec::new()),
    };
    if !fresh && !REFRESHING.swap(true, Ordering::SeqCst) {
        std::thread::spawn(|| {
            let macs = compute_lan_macs();
            *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), macs));
            REFRESHING.store(false, Ordering::SeqCst);
        });
    }
    value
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
    fn mac_addresses_are_normalised() {
        assert_eq!(normalize_mac("AA-BB-CC-DD-EE-0F").as_deref(), Some("aa:bb:cc:dd:ee:0f"));
        assert_eq!(normalize_mac("aa:bb:cc:dd:ee:0f\n").as_deref(), Some("aa:bb:cc:dd:ee:0f"));
        assert_eq!(normalize_mac("00:00:00:00:00:00"), None);
        assert_eq!(normalize_mac("ff:ff:ff:ff:ff:ff"), None);
        assert_eq!(normalize_mac("aabbccddeeff"), None);
        assert_eq!(normalize_mac("aa:bb:cc:dd:ee"), None);
        assert_eq!(normalize_mac("zz:bb:cc:dd:ee:ff"), None);
    }

    #[test]
    fn adapter_listing_skips_virtual_cards() {
        let text = "192.168.1.20|1C-69-7A-01-02-03|Realtek PCIe GbE Family Controller\r\n\
                    172.20.0.1|00-15-5D-AA-BB-CC|Hyper-V Virtual Ethernet Adapter\r\n\
                    100.88.1.2|00-FF-AA-BB-CC-DD|Tailscale Tunnel\r\n\
                    garbage\r\n";
        let got = parse_ip_mac_lines(text);
        assert_eq!(got, vec![("192.168.1.20".parse().unwrap(), "1c:69:7a:01:02:03".to_string())]);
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
