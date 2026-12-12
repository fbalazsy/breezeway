use crate::protocol::DeviceRole;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BreezewayConfig {
    pub device_name: Option<String>,
    pub role: Option<DeviceRole>,
    pub clipboard: bool,
    pub notifications: bool,
    pub mirror: bool,
    pub hotspot: bool,
    pub camera: bool,
    pub clipboard_ttl_seconds: u64,
    /// Items <= this threshold are pushed inline in AnnounceClipboard (1 roundtrip);
    /// larger items advertise metadata only and are fetched lazily via FetchClipboard.
    pub clipboard_inline_threshold_bytes: usize,
    pub clipboard_max_bytes: usize,
    /// Optional peer hostname allowlist; empty means all online peers on your Tailscale tailnet.
    pub allowed_peers: Vec<String>,
    /// Optional SSH username override when connecting to peers.
    pub ssh_user: Option<String>,
    /// Optional SSH port override (e.g. 2222 for phone rootfs sshd).
    pub ssh_port: Option<u16>,
    /// Keep multiplexed OpenSSH ControlMaster sockets warm for low-latency RPCs.
    pub ssh_control_persist_seconds: u64,
}

impl Default for BreezewayConfig {
    fn default() -> Self {
        Self {
            device_name: None,
            role: None,
            clipboard: true,
            notifications: true,
            mirror: true,
            hotspot: true,
            camera: true,
            clipboard_ttl_seconds: 120,
            clipboard_inline_threshold_bytes: 4 * 1024,
            clipboard_max_bytes: 4 * 1024 * 1024,
            allowed_peers: Vec::new(),
            ssh_user: None,
            ssh_port: None,
            ssh_control_persist_seconds: 600,
        }
    }
}

impl BreezewayConfig {
    pub fn default_path() -> PathBuf {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg).join("breezeway").join("config.toml");
            }
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        PathBuf::from(home)
            .join(".config")
            .join("breezeway")
            .join("config.toml")
    }

    pub fn load(path: Option<&Path>) -> Self {
        let p = path
            .map(PathBuf::from)
            .unwrap_or_else(Self::default_path);
        match fs::read_to_string(&p) {
            Ok(raw) => toml::from_str(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn is_peer_allowed(&self, hostname: &str) -> bool {
        if self.allowed_peers.is_empty() {
            return true;
        }
        self.allowed_peers
            .iter()
            .any(|p| p.eq_ignore_ascii_case(hostname))
    }
}

pub fn runtime_dir() -> PathBuf {
    if let Ok(rt) = std::env::var("XDG_RUNTIME_DIR") {
        if !rt.is_empty() {
            return PathBuf::from(rt).join("breezeway");
        }
    }
    if Path::new("/data/local/tmp").is_dir() {
        return PathBuf::from("/data/local/tmp/breezeway-run");
    }
    PathBuf::from("/tmp/breezeway")
}

pub fn default_socket_path() -> PathBuf {
    if let Ok(p) = std::env::var("BREEZEWAY_SOCKET") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    runtime_dir().join("org.breezeway.Peer")
}
