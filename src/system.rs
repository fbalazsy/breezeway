use crate::config::BreezewayConfig;
use crate::protocol::{Activity, DeviceInfo, DeviceRole};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const SENSITIVE_MIME_MARKERS: &[&str] = &[
    "x-kde-passwordmanagerhint",
    "application/x-password",
    "application/x-keepass",
    "x-keepass",
    "org.freedesktop.secret",
    "sensitive",
];

const ALLOWED_URI_SCHEMES: &[&str] = &["https://", "http://", "mailto:", "tel:", "ssh://"];

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn is_sensitive_mime(mime_types: &[String]) -> bool {
    mime_types.iter().any(|m| {
        let lower = m.to_ascii_lowercase();
        SENSITIVE_MIME_MARKERS.iter().any(|k| lower.contains(k))
    })
}

pub fn is_safe_uri(uri: &str) -> bool {
    let trimmed = uri.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 || trimmed.contains('\n') || trimmed.contains('\r')
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    ALLOWED_URI_SCHEMES.iter().any(|s| lower.starts_with(s))
}

pub fn local_hostname() -> String {
    if let Ok(h) = fs::read_to_string("/etc/hostname") {
        let s = h.trim();
        if !s.is_empty() {
            return s.to_string();
        }
    }
    if let Ok(out) = Command::new("hostname").output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    "linux".to_string()
}

/// Reads battery percentage & charging status from `/sys/class/power_supply/*` (works on
/// ACPI `BAT*`, Apple Silicon `macsmc-battery`, and mobile fuel gauges).
pub fn read_battery() -> (Option<i64>, Option<bool>) {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return (None, None);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let kind = fs::read_to_string(path.join("type")).unwrap_or_default();
        if kind.trim() != "Battery" {
            continue;
        }
        let cap = fs::read_to_string(path.join("capacity"))
            .ok()
            .and_then(|s| s.trim().parse::<i64>().ok());
        let status = fs::read_to_string(path.join("status")).unwrap_or_default();
        let charging = match status.trim() {
            "Charging" | "Full" => Some(true),
            "Discharging" | "Not charging" => Some(false),
            _ => None,
        };
        if cap.is_some() {
            return (cap, charging);
        }
    }
    (None, None)
}

pub fn detect_role(cfg: &BreezewayConfig) -> DeviceRole {
    if let Some(r) = cfg.role {
        return r;
    }
    if Path::new("/usr/bin/omamobile-shell").exists()
        || Path::new("/usr/bin/omamobile-mirror").exists()
        || Path::new("/usr/local/bin/andy-session").exists()
    {
        return DeviceRole::Phone;
    }
    if let Ok(chassis) = fs::read_to_string("/sys/class/dmi/id/chassis_type") {
        match chassis.trim() {
            "8" | "9" | "10" | "14" | "31" | "32" => return DeviceRole::Laptop,
            "11" => return DeviceRole::Phone,
            _ => {}
        }
    }
    if read_battery().0.is_some() {
        return DeviceRole::Laptop;
    }
    DeviceRole::Desktop
}

pub fn command_exists(name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join(name).is_file())
}

pub fn detect_capabilities(cfg: &BreezewayConfig) -> Vec<String> {
    let mut caps = Vec::new();
    if cfg.clipboard && command_exists("wl-paste") && command_exists("wl-copy") {
        caps.push("clipboard".into());
    }
    if cfg.notifications && command_exists("notify-send") {
        caps.push("notifications".into());
    }
    if command_exists("tailscale") {
        caps.push("taildrop".into());
    }
    if command_exists("xdg-open") {
        caps.push("open-uri".into());
    }
    if cfg.mirror && command_exists("omamobile-mirror") {
        caps.push("mirror".into());
    }
    if cfg.hotspot && command_exists("nmcli") {
        caps.push("hotspot".into());
    }
    if cfg.camera && command_exists("pw-cli") {
        caps.push("camera".into());
    }
    caps
}

pub fn read_device_info(cfg: &BreezewayConfig, activity: Option<Activity>) -> DeviceInfo {
    let host = local_hostname();
    let name = cfg.device_name.clone().unwrap_or_else(|| host.clone());
    let (battery_percent, charging) = read_battery();
    DeviceInfo {
        id: host,
        name,
        role: detect_role(cfg),
        battery_percent,
        charging,
        signal_percent: None,
        capabilities: detect_capabilities(cfg),
        activity,
    }
}

pub fn wl_list_mime_types() -> Result<Vec<String>, String> {
    let out = Command::new("wl-paste")
        .arg("--list-types")
        .output()
        .map_err(|e| format!("wl-paste --list-types: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect())
}

pub fn wl_read_text() -> Result<String, String> {
    let out = Command::new("wl-paste")
        .args(["--no-newline", "--type", "text/plain;charset=utf-8"])
        .output()
        .or_else(|_| Command::new("wl-paste").arg("--no-newline").output())
        .map_err(|e| format!("wl-paste: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

pub fn wl_write_text(text: &str) -> Result<(), String> {
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn wl-copy: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("write wl-copy: {e}"))?;
    }
    let status = child.wait().map_err(|e| format!("wait wl-copy: {e}"))?;
    if !status.success() {
        return Err(format!("wl-copy exited with {status}"));
    }
    Ok(())
}

pub fn send_notification(app: &str, summary: &str, body: &str) -> Result<(), String> {
    let mut cmd = Command::new("notify-send");
    cmd.args(["--app-name", app, summary]);
    if !body.is_empty() {
        cmd.arg(body);
    }
    let status = cmd
        .status()
        .map_err(|e| format!("run notify-send: {e}"))?;
    if !status.success() {
        return Err(format!("notify-send exited with {status}"));
    }
    Ok(())
}

pub fn open_uri(uri: &str) -> Result<(), String> {
    if !is_safe_uri(uri) {
        return Err(format!("unsupported or unsafe URI: {uri}"));
    }
    Command::new("xdg-open")
        .arg(uri)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn xdg-open: {e}"))?;
    Ok(())
}

pub fn toggle_mirror(enabled: bool) -> Result<Option<String>, String> {
    let action = if enabled { "on" } else { "off" };
    let out = Command::new("omamobile-mirror")
        .arg(action)
        .output()
        .map_err(|e| format!("run omamobile-mirror {action}: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("omamobile-mirror {action} failed: {}", stderr.trim()));
    }
    if enabled {
        let host = local_hostname();
        Ok(Some(format!("{host}:5900")))
    } else {
        Ok(None)
    }
}

pub fn toggle_hotspot(enabled: bool) -> Result<(bool, Option<String>), String> {
    if enabled {
        let out = Command::new("nmcli")
            .args(["device", "wifi", "hotspot"])
            .output()
            .map_err(|e| format!("run nmcli hotspot: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("nmcli hotspot failed: {}", stderr.trim()));
        }
        Ok((true, Some(local_hostname())))
    } else {
        let out = Command::new("nmcli")
            .args(["connection", "down", "Hotspot"])
            .output()
            .map_err(|e| format!("run nmcli connection down Hotspot: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("nmcli hotspot off failed: {}", stderr.trim()));
        }
        Ok((false, None))
    }
}
