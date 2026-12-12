use breezeway::config::{default_socket_path, BreezewayConfig};
use breezeway::peers::{discover_tailscale_peers, resolve_peer_target};
use breezeway::protocol::{Activity, ClipboardEntry, DeviceInfo};
use breezeway::server::{BreezewayServer, BreezewayState};
use breezeway::system;
use breezeway::transport::{bridge_stdio, call_ssh, call_unix};
use serde_json::{json, Value};
use std::env;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

fn usage() {
    println!(
        "breezeway — Vanilla-native continuity for Omarchy & Omamobile

Usage:
  breezeway daemon [--socket PATH] [--config PATH] [--no-clip-watch]
                                       Run the local Varlink daemon
  breezeway status                     Local device info & online peers
  breezeway peers [--probe]            List Tailscale peers (optionally probe over SSH)
  breezeway send <file|url> <peer>     Send a file (Taildrop/scp) or open a URL on <peer>
  breezeway notify <peer> <title> [body]
                                       Deliver a desktop notification to <peer>
  breezeway clip push <peer>           Push Wayland clipboard to <peer> (skips sensitive)
  breezeway resume <peer>              Open <peer>'s active resumable URI locally
  breezeway resume publish <uri> [title]
                                       Publish a resumable URI on this device
  breezeway mirror <peer> [on|off]     Toggle omamobile-mirror on <peer> & launch viewer
  breezeway hotspot <peer> <on|off>    Toggle NetworkManager hotspot on <peer>
  breezeway camera <peer> <on|off>     Toggle PipeWire camera stream on <peer>
  breezeway stdio                      Bridge stdin/stdout to local Varlink socket"
    );
}

fn spawn_clipboard_watcher(cfg: Arc<BreezewayConfig>, state: Arc<Mutex<BreezewayState>>) {
    if !cfg.clipboard || !system::command_exists("wl-paste") {
        return;
    }
    if env::var("WAYLAND_DISPLAY").unwrap_or_default().is_empty() {
        return;
    }
    thread::spawn(move || {
        let Ok(mut child) = Command::new("wl-paste")
            .args(["--watch", "printf", "tick\\n"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };
        let Some(stdout) = child.stdout.take() else {
            return;
        };
        let reader = BufReader::new(stdout);
        let origin = system::local_hostname();

        for line in reader.lines() {
            if line.is_err() {
                break;
            }
            let Ok(mimes) = system::wl_list_mime_types() else {
                continue;
            };
            if mimes.is_empty() || system::is_sensitive_mime(&mimes) {
                continue;
            }
            let Ok(text) = system::wl_read_text() else {
                continue;
            };
            if text.is_empty() || text.len() > cfg.clipboard_max_inline_bytes {
                continue;
            }
            let digest = system::sha256_hex(text.as_bytes());
            {
                let mut st = state.lock().unwrap();
                if st.last_clip_sha256.as_deref() == Some(digest.as_str()) {
                    continue;
                }
                st.last_clip_sha256 = Some(digest.clone());
                st.last_clip_origin = Some(origin.clone());
            }

            let Ok(peers) = discover_tailscale_peers() else {
                continue;
            };
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let entry = ClipboardEntry {
                id: format!("{origin}-{ts}"),
                origin: origin.clone(),
                mime_types: mimes,
                sha256: digest,
                size_bytes: text.len(),
                ttl_seconds: cfg.clipboard_ttl_seconds,
                inline_utf8: Some(text),
                sensitive: false,
            };
            for peer in peers.iter().filter(|p| !p.is_self && p.online) {
                if !cfg.is_peer_allowed(&peer.hostname) {
                    continue;
                }
                let target = resolve_peer_target(&peer.hostname, &peers);
                let _ = call_ssh(
                    &target,
                    cfg.ssh_user.as_deref(),
                    cfg.ssh_port,
                    "org.breezeway.Peer.AnnounceClipboard",
                    json!({ "entry": entry }),
                );
            }
        }
    });
}

fn cmd_daemon(args: &[String]) -> Result<(), String> {
    let mut socket_path = default_socket_path();
    let mut config_path: Option<PathBuf> = None;
    let mut clip_watch = true;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" if i + 1 < args.len() => {
                socket_path = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--config" if i + 1 < args.len() => {
                config_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--no-clip-watch" => {
                clip_watch = false;
                i += 1;
            }
            other => return Err(format!("unknown daemon flag: {other}")),
        }
    }

    let cfg = BreezewayConfig::load(config_path.as_deref());
    let server = BreezewayServer::new(socket_path.clone(), cfg);
    let listener = server.bind()?;
    if clip_watch {
        spawn_clipboard_watcher(server.config.clone(), server.state.clone());
    }
    eprintln!("breezeway: listening on unix:{}", socket_path.display());
    server.serve(listener)
}

fn format_battery(info: &DeviceInfo) -> String {
    match (info.battery_percent, info.charging) {
        (Some(pct), Some(true)) => format!("{pct}% (charging)"),
        (Some(pct), _) => format!("{pct}%"),
        _ => "AC".into(),
    }
}

fn cmd_status(cfg: &BreezewayConfig) -> Result<(), String> {
    let sock = default_socket_path();
    let (daemon_up, info) = match call_unix(&sock, "org.breezeway.Peer.GetInfo", json!({})) {
        Ok(resp) if resp.error.is_none() => {
            let info: DeviceInfo = serde_json::from_value(
                resp.parameters
                    .and_then(|mut p| p.get_mut("info").map(Value::take))
                    .ok_or_else(|| "missing info".to_string())?,
            )
            .map_err(|e| format!("decode DeviceInfo: {e}"))?;
            (true, info)
        }
        _ => (false, system::read_device_info(cfg, None)),
    };

    println!("Device:       {} ({})", info.name, info.role);
    println!("Power:        {}", format_battery(&info));
    println!("Daemon:       {}", if daemon_up { "running" } else { "stopped" });
    println!("Socket:       unix:{}", sock.display());
    println!("Capabilities: {}", info.capabilities.join(", "));
    if let Some(act) = info.activity {
        println!("Activity:     {} — {}", act.title, act.uri);
    }

    match discover_tailscale_peers() {
        Ok(peers) => {
            let online: Vec<_> = peers.iter().filter(|p| !p.is_self && p.online).collect();
            println!("Online peers: {}", online.len());
            for p in online {
                println!("  - {} ({}, {})", p.hostname, p.os, p.ip);
            }
        }
        Err(e) => println!("Tailscale:    unavailable ({e})"),
    }
    Ok(())
}

fn cmd_peers(cfg: &BreezewayConfig, probe: bool) -> Result<(), String> {
    let peers = discover_tailscale_peers()?;
    println!(
        "{:<18} {:<10} {:<8} {:<16} {}",
        "PEER", "OS", "STATE", "IP", "BREEZEWAY"
    );
    for p in &peers {
        if p.is_self {
            continue;
        }
        let state = if p.online { "online" } else { "offline" };
        let bw_col = if probe && p.online && cfg.is_peer_allowed(&p.hostname) {
            let target = resolve_peer_target(&p.hostname, &peers);
            match call_ssh(
                &target,
                cfg.ssh_user.as_deref(),
                cfg.ssh_port,
                "org.breezeway.Peer.GetInfo",
                json!({}),
            ) {
                Ok(resp) if resp.error.is_none() => {
                    if let Some(info) = resp
                        .parameters
                        .and_then(|v| v.get("info").cloned())
                        .and_then(|v| serde_json::from_value::<DeviceInfo>(v).ok())
                    {
                        format!("{} · {}", info.role, format_battery(&info))
                    } else {
                        "ready".into()
                    }
                }
                _ => "-".into(),
            }
        } else {
            "-".into()
        };
        println!(
            "{:<18} {:<10} {:<8} {:<16} {}",
            p.hostname, p.os, state, p.ip, bw_col
        );
    }
    Ok(())
}

fn cmd_send(cfg: &BreezewayConfig, item: &str, peer_query: &str) -> Result<(), String> {
    let peers = discover_tailscale_peers().unwrap_or_default();
    let target = resolve_peer_target(peer_query, &peers);

    if system::is_safe_uri(item) {
        let resp = call_ssh(
            &target,
            cfg.ssh_user.as_deref(),
            cfg.ssh_port,
            "org.breezeway.Peer.OpenUri",
            json!({ "uri": item }),
        )?;
        if let Some(err) = resp.error {
            return Err(format!("peer rejected OpenUri: {err}"));
        }
        println!("Opened {item} on {peer_query}");
        return Ok(());
    }

    let path = Path::new(item);
    if !path.exists() {
        return Err(format!("file not found (and not a supported URI): {item}"));
    }

    if system::command_exists("tailscale") {
        let status = Command::new("tailscale")
            .args(["file", "cp", item, &format!("{peer_query}:")])
            .status()
            .map_err(|e| format!("run tailscale file cp: {e}"))?;
        if status.success() {
            println!("Sent {} to {} via Taildrop", path.display(), peer_query);
            return Ok(());
        }
    }

    let dest = format!("{target}:~/Downloads/");
    let mut cmd = Command::new("scp");
    if let Some(port) = cfg.ssh_port {
        cmd.args(["-P", &port.to_string()]);
    }
    let status = cmd
        .args([item, &dest])
        .status()
        .map_err(|e| format!("run scp: {e}"))?;
    if !status.success() {
        return Err(format!("failed to send {} to {peer_query}", path.display()));
    }
    println!("Sent {} to {} via scp", path.display(), peer_query);
    Ok(())
}

fn cmd_notify(
    cfg: &BreezewayConfig,
    peer_query: &str,
    summary: &str,
    body: &str,
) -> Result<(), String> {
    let peers = discover_tailscale_peers().unwrap_or_default();
    let target = resolve_peer_target(peer_query, &peers);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let resp = call_ssh(
        &target,
        cfg.ssh_user.as_deref(),
        cfg.ssh_port,
        "org.breezeway.Peer.PushNotification",
        json!({
            "app": format!("Breezeway ({})", system::local_hostname()),
            "summary": summary,
            "body": body,
            "id": format!("bw-{ts}")
        }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("PushNotification failed: {err}"));
    }
    Ok(())
}

fn cmd_clip_push(cfg: &BreezewayConfig, peer_query: &str) -> Result<(), String> {
    let mimes = system::wl_list_mime_types()?;
    if system::is_sensitive_mime(&mimes) {
        return Err("refusing to sync sensitive clipboard item".into());
    }
    let text = system::wl_read_text()?;
    if text.len() > cfg.clipboard_max_inline_bytes {
        return Err(format!(
            "clipboard item ({} bytes) exceeds inline limit ({} bytes)",
            text.len(),
            cfg.clipboard_max_inline_bytes
        ));
    }
    let origin = system::local_hostname();
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let entry = ClipboardEntry {
        id: format!("{origin}-{ts}"),
        origin,
        mime_types: mimes,
        sha256: system::sha256_hex(text.as_bytes()),
        size_bytes: text.len(),
        ttl_seconds: cfg.clipboard_ttl_seconds,
        inline_utf8: Some(text),
        sensitive: false,
    };
    let peers = discover_tailscale_peers().unwrap_or_default();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_ssh(
        &target,
        cfg.ssh_user.as_deref(),
        cfg.ssh_port,
        "org.breezeway.Peer.AnnounceClipboard",
        json!({ "entry": entry }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("AnnounceClipboard failed: {err}"));
    }
    println!("Pushed clipboard to {peer_query}");
    Ok(())
}

fn cmd_resume(cfg: &BreezewayConfig, args: &[String]) -> Result<(), String> {
    if args.first().map(String::as_str) == Some("publish") {
        let uri = args
            .get(1)
            .ok_or_else(|| "usage: breezeway resume publish <uri> [title]".to_string())?;
        if !system::is_safe_uri(uri) {
            return Err(format!("unsupported URI: {uri}"));
        }
        let title = args.get(2).cloned().unwrap_or_else(|| uri.clone());
        let origin = system::local_hostname();
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let act = Activity {
            id: format!("{origin}-{ts}"),
            origin,
            app_id: "breezeway".into(),
            title,
            uri: uri.clone(),
        };
        let resp = call_unix(
            &default_socket_path(),
            "org.breezeway.Peer.PublishActivity",
            json!({ "activity": act }),
        )?;
        if let Some(err) = resp.error {
            return Err(format!("PublishActivity failed: {err}"));
        }
        println!("Published resumable activity: {uri}");
        return Ok(());
    }

    let peer_query = args
        .first()
        .ok_or_else(|| "usage: breezeway resume <peer>".to_string())?;
    let peers = discover_tailscale_peers().unwrap_or_default();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_ssh(
        &target,
        cfg.ssh_user.as_deref(),
        cfg.ssh_port,
        "org.breezeway.Peer.GetInfo",
        json!({}),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("GetInfo failed: {err}"));
    }
    let info: DeviceInfo = serde_json::from_value(
        resp.parameters
            .and_then(|mut p| p.get_mut("info").map(Value::take))
            .ok_or_else(|| "missing info".to_string())?,
    )
    .map_err(|e| format!("decode info: {e}"))?;
    let act = info
        .activity
        .ok_or_else(|| format!("{peer_query} has no active resumable item"))?;
    system::open_uri(&act.uri)?;
    println!("Resumed '{}' ({}) from {peer_query}", act.title, act.uri);
    Ok(())
}

fn cmd_mirror(cfg: &BreezewayConfig, peer_query: &str, enabled: bool) -> Result<(), String> {
    let peers = discover_tailscale_peers().unwrap_or_default();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_ssh(
        &target,
        cfg.ssh_user.as_deref(),
        cfg.ssh_port,
        "org.breezeway.Peer.SetMirror",
        json!({ "enabled": enabled }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("SetMirror failed: {err}"));
    }
    if enabled {
        let endpoint = resp
            .parameters
            .and_then(|v| v.get("endpoint").and_then(Value::as_str).map(String::from))
            .unwrap_or_else(|| format!("{target}:5900"));
        println!("Phone screen active at {endpoint}");
        if system::command_exists("wlvncc") {
            let host = endpoint.split(':').next().unwrap_or(&target);
            let _ = Command::new("wlvncc")
                .arg(host)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        } else if system::command_exists("vncviewer") {
            let _ = Command::new("vncviewer")
                .arg(&endpoint)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    } else {
        println!("Phone screen stopped on {peer_query}");
    }
    Ok(())
}

fn cmd_hotspot(cfg: &BreezewayConfig, peer_query: &str, enabled: bool) -> Result<(), String> {
    let peers = discover_tailscale_peers().unwrap_or_default();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_ssh(
        &target,
        cfg.ssh_user.as_deref(),
        cfg.ssh_port,
        "org.breezeway.Peer.SetHotspot",
        json!({ "enabled": enabled }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("SetHotspot failed: {err}"));
    }
    println!(
        "Hotspot {} on {peer_query}",
        if enabled { "enabled" } else { "disabled" }
    );
    Ok(())
}

fn cmd_camera(cfg: &BreezewayConfig, peer_query: &str, enabled: bool) -> Result<(), String> {
    let peers = discover_tailscale_peers().unwrap_or_default();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_ssh(
        &target,
        cfg.ssh_user.as_deref(),
        cfg.ssh_port,
        "org.breezeway.Peer.SetCamera",
        json!({ "enabled": enabled }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("SetCamera failed: {err}"));
    }
    if enabled {
        let ep = resp
            .parameters
            .and_then(|v| v.get("endpoint").and_then(Value::as_str).map(String::from))
            .unwrap_or_default();
        println!("Camera enabled on {peer_query} ({ep})");
    } else {
        println!("Camera disabled on {peer_query}");
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        usage();
        return;
    }

    let cfg = BreezewayConfig::load(None);
    let res = match args[0].as_str() {
        "daemon" => cmd_daemon(&args[1..]),
        "status" => cmd_status(&cfg),
        "peers" => cmd_peers(&cfg, args.iter().any(|a| a == "--probe")),
        "send" => {
            if args.len() < 3 {
                Err("usage: breezeway send <file|url> <peer>".into())
            } else {
                cmd_send(&cfg, &args[1], &args[2])
            }
        }
        "notify" => {
            if args.len() < 3 {
                Err("usage: breezeway notify <peer> <summary> [body]".into())
            } else {
                let body = args.get(3).map(String::as_str).unwrap_or("");
                cmd_notify(&cfg, &args[1], &args[2], body)
            }
        }
        "clip" => {
            if args.get(1).map(String::as_str) == Some("push") && args.len() >= 3 {
                cmd_clip_push(&cfg, &args[2])
            } else {
                Err("usage: breezeway clip push <peer>".into())
            }
        }
        "resume" => cmd_resume(&cfg, &args[1..]),
        "mirror" => {
            if args.len() < 2 {
                Err("usage: breezeway mirror <peer> [on|off]".into())
            } else {
                let enabled = args.get(2).map(String::as_str) != Some("off");
                cmd_mirror(&cfg, &args[1], enabled)
            }
        }
        "hotspot" => {
            if args.len() < 3 {
                Err("usage: breezeway hotspot <peer> <on|off>".into())
            } else {
                let enabled = match args[2].as_str() {
                    "on" => true,
                    "off" => false,
                    other => {
                        eprintln!("expected on|off, got {other}");
                        std::process::exit(2);
                    }
                };
                cmd_hotspot(&cfg, &args[1], enabled)
            }
        }
        "camera" => {
            if args.len() < 3 {
                Err("usage: breezeway camera <peer> <on|off>".into())
            } else {
                let enabled = match args[2].as_str() {
                    "on" => true,
                    "off" => false,
                    other => {
                        eprintln!("expected on|off, got {other}");
                        std::process::exit(2);
                    }
                };
                cmd_camera(&cfg, &args[1], enabled)
            }
        }
        "stdio" => bridge_stdio(&default_socket_path()).map_err(|e| format!("breezeway stdio: {e}")),
        other => Err(format!(
            "unknown subcommand: {other} (run `breezeway --help`)"
        )),
    };

    if let Err(e) = res {
        eprintln!("breezeway: {e}");
        std::process::exit(1);
    }
}
