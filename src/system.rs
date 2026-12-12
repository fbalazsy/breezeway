use crate::config::BreezewayConfig;
use crate::protocol::{Activity, AppEntry, DeviceInfo, DeviceRole};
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

pub fn is_android_userspace() -> bool {
    Path::new("/system/bin/getprop").exists()
}

pub fn local_hostname() -> String {
    if is_android_userspace() {
        if let Ok(out) = Command::new("getprop").arg("ro.product.device").output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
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

/// Reads battery percentage & charging status from `/sys/class/power_supply/*` (ACPI,
/// Apple Silicon `macsmc-battery`, mobile fuel gauges) with Android `dumpsys battery` fallback.
pub fn read_battery() -> (Option<i64>, Option<bool>) {
    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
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
    }
    if is_android_userspace() {
        if let Ok(out) = Command::new("dumpsys").arg("battery").output() {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                let mut level = None;
                let mut powered = false;
                for line in text.lines() {
                    let l = line.trim();
                    if let Some(v) = l.strip_prefix("level:") {
                        level = v.trim().parse::<i64>().ok();
                    } else if l == "AC powered: true"
                        || l == "USB powered: true"
                        || l == "Wireless powered: true"
                    {
                        powered = true;
                    }
                }
                if level.is_some() {
                    return (level, Some(powered));
                }
            }
        }
    }
    (None, None)
}

pub fn detect_role(cfg: &BreezewayConfig) -> DeviceRole {
    if let Some(r) = cfg.role {
        return r;
    }
    if is_android_userspace()
        || Path::new("/usr/bin/omamobile-shell").exists()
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
    if cfg.clipboard && ((command_exists("wl-paste") && command_exists("wl-copy")) || is_android_userspace()) {
        caps.push("clipboard".into());
    }
    if cfg.notifications && (command_exists("notify-send") || is_android_userspace()) {
        caps.push("notifications".into());
    }
    if command_exists("tailscale") {
        caps.push("taildrop".into());
    }
    if command_exists("xdg-open") || is_android_userspace() {
        caps.push("open-uri".into());
    }
    if cfg.mirror && (command_exists("omamobile-mirror") || command_exists("wayvnc")) {
        caps.push("mirror".into());
    }
    if cfg.hotspot && command_exists("nmcli") {
        caps.push("hotspot".into());
    }
    if cfg.camera && command_exists("pw-cli") {
        caps.push("camera".into());
    }
    if command_exists("bluetoothctl") {
        caps.push("ble-proximity".into());
    }
    if is_android_userspace() || command_exists("hyprctl") {
        caps.push("agent-control".into());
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
    if !command_exists("wl-copy") {
        // In headless/Android shell mode, keep payload cached in daemon without failing.
        return Ok(());
    }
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
    if command_exists("notify-send") {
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
        return Ok(());
    }
    if is_android_userspace() {
        let msg = if body.is_empty() { summary } else { body };
        let status = Command::new("cmd")
            .args([
                "notification",
                "post",
                "-S",
                "bigtext",
                "-t",
                summary,
                "breezeway",
                msg,
            ])
            .status()
            .map_err(|e| format!("run cmd notification post: {e}"))?;
        if !status.success() {
            return Err(format!("cmd notification post exited with {status}"));
        }
        // Wake display & trigger a crisp double-pulse haptic feedback so the ping is
        // immediately felt and seen on the phone (even when screen is dimmed/asleep).
        let _ = Command::new("input")
            .args(["keyevent", "KEYCODE_WAKEUP"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("cmd")
            .args(["vibrator_manager", "synced", "oneshot", "200"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        std::thread::sleep(std::time::Duration::from_millis(260));
        let _ = Command::new("cmd")
            .args(["vibrator_manager", "synced", "oneshot", "200"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        return Ok(());
    }
    Err("no notification backend available".into())
}

pub fn open_uri(uri: &str) -> Result<(), String> {
    if !is_safe_uri(uri) {
        return Err(format!("unsupported or unsafe URI: {uri}"));
    }
    if command_exists("xdg-open") {
        Command::new("xdg-open")
            .arg(uri)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("spawn xdg-open: {e}"))?;
        return Ok(());
    }
    if is_android_userspace() {
        let status = Command::new("am")
            .args(["start", "-a", "android.intent.action.VIEW", "-d", uri])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("run am start: {e}"))?;
        if !status.success() {
            return Err(format!("am start exited with {status}"));
        }
        return Ok(());
    }
    Err("no URI opener available".into())
}

pub fn toggle_mirror(enabled: bool) -> Result<Option<String>, String> {
    if command_exists("omamobile-mirror") {
        let action = if enabled { "on" } else { "off" };
        let out = Command::new("omamobile-mirror")
            .arg(action)
            .output()
            .map_err(|e| format!("run omamobile-mirror {action}: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("omamobile-mirror {action} failed: {}", stderr.trim()));
        }
        return Ok(if enabled {
            Some("127.0.0.1:5900".into())
        } else {
            None
        });
    }
    if command_exists("wayvnc") {
        if enabled {
            let _ = Command::new("pkill").args(["-x", "wayvnc"]).status();
            let mut cmd = if command_exists("setsid") {
                let mut c = Command::new("setsid");
                c.args(["-f", "wayvnc", "127.0.0.1", "5900"]);
                c
            } else {
                let mut c = Command::new("wayvnc");
                c.args(["127.0.0.1", "5900"]);
                c
            };
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("spawn wayvnc: {e}"))?;
            return Ok(Some("127.0.0.1:5900".into()));
        } else {
            let _ = Command::new("pkill").args(["-x", "wayvnc"]).status();
            return Ok(None);
        }
    }
    Err("neither omamobile-mirror nor wayvnc found".into())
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

/// Lists apps/windows natively: Android third-party packages on phone, Hyprland clients on desktop.
pub fn list_apps() -> Result<Vec<AppEntry>, String> {
    if is_android_userspace() {
        let out = Command::new("pm")
            .args(["list", "packages", "-3"])
            .output()
            .map_err(|e| format!("run pm list packages: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let mut apps: Vec<AppEntry> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.trim().strip_prefix("package:"))
            .map(|pkg| AppEntry {
                id: pkg.to_string(),
                name: pkg.rsplit('.').next().unwrap_or(pkg).to_string(),
                kind: "android".into(),
                running: false,
            })
            .collect();
        apps.sort_by(|a, b| a.id.cmp(&b.id));
        return Ok(apps);
    }

    if command_exists("hyprctl") {
        let out = Command::new("hyprctl")
            .args(["clients", "-j"])
            .output()
            .map_err(|e| format!("run hyprctl clients -j: {e}"))?;
        if out.status.success() {
            if let Ok(arr) = serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout) {
                let apps = arr
                    .into_iter()
                    .filter_map(|v| {
                        let class = v.get("class")?.as_str()?.to_string();
                        if class.is_empty() {
                            return None;
                        }
                        let title = v
                            .get("title")
                            .and_then(|t| t.as_str())
                            .unwrap_or(&class)
                            .to_string();
                        Some(AppEntry {
                            id: class,
                            name: title,
                            kind: "hyprland".into(),
                            running: true,
                        })
                    })
                    .collect();
                return Ok(apps);
            }
        }
    }
    Ok(Vec::new())
}

pub fn launch_app(app_id: &str) -> Result<(), String> {
    let id = app_id.trim();
    if id.is_empty() || id.contains('\n') || id.contains(';') {
        return Err(format!("invalid app_id: {id}"));
    }
    if is_android_userspace() {
        let out = Command::new("monkey")
            .args(["-p", id, "-c", "android.intent.category.LAUNCHER", "1"])
            .output()
            .map_err(|e| format!("run monkey: {e}"))?;
        if !out.status.success() {
            return Err(format!("launch {id} failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        return Ok(());
    }
    if command_exists("hyprctl") {
        let status = Command::new("hyprctl")
            .args(["dispatch", "exec", id])
            .status()
            .map_err(|e| format!("run hyprctl dispatch exec: {e}"))?;
        if !status.success() {
            return Err(format!("hyprctl dispatch exec {id} exited with {status}"));
        }
        return Ok(());
    }
    Err("no app launcher available".into())
}

pub fn stop_app(app_id: &str) -> Result<(), String> {
    let id = app_id.trim();
    if id.is_empty() || id.contains('\n') || id.contains(';') {
        return Err(format!("invalid app_id: {id}"));
    }
    if is_android_userspace() {
        let status = Command::new("am")
            .args(["force-stop", id])
            .status()
            .map_err(|e| format!("run am force-stop: {e}"))?;
        if !status.success() {
            return Err(format!("am force-stop {id} exited with {status}"));
        }
        return Ok(());
    }
    if command_exists("hyprctl") {
        let status = Command::new("hyprctl")
            .args(["dispatch", "closewindow", &format!("class:{id}")])
            .status()
            .map_err(|e| format!("run hyprctl closewindow: {e}"))?;
        if !status.success() {
            return Err(format!("hyprctl closewindow {id} exited with {status}"));
        }
        return Ok(());
    }
    Err("no app stopper available".into())
}

pub fn take_screenshot_png() -> Result<Vec<u8>, String> {
    if is_android_userspace() {
        let out = Command::new("screencap")
            .arg("-p")
            .output()
            .map_err(|e| format!("run screencap: {e}"))?;
        if !out.status.success() || out.stdout.is_empty() {
            return Err("screencap returned empty output".into());
        }
        return Ok(out.stdout);
    }
    if command_exists("grim") {
        let out = Command::new("grim")
            .arg("-")
            .output()
            .map_err(|e| format!("run grim: {e}"))?;
        if !out.status.success() || out.stdout.is_empty() {
            return Err("grim returned empty output".into());
        }
        return Ok(out.stdout);
    }
    Err("no screenshot backend available (screencap/grim)".into())
}

pub fn input_action(
    kind: &str,
    x: Option<i64>,
    y: Option<i64>,
    x2: Option<i64>,
    y2: Option<i64>,
    text: Option<&str>,
    key: Option<&str>,
) -> Result<(), String> {
    if is_android_userspace() {
        let mut cmd = Command::new("input");
        match kind {
            "tap" => {
                let (Some(x), Some(y)) = (x, y) else {
                    return Err("tap requires x and y".into());
                };
                cmd.args(["tap", &x.to_string(), &y.to_string()]);
            }
            "swipe" => {
                let (Some(x), Some(y), Some(x2), Some(y2)) = (x, y, x2, y2) else {
                    return Err("swipe requires x, y, x2, y2".into());
                };
                cmd.args(["swipe", &x.to_string(), &y.to_string(), &x2.to_string(), &y2.to_string()]);
            }
            "text" => {
                let Some(t) = text else {
                    return Err("text requires text".into());
                };
                let escaped = t.replace(' ', "%s");
                cmd.args(["text", &escaped]);
            }
            "key" => {
                let Some(k) = key else {
                    return Err("key requires key".into());
                };
                cmd.args(["keyevent", k]);
            }
            other => return Err(format!("unknown input kind: {other}")),
        }
        let status = cmd.status().map_err(|e| format!("run input: {e}"))?;
        if !status.success() {
            return Err(format!("input {kind} exited with {status}"));
        }
        return Ok(());
    }

    match kind {
        "text" => {
            let Some(t) = text else {
                return Err("text requires text".into());
            };
            let status = Command::new("wtype")
                .arg(t)
                .status()
                .map_err(|e| format!("run wtype: {e}"))?;
            if !status.success() {
                return Err(format!("wtype exited with {status}"));
            }
            Ok(())
        }
        "key" => {
            let Some(k) = key else {
                return Err("key requires key".into());
            };
            let status = Command::new("wtype")
                .args(["-k", k])
                .status()
                .map_err(|e| format!("run wtype -k: {e}"))?;
            if !status.success() {
                return Err(format!("wtype -k exited with {status}"));
            }
            Ok(())
        }
        other => Err(format!("desktop input kind '{other}' not supported (use exec with wl)")),
    }
}

pub fn exec_command(command: &str) -> Result<(i32, String, String), String> {
    let shell = if Path::new("/bin/sh").exists() {
        "/bin/sh"
    } else {
        "/system/bin/sh"
    };
    let out = Command::new(shell)
        .args(["-c", command])
        .output()
        .map_err(|e| format!("run {shell}: {e}"))?;
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    Ok((code, stdout, stderr))
}
