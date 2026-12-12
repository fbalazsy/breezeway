use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailscalePeer {
    pub hostname: String,
    pub dns_name: String,
    pub ip: String,
    pub os: String,
    pub online: bool,
    pub is_self: bool,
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

fn node_to_peer(node: TsNode, is_self: bool) -> Option<TailscalePeer> {
    let hostname = node.hostname?.trim().to_string();
    if hostname.is_empty() {
        return None;
    }
    let dns_name = node
        .dns_name
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_string();
    let ip = node
        .tailscale_ips
        .and_then(|ips| ips.into_iter().next())
        .unwrap_or_default();
    Some(TailscalePeer {
        hostname,
        dns_name,
        ip,
        os: node.os.unwrap_or_else(|| "unknown".into()),
        online: if is_self {
            true
        } else {
            node.online.unwrap_or(false)
        },
        is_self,
    })
}

pub fn parse_tailscale_status_json(raw: &str) -> Result<Vec<TailscalePeer>, String> {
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

pub fn discover_tailscale_peers() -> Result<Vec<TailscalePeer>, String> {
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

/// Resolves a user-supplied peer name (hostname, MagicDNS name, or IP) to its SSH target.
pub fn resolve_peer_target(query: &str, peers: &[TailscalePeer]) -> String {
    for p in peers {
        if p.hostname.eq_ignore_ascii_case(query)
            || p.dns_name.eq_ignore_ascii_case(query)
            || p.ip == query
        {
            if !p.dns_name.is_empty() {
                return p.dns_name.clone();
            }
            if !p.ip.is_empty() {
                return p.ip.clone();
            }
            return p.hostname.clone();
        }
    }
    query.to_string()
}
