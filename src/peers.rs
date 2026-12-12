use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PeerTransport {
    Tailscale,
    UsbAdb,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredPeer {
    pub hostname: String,
    pub dns_name: String,
    pub address: String,
    pub os: String,
    pub online: bool,
    pub is_self: bool,
    pub transport: PeerTransport,
}

#[derive(Debug, Deserialize)]
struct TsStatus {
    #[serde(rename = "BackendState")]
    backend_state: Option<String>,
    #[serde(rename = "Self")]
    self_node: Option<TsNode>,
    #[serde(rename = "Peer")]
    peers: Option<HashMap<String, TsNode>>,
}

#[derive(Debug, Deserialize)]
struct TsNode {
    #[serde(rename = "HostName")]
    hostname: Option<String>,
    #[serde(rename = "DNSName")]
    dns_name: Option<String>,
    #[serde(rename = "TailscaleIPs")]
    tailscale_ips: Option<Vec<String>>,
    #[serde(rename = "OS")]
    os: Option<String>,
    #[serde(rename = "Online")]
    online: Option<bool>,
}

fn node_to_peer(node: TsNode, is_self: bool) -> Option<DiscoveredPeer> {
    let hostname = node.hostname?.trim().to_string();
    if hostname.is_empty() {
        return None;
    }
    let dns_name = node
        .dns_name
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_string();
    let address = node
        .tailscale_ips
        .and_then(|ips| ips.into_iter().next())
        .unwrap_or_default();
    Some(DiscoveredPeer {
        hostname,
        dns_name,
        address,
        os: node.os.unwrap_or_else(|| "unknown".into()),
        online: if is_self {
            true
        } else {
            node.online.unwrap_or(false)
        },
        is_self,
        transport: PeerTransport::Tailscale,
    })
}

pub fn parse_tailscale_status_json(raw: &str) -> Result<Vec<DiscoveredPeer>, String> {
    let parsed: TsStatus =
        serde_json::from_str(raw).map_err(|e| format!("parse tailscale status: {e}"))?;
    if parsed.backend_state.as_deref() == Some("Stopped") {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    if let Some(self_node) = parsed.self_node {
        if let Some(p) = node_to_peer(self_node, true) {
            out.push(p);
        }
    }
    if let Some(peers) = parsed.peers {
        for (_, node) in peers {
            if let Some(p) = node_to_peer(node, false) {
                out.push(p);
            }
        }
    }
    out.sort_by(|a, b| a.hostname.cmp(&b.hostname));
    Ok(out)
}

pub fn parse_adb_devices_output(raw: &str) -> Vec<DiscoveredPeer> {
    let mut raw_list: Vec<(bool, DiscoveredPeer)> = Vec::new();
    for line in raw.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 || parts[1] != "device" {
            continue;
        }
        let serial = parts[0];
        let is_wifi = serial.contains(':');
        let mut device_name = None;
        let mut model = None;
        for token in &parts[2..] {
            if let Some(v) = token.strip_prefix("device:") {
                device_name = Some(v.to_string());
            } else if let Some(v) = token.strip_prefix("model:") {
                model = Some(v.to_string());
            }
        }
        let hostname = device_name
            .or(model)
            .unwrap_or_else(|| serial.to_string());
        raw_list.push((
            is_wifi,
            DiscoveredPeer {
                hostname,
                dns_name: format!("adb:{serial}"),
                address: if is_wifi {
                    format!("wifi:{serial}")
                } else {
                    format!("usb:{serial}")
                },
                os: if is_wifi {
                    "phone-wifi".into()
                } else {
                    "phone-usb".into()
                },
                online: true,
                is_self: false,
                transport: PeerTransport::UsbAdb,
            },
        ));
    }
    // Deduplicate same phone when connected over both USB and Wi-Fi (prefer USB while plugged in;
    // seamlessly fall back to Wi-Fi the moment the USB cable is unplugged).
    raw_list.sort_by_key(|(is_wifi, _)| *is_wifi);
    let mut out: Vec<DiscoveredPeer> = Vec::new();
    for (_, peer) in raw_list {
        if !out
            .iter()
            .any(|existing| existing.hostname.eq_ignore_ascii_case(&peer.hostname))
        {
            out.push(peer);
        }
    }
    out
}

pub fn discover_tailscale_peers() -> Result<Vec<DiscoveredPeer>, String> {
    let output = Command::new("tailscale")
        .args(["status", "--json"])
        .output()
        .map_err(|e| format!("run tailscale status: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("tailscale status failed: {}", stderr.trim()));
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    parse_tailscale_status_json(&raw)
}

pub fn discover_adb_peers() -> Vec<DiscoveredPeer> {
    let Ok(output) = Command::new("adb").args(["devices", "-l"]).output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    parse_adb_devices_output(&String::from_utf8_lossy(&output.stdout))
}

/// Discovers both Tailscale peers and USB-attached ADB phones, deduplicating offline
/// Tailscale Android entries when the same phone is already connected via USB.
pub fn discover_all_peers() -> Vec<DiscoveredPeer> {
    let ts_peers = discover_tailscale_peers().unwrap_or_default();
    let adb_peers = discover_adb_peers();
    let has_usb_phone = !adb_peers.is_empty();

    let mut peers: Vec<DiscoveredPeer> = ts_peers
        .into_iter()
        .filter(|p| {
            // Hide stale offline Tailscale android entry when USB phone is actively attached
            !(has_usb_phone && !p.online && p.os.eq_ignore_ascii_case("android"))
        })
        .collect();
    peers.extend(adb_peers);
    peers
}

/// Resolves a user-supplied peer query (`hostname`, MagicDNS, IP, `adb:<serial>`, or `adb`)
/// to its transport target string (`adb:<serial>` or SSH host).
/// Prefers short `hostname` over FQDN so `~/.ssh/config` entries (e.g. `Host hypnos`)
/// and Tailscale MagicDNS short names both work seamlessly.
pub fn resolve_peer_target(query: &str, peers: &[DiscoveredPeer]) -> String {
    if query.starts_with("adb:") {
        return query.to_string();
    }
    if query.eq_ignore_ascii_case("adb") || query.eq_ignore_ascii_case("usb") {
        if let Some(p) = peers.iter().find(|p| p.transport == PeerTransport::UsbAdb) {
            return p.dns_name.clone();
        }
    }
    let pick = |p: &DiscoveredPeer| -> String {
        if p.transport == PeerTransport::UsbAdb {
            return p.dns_name.clone();
        }
        if !p.hostname.is_empty() && !p.hostname.contains(' ') {
            return p.hostname.clone();
        }
        if !p.dns_name.is_empty() {
            return p.dns_name.clone();
        }
        p.address.clone()
    };
    for p in peers.iter().filter(|p| p.online) {
        if p.hostname.eq_ignore_ascii_case(query)
            || p.dns_name.eq_ignore_ascii_case(query)
            || p.address.eq_ignore_ascii_case(query)
        {
            return pick(p);
        }
    }
    for p in peers {
        if p.hostname.eq_ignore_ascii_case(query)
            || p.dns_name.eq_ignore_ascii_case(query)
            || p.address.eq_ignore_ascii_case(query)
        {
            return pick(p);
        }
    }
    query.to_string()
}
