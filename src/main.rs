use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use breezeway::ble;
use breezeway::config::{default_socket_path, BreezewayConfig};
use breezeway::peers::{discover_all_peers, resolve_peer_target, PeerTransport};
use breezeway::protocol::{Activity, ClipboardEntry, DeviceInfo};
use breezeway::server::{BreezewayServer, BreezewayState};
use breezeway::system;
use breezeway::transport::{bridge_stdio, call_peer, call_unix};
use serde_json::{json, Value};
use std::env;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn usage() {
    println!(
        "breezeway — Vanilla-native continuity for Omarchy & Omamobile

Usage:
  breezeway daemon [--socket PATH] [--config PATH] [--no-clip-watch]
                                       Run the local Varlink daemon
  breezeway status [--json]            Local device info & online peers (Tailscale + USB)
  breezeway peers [--probe]            List peers (parallel live probe with --probe)
  breezeway send <file|url> <peer>     Send a file (Taildrop/ADB/scp) or open a URL on <peer>
  breezeway notify <peer> <title> [body]
                                       Deliver a native notification to <peer>
  breezeway clip push <peer>           Push Wayland clipboard (inline <=4KiB, lazy metadata >4KiB)
  breezeway clip pull <peer> <id>      Fetch a cached clipboard entry from <peer>
  breezeway resume <peer>              Open <peer>'s active resumable URI locally
  breezeway resume publish <uri> [title]
                                       Publish a resumable URI on this device
  breezeway apps <peer>                List Android apps / Hyprland windows on <peer>
  breezeway launch <peer> <app_id>     Launch an Android app or desktop app on <peer>
  breezeway stop <peer> <app_id>       Force-stop an app / close window on <peer>
  breezeway shot <peer> [out.png]      Capture screenshot from <peer> over Varlink
  breezeway input <peer> <tap|swipe|text|key> ...
                                       Send touch/key/text input to <peer>
  breezeway exec <peer> <command>      Execute a command on <peer> (bidirectional agent control)
  breezeway mirror <peer> [on|off]     Mirror screen (scrcpy for USB/Wi-Fi, SSH-tunneled wayvnc for Linux)
  breezeway hotspot <peer> <on|off> [--join]
                                       Toggle NetworkManager hotspot on <peer> (and auto-join)
  breezeway ble <status|scan [secs]>   BlueZ BLE proximity beacon status & nearby RSSI scan
  breezeway camera <peer> <on|off>     Toggle PipeWire camera stream on <peer>
  breezeway bench <peer> [N]           Measure live Varlink RPC latency (default 5 rounds)
  breezeway stdio [--once]             Bridge stdin/stdout to local Varlink socket"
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
            if text.is_empty() || text.len() > cfg.clipboard_max_bytes {
                continue;
            }
            let digest = system::sha256_hex(text.as_bytes());
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let id = format!("{origin}-{ts}");
            let inline_utf8 = if text.len() <= cfg.clipboard_inline_threshold_bytes {
                Some(text.clone())
            } else {
                None
            };
            {
                let mut st = state.lock().unwrap();
                if st.last_clip_sha256.as_deref() == Some(digest.as_str()) {
                    continue;
                }
                st.last_clip_sha256 = Some(digest.clone());
                st.last_clip_origin = Some(origin.clone());
                st.store_clip(id.clone(), text.as_bytes().to_vec(), cfg.clipboard_ttl_seconds);
            }

            let peers = discover_all_peers();
            let entry = ClipboardEntry {
                id,
                origin: origin.clone(),
                mime_types: mimes,
                sha256: digest,
                size_bytes: text.len(),
                ttl_seconds: cfg.clipboard_ttl_seconds,
                inline_utf8,
                sensitive: false,
            };
            let targets: Vec<String> = peers
                .iter()
                .filter(|p| !p.is_self && p.online && cfg.is_peer_allowed(&p.hostname))
                .map(|p| resolve_peer_target(&p.hostname, &peers))
                .collect();
            thread::scope(|s| {
                for target in &targets {
                    let entry_ref = &entry;
                    let cfg_ref = &cfg;
                    s.spawn(move || {
                        let _ = call_peer(
                            target,
                            cfg_ref,
                            "org.breezeway.Peer.AnnounceClipboard",
                            json!({ "entry": entry_ref }),
                        );
                    });
                }
            });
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

fn cmd_status(cfg: &BreezewayConfig, as_json: bool) -> Result<(), String> {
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

    let peers = discover_all_peers();
    if as_json {
        let visible: Vec<_> = peers.iter().filter(|p| !p.is_self).collect();
        let peer_rows: Vec<Value> = thread::scope(|s| {
            let handles: Vec<_> = visible
                .iter()
                .map(|p| {
                    let target = resolve_peer_target(&p.hostname, &peers);
                    s.spawn(move || {
                        let (connected, latency_ms, remote_info) =
                            if p.online && cfg.is_peer_allowed(&p.hostname) {
                                let t0 = Instant::now();
                                match call_peer(
                                    &target,
                                    cfg,
                                    "org.breezeway.Peer.GetInfo",
                                    json!({}),
                                ) {
                                    Ok(resp) if resp.error.is_none() => {
                                        let ms = t0.elapsed().as_secs_f64() * 1000.0;
                                        let ri = resp
                                            .parameters
                                            .and_then(|v| v.get("info").cloned())
                                            .and_then(|v| serde_json::from_value::<DeviceInfo>(v).ok());
                                        (true, Some((ms * 10.0).round() / 10.0), ri)
                                    }
                                    _ => (false, None, None),
                                }
                            } else {
                                (false, None, None)
                            };
                        let via = match p.transport {
                            PeerTransport::Tailscale => "tailscale",
                            PeerTransport::UsbAdb => "usb-adb",
                        };
                        json!({
                            "hostname": p.hostname,
                            "target": target,
                            "os": p.os,
                            "address": p.address,
                            "via": via,
                            "online": p.online,
                            "connected": connected,
                            "latency_ms": latency_ms,
                            "info": remote_info,
                        })
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .collect()
        });
        let doc = json!({
            "daemon_running": daemon_up,
            "socket": sock.display().to_string(),
            "local": info,
            "peers": peer_rows,
        });
        println!("{}", serde_json::to_string(&doc).unwrap_or_default());
        return Ok(());
    }

    println!("Device:       {} ({})", info.name, info.role);
    println!("Power:        {}", format_battery(&info));
    println!("Daemon:       {}", if daemon_up { "running" } else { "stopped" });
    println!("Socket:       unix:{}", sock.display());
    println!("Capabilities: {}", info.capabilities.join(", "));
    if let Some(act) = info.activity {
        println!("Activity:     {} — {}", act.title, act.uri);
    }

    let online: Vec<_> = peers.iter().filter(|p| !p.is_self && p.online).collect();
    println!("Online peers: {}", online.len());
    for p in online {
        let via = match p.transport {
            PeerTransport::Tailscale => "tailscale",
            PeerTransport::UsbAdb => "usb-adb",
        };
        println!("  - {} ({}, {}, via {})", p.hostname, p.os, p.address, via);
    }
    Ok(())
}

fn cmd_peers(cfg: &BreezewayConfig, probe: bool) -> Result<(), String> {
    let peers = discover_all_peers();
    let visible: Vec<_> = peers.iter().filter(|p| !p.is_self).collect();

    let results: Vec<String> = if probe {
        thread::scope(|s| {
            let handles: Vec<_> = visible
                .iter()
                .map(|p| {
                    let target = resolve_peer_target(&p.hostname, &peers);
                    let online = p.online;
                    let allowed = cfg.is_peer_allowed(&p.hostname);
                    s.spawn(move || {
                        if !online || !allowed {
                            return "-".to_string();
                        }
                        let t0 = Instant::now();
                        match call_peer(&target, cfg, "org.breezeway.Peer.GetInfo", json!({})) {
                            Ok(resp) if resp.error.is_none() => {
                                let ms = t0.elapsed().as_millis();
                                if let Some(info) = resp
                                    .parameters
                                    .and_then(|v| v.get("info").cloned())
                                    .and_then(|v| serde_json::from_value::<DeviceInfo>(v).ok())
                                {
                                    format!("{} · {} ({ms}ms)", info.role, format_battery(&info))
                                } else {
                                    format!("ready ({ms}ms)")
                                }
                            }
                            _ => "-".to_string(),
                        }
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| "-".into()))
                .collect()
        })
    } else {
        vec!["-".to_string(); visible.len()]
    };

    println!(
        "{:<18} {:<10} {:<8} {:<18} {}",
        "PEER", "OS", "STATE", "ADDRESS", "BREEZEWAY"
    );
    for (p, bw_col) in visible.iter().zip(results.iter()) {
        let state = if p.online { "online" } else { "offline" };
        println!(
            "{:<18} {:<10} {:<8} {:<18} {}",
            p.hostname, p.os, state, p.address, bw_col
        );
    }
    Ok(())
}

fn cmd_send(cfg: &BreezewayConfig, item: &str, peer_query: &str) -> Result<(), String> {
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);

    if system::is_safe_uri(item) {
        let resp = call_peer(&target, cfg, "org.breezeway.Peer.OpenUri", json!({ "uri": item }))?;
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

    if let Some(serial) = target.strip_prefix("adb:") {
        let mut cmd = Command::new("adb");
        if !serial.is_empty() {
            cmd.args(["-s", serial]);
        }
        let status = cmd
            .args(["push", item, "/sdcard/Download/"])
            .status()
            .map_err(|e| format!("run adb push: {e}"))?;
        if !status.success() {
            return Err(format!("adb push failed for {}", path.display()));
        }
        println!("Sent {} to {peer_query}:/sdcard/Download/ via USB", path.display());
        return Ok(());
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
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let resp = call_peer(
        &target,
        cfg,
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
    if text.len() > cfg.clipboard_max_bytes {
        return Err(format!(
            "clipboard item ({} bytes) exceeds limit ({} bytes)",
            text.len(),
            cfg.clipboard_max_bytes
        ));
    }
    let origin = system::local_hostname();
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let id = format!("{origin}-{ts}");
    let inline_utf8 = if text.len() <= cfg.clipboard_inline_threshold_bytes {
        Some(text.clone())
    } else {
        None
    };
    let entry = ClipboardEntry {
        id: id.clone(),
        origin,
        mime_types: mimes,
        sha256: system::sha256_hex(text.as_bytes()),
        size_bytes: text.len(),
        ttl_seconds: cfg.clipboard_ttl_seconds,
        inline_utf8,
        sensitive: false,
    };
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(
        &target,
        cfg,
        "org.breezeway.Peer.AnnounceClipboard",
        json!({ "entry": entry }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("AnnounceClipboard failed: {err}"));
    }
    let accepted = resp
        .parameters
        .as_ref()
        .and_then(|v| v.get("accepted"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if accepted {
        println!("Pushed clipboard ({} bytes, id={id}) to {peer_query}", text.len());
    } else {
        let reason = resp
            .parameters
            .as_ref()
            .and_then(|v| v.get("reason"))
            .and_then(Value::as_str)
            .unwrap_or("skipped");
        println!("Clipboard not applied on {peer_query}: {reason}");
    }
    Ok(())
}

fn cmd_clip_pull(cfg: &BreezewayConfig, peer_query: &str, id: &str) -> Result<(), String> {
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(
        &target,
        cfg,
        "org.breezeway.Peer.FetchClipboard",
        json!({ "id": id, "mime_type": "text/plain" }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("FetchClipboard failed: {err}"));
    }
    let b64 = resp
        .parameters
        .and_then(|v| v.get("data_base64").and_then(Value::as_str).map(String::from))
        .ok_or_else(|| "missing data_base64".to_string())?;
    let bytes = BASE64
        .decode(b64)
        .map_err(|e| format!("decode base64: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    print!("{text}");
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
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(&target, cfg, "org.breezeway.Peer.GetInfo", json!({}))?;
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
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);

    // USB/Android peers (`adb:<serial>`): native zero-latency mirroring via stock `scrcpy`.
    if let Some(serial) = target.strip_prefix("adb:") {
        if !enabled {
            let _ = Command::new("pkill")
                .args(["-f", &format!("scrcpy.*{serial}")])
                .status();
            println!("Phone screen mirror stopped for {peer_query}");
            return Ok(());
        }
        if !system::command_exists("scrcpy") {
            return Err("scrcpy not found in PATH (install with: sudo pacman -S scrcpy)".into());
        }
        let mut cmd = if system::command_exists("setsid") {
            let mut c = Command::new("setsid");
            c.args(["-f", "scrcpy"]);
            c
        } else {
            Command::new("scrcpy")
        };
        if !serial.is_empty() {
            cmd.args(["-s", serial]);
        }
        cmd.args([
            "--window-title",
            &format!("Breezeway · {peer_query}"),
            "--max-fps",
            "60",
            "--no-audio",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn scrcpy: {e}"))?;
        println!("Phone screen mirror launched for {peer_query} via scrcpy");
        return Ok(());
    }

    let resp = call_peer(
        &target,
        cfg,
        "org.breezeway.Peer.SetMirror",
        json!({ "enabled": enabled }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("SetMirror failed: {err}"));
    }
    if enabled {
        let remote_ep = resp
            .parameters
            .and_then(|v| v.get("endpoint").and_then(Value::as_str).map(String::from))
            .unwrap_or_else(|| "127.0.0.1:5900".into());
        // Encrypted SSH port-forward (127.0.0.1:15900 -> remote 127.0.0.1:5900) so VNC never
        // needs an open port on the network — works seamlessly over Tailscale or LAN.
        let local_port = 15900u16;
        let dest = match cfg.ssh_user.as_deref() {
            Some(u) if !u.is_empty() && !target.contains('@') => format!("{u}@{target}"),
            _ => target.clone(),
        };
        let mut ssh_fwd = Command::new("ssh");
        ssh_fwd.args([
            "-fN",
            "-o",
            "BatchMode=yes",
            "-o",
            "ExitOnForwardFailure=yes",
            "-L",
            &format!("127.0.0.1:{local_port}:{remote_ep}"),
            &dest,
        ]);
        if let Some(port) = cfg.ssh_port {
            ssh_fwd.args(["-p", &port.to_string()]);
        }
        let _ = ssh_fwd.status();
        let local_ep = format!("127.0.0.1:{local_port}");
        println!("Screen mirror tunneled over SSH at {local_ep} (-> {dest})");

        let viewer = if system::command_exists("wlvncc") {
            Some(("wlvncc", vec!["127.0.0.1".to_string(), local_port.to_string()]))
        } else if system::command_exists("vncviewer") {
            Some(("vncviewer", vec![local_ep]))
        } else {
            None
        };
        if let Some((bin, vargs)) = viewer {
            let mut vc = if system::command_exists("setsid") {
                let mut c = Command::new("setsid");
                c.arg("-f").arg(bin);
                c
            } else {
                Command::new(bin)
            };
            let _ = vc
                .args(&vargs)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    } else {
        let _ = Command::new("pkill")
            .args(["-f", "ssh -fN.*15900:"])
            .status();
        println!("Screen mirror stopped on {peer_query}");
    }
    Ok(())
}

fn cmd_hotspot(
    cfg: &BreezewayConfig,
    peer_query: &str,
    enabled: bool,
    auto_join: bool,
) -> Result<(), String> {
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(
        &target,
        cfg,
        "org.breezeway.Peer.SetHotspot",
        json!({ "enabled": enabled }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("SetHotspot failed: {err}"));
    }
    let ssid = resp
        .parameters
        .as_ref()
        .and_then(|v| v.get("ssid"))
        .and_then(Value::as_str)
        .map(String::from);
    println!(
        "Hotspot {} on {peer_query}{}",
        if enabled { "enabled" } else { "disabled" },
        ssid.as_deref()
            .map(|s| format!(" (SSID: {s})"))
            .unwrap_or_default()
    );
    if enabled && auto_join {
        if let Some(s) = ssid {
            if system::command_exists("nmcli") {
                let _ = Command::new("nmcli")
                    .args(["device", "wifi", "connect", &s])
                    .status();
            }
        }
    }
    Ok(())
}

fn cmd_ble(cfg: &BreezewayConfig, args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str).unwrap_or("status") {
        "status" => {
            let adapter = ble::query_adapter();
            let info = system::read_device_info(cfg, None);
            let raw = ble::encode_beacon(&info, 0);
            let decoded = ble::decode_beacon(&raw).expect("valid beacon");
            println!(
                "Adapter:      {} ({}, powered={})",
                if adapter.available {
                    &adapter.address
                } else {
                    "unavailable"
                },
                adapter.alias,
                adapter.powered
            );
            println!("Service UUID: {}", ble::BREEZEWAY_BLE_SERVICE_UUID);
            println!("Beacon (12B): {}", ble::beacon_to_hex(&raw));
            println!(
                "Fields:       v{} role={} bat={:?} charging={} hotspot={} mirror={} tag={}",
                decoded.version,
                decoded.role,
                decoded.battery_percent,
                decoded.charging,
                decoded.hotspot_ready,
                decoded.mirror_ready,
                decoded.node_tag_hex
            );
            Ok(())
        }
        "scan" => {
            let secs = args
                .get(1)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(4);
            let devs = ble::scan_nearby(secs)?;
            println!(
                "{:<19} {:<24} {:<8} {:<8} {}",
                "ADDRESS", "NAME", "RSSI", "ZONE", "FLAGS"
            );
            for d in devs {
                let rssi_s = d
                    .rssi
                    .map(|r| format!("{r}dBm"))
                    .unwrap_or_else(|| "-".into());
                let mut flags = Vec::new();
                if d.is_breezeway {
                    flags.push("breezeway");
                }
                if d.connected {
                    flags.push("connected");
                } else if d.paired {
                    flags.push("paired");
                }
                println!(
                    "{:<19} {:<24} {:<8} {:<8} {}",
                    d.address,
                    d.name,
                    rssi_s,
                    d.proximity,
                    flags.join(",")
                );
            }
            Ok(())
        }
        other => Err(format!("usage: breezeway ble <status|scan [secs]> (got {other})")),
    }
}

fn cmd_camera(cfg: &BreezewayConfig, peer_query: &str, enabled: bool) -> Result<(), String> {
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(
        &target,
        cfg,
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

fn cmd_apps(cfg: &BreezewayConfig, peer_query: &str) -> Result<(), String> {
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(&target, cfg, "org.breezeway.Peer.ListApps", json!({}))?;
    if let Some(err) = resp.error {
        return Err(format!("ListApps failed: {err}"));
    }
    let apps = resp
        .parameters
        .and_then(|v| v.get("apps").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    for a in apps {
        let id = a.get("id").and_then(Value::as_str).unwrap_or("");
        let kind = a.get("kind").and_then(Value::as_str).unwrap_or("");
        let name = a.get("name").and_then(Value::as_str).unwrap_or("");
        if writeln!(stdout, "{:<10} {:<44} {}", kind, id, name).is_err() {
            break;
        }
    }
    Ok(())
}

fn cmd_launch(cfg: &BreezewayConfig, peer_query: &str, app_id: &str) -> Result<(), String> {
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(
        &target,
        cfg,
        "org.breezeway.Peer.LaunchApp",
        json!({ "app_id": app_id }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("LaunchApp failed: {err}"));
    }
    println!("Launched {app_id} on {peer_query}");
    Ok(())
}

fn cmd_stop(cfg: &BreezewayConfig, peer_query: &str, app_id: &str) -> Result<(), String> {
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(
        &target,
        cfg,
        "org.breezeway.Peer.StopApp",
        json!({ "app_id": app_id }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("StopApp failed: {err}"));
    }
    println!("Stopped {app_id} on {peer_query}");
    Ok(())
}

fn cmd_shot(cfg: &BreezewayConfig, peer_query: &str, out_path: &str) -> Result<(), String> {
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(&target, cfg, "org.breezeway.Peer.ScreenShot", json!({}))?;
    if let Some(err) = resp.error {
        return Err(format!("ScreenShot failed: {err}"));
    }
    let b64 = resp
        .parameters
        .and_then(|v| v.get("png_base64").and_then(Value::as_str).map(String::from))
        .ok_or_else(|| "missing png_base64".to_string())?;
    let bytes = BASE64
        .decode(b64)
        .map_err(|e| format!("decode png_base64: {e}"))?;
    std::fs::write(out_path, &bytes).map_err(|e| format!("write {out_path}: {e}"))?;
    println!("Saved {} ({} bytes) from {peer_query}", out_path, bytes.len());
    Ok(())
}

fn cmd_input(cfg: &BreezewayConfig, args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: breezeway input <peer> <tap x y | swipe x y x2 y2 | text str | key code>".into());
    }
    let peer_query = &args[0];
    let kind = args[1].as_str();
    let params = match kind {
        "tap" if args.len() >= 4 => json!({
            "kind": "tap",
            "x": args[2].parse::<i64>().map_err(|_| "bad x")?,
            "y": args[3].parse::<i64>().map_err(|_| "bad y")?,
        }),
        "swipe" if args.len() >= 6 => json!({
            "kind": "swipe",
            "x": args[2].parse::<i64>().map_err(|_| "bad x")?,
            "y": args[3].parse::<i64>().map_err(|_| "bad y")?,
            "x2": args[4].parse::<i64>().map_err(|_| "bad x2")?,
            "y2": args[5].parse::<i64>().map_err(|_| "bad y2")?,
        }),
        "text" if args.len() >= 3 => json!({ "kind": "text", "text": args[2..].join(" ") }),
        "key" if args.len() >= 3 => json!({ "kind": "key", "key": args[2] }),
        _ => return Err("usage: breezeway input <peer> <tap x y | swipe x y x2 y2 | text str | key code>".into()),
    };
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(&target, cfg, "org.breezeway.Peer.InputAction", params)?;
    if let Some(err) = resp.error {
        return Err(format!("InputAction failed: {err}"));
    }
    Ok(())
}

fn cmd_exec(cfg: &BreezewayConfig, peer_query: &str, command: &str) -> Result<(), String> {
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let resp = call_peer(
        &target,
        cfg,
        "org.breezeway.Peer.Exec",
        json!({ "command": command }),
    )?;
    if let Some(err) = resp.error {
        return Err(format!("Exec failed: {err}"));
    }
    let p = resp.parameters.unwrap_or(Value::Null);
    if let Some(out) = p.get("stdout").and_then(Value::as_str) {
        print!("{out}");
    }
    if let Some(err) = p.get("stderr").and_then(Value::as_str) {
        eprint!("{err}");
    }
    let code = p.get("exit_code").and_then(Value::as_i64).unwrap_or(0);
    if code != 0 {
        std::process::exit(code as i32);
    }
    Ok(())
}

fn cmd_bench(cfg: &BreezewayConfig, peer_query: &str, rounds: usize) -> Result<(), String> {
    let peers = discover_all_peers();
    let target = resolve_peer_target(peer_query, &peers);
    let mut times = Vec::with_capacity(rounds);
    for i in 1..=rounds {
        let t0 = Instant::now();
        let resp = call_peer(&target, cfg, "org.breezeway.Peer.GetInfo", json!({}))?;
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        if let Some(err) = resp.error {
            return Err(format!("round {i} failed: {err}"));
        }
        times.push(ms);
        println!("round {i}/{rounds}: {ms:.1} ms");
    }
    let avg = times.iter().sum::<f64>() / times.len().max(1) as f64;
    let min = times.iter().copied().fold(f64::INFINITY, f64::min);
    println!("summary ({target}): min={min:.1} ms avg={avg:.1} ms");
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
        "status" => cmd_status(&cfg, args.iter().any(|a| a == "--json")),
        "peers" => cmd_peers(&cfg, args.iter().any(|a| a == "--probe")),
        "apps" => {
            if args.len() < 2 {
                Err("usage: breezeway apps <peer>".into())
            } else {
                cmd_apps(&cfg, &args[1])
            }
        }
        "launch" => {
            if args.len() < 3 {
                Err("usage: breezeway launch <peer> <app_id>".into())
            } else {
                cmd_launch(&cfg, &args[1], &args[2])
            }
        }
        "stop" => {
            if args.len() < 3 {
                Err("usage: breezeway stop <peer> <app_id>".into())
            } else {
                cmd_stop(&cfg, &args[1], &args[2])
            }
        }
        "shot" => {
            if args.len() < 2 {
                Err("usage: breezeway shot <peer> [out.png]".into())
            } else {
                let out = args
                    .get(2)
                    .map(String::as_str)
                    .unwrap_or("/tmp/breezeway-shot.png");
                cmd_shot(&cfg, &args[1], out)
            }
        }
        "input" => cmd_input(&cfg, &args[1..]),
        "exec" => {
            if args.len() < 3 {
                Err("usage: breezeway exec <peer> <command>".into())
            } else {
                cmd_exec(&cfg, &args[1], &args[2..].join(" "))
            }
        }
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
        "clip" => match args.get(1).map(String::as_str) {
            Some("push") if args.len() >= 3 => cmd_clip_push(&cfg, &args[2]),
            Some("pull") if args.len() >= 4 => cmd_clip_pull(&cfg, &args[2], &args[3]),
            _ => Err("usage: breezeway clip push <peer> | pull <peer> <id>".into()),
        },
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
                Err("usage: breezeway hotspot <peer> <on|off> [--join]".into())
            } else {
                let enabled = match args[2].as_str() {
                    "on" => true,
                    "off" => false,
                    other => {
                        eprintln!("expected on|off, got {other}");
                        std::process::exit(2);
                    }
                };
                let join = args.iter().any(|a| a == "--join");
                cmd_hotspot(&cfg, &args[1], enabled, join)
            }
        }
        "ble" => cmd_ble(&cfg, &args[1..]),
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
        "bench" => {
            if args.len() < 2 {
                Err("usage: breezeway bench <peer> [rounds]".into())
            } else {
                let rounds = args
                    .get(2)
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(5);
                cmd_bench(&cfg, &args[1], rounds)
            }
        }
        "stdio" => {
            let once = args.iter().any(|a| a == "--once");
            bridge_stdio(&default_socket_path(), once).map_err(|e| format!("breezeway stdio: {e}"))
        }
        other => Err(format!(
            "unknown subcommand: {other} (run `breezeway --help`)"
        )),
    };

    if let Err(e) = res {
        eprintln!("breezeway: {e}");
        std::process::exit(1);
    }
}
