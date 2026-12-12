use crate::config::BreezewayConfig;
use crate::protocol::{
    read_varlink_frame, write_varlink_frame, Activity, ClipboardEntry, VarlinkRequest,
    VarlinkResponse, ORG_BREEZEWAY_PEER_IDL, ORG_BREEZEWAY_PEER_INTERFACE,
};
use crate::system;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::BufReader;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{SocketAddr as UnixSocketAddr, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug)]
struct CachedClipboard {
    data: Vec<u8>,
    expires_at: Instant,
}

#[derive(Debug, Default)]
pub struct BreezewayState {
    pub last_clip_sha256: Option<String>,
    pub last_clip_origin: Option<String>,
    pub last_clip_at: Option<Instant>,
    pub clip_seq: u8,
    pub activity: Option<Activity>,
    pub camera_active: bool,
    clip_cache: HashMap<String, CachedClipboard>,
}

impl BreezewayState {
    pub fn store_clip(&mut self, id: String, data: Vec<u8>, ttl_seconds: u64) {
        let now = Instant::now();
        self.clip_cache.retain(|_, v| v.expires_at > now);
        self.clip_cache.insert(
            id,
            CachedClipboard {
                data,
                expires_at: now + Duration::from_secs(ttl_seconds.max(1)),
            },
        );
    }

    pub fn fetch_clip(&mut self, id: &str) -> Option<Vec<u8>> {
        let now = Instant::now();
        self.clip_cache.retain(|_, v| v.expires_at > now);
        self.clip_cache.get(id).map(|c| c.data.clone())
    }
}

pub struct BreezewayServer {
    pub socket_path: PathBuf,
    pub config: Arc<BreezewayConfig>,
    pub state: Arc<Mutex<BreezewayState>>,
    pub apply_side_effects: bool,
}

impl BreezewayServer {
    pub fn new(socket_path: PathBuf, config: BreezewayConfig) -> Self {
        Self {
            socket_path,
            config: Arc::new(config),
            state: Arc::new(Mutex::new(BreezewayState::default())),
            apply_side_effects: true,
        }
    }

    pub fn bind(&self) -> Result<UnixListener, String> {
        if let Some(parent) = self.socket_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
        if self.socket_path.exists() {
            let _ = fs::remove_file(&self.socket_path);
        }
        match UnixListener::bind(&self.socket_path) {
            Ok(listener) => {
                let _ = fs::set_permissions(&self.socket_path, fs::Permissions::from_mode(0o600));
                Ok(listener)
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                let addr = UnixSocketAddr::from_abstract_name(b"org.breezeway.Peer")
                    .map_err(|ae| format!("abstract socket addr: {ae}"))?;
                UnixListener::bind_addr(&addr)
                    .map_err(|be| format!("bind @org.breezeway.Peer: {be}"))
            }
            Err(e) => Err(format!("bind {}: {e}", self.socket_path.display())),
        }
    }

    pub fn serve(&self, listener: UnixListener) -> Result<(), String> {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            let cfg = self.config.clone();
            let state = self.state.clone();
            let side_effects = self.apply_side_effects;
            thread::spawn(move || {
                handle_client(stream, &cfg, &state, side_effects);
            });
        }
        Ok(())
    }
}

pub fn dispatch_request(
    req: &VarlinkRequest,
    cfg: &BreezewayConfig,
    state: &Arc<Mutex<BreezewayState>>,
    apply_side_effects: bool,
) -> VarlinkResponse {
    match req.method.as_str() {
        "org.varlink.service.GetInfo" => VarlinkResponse::ok(json!({
            "vendor": "Breezeway",
            "product": "breezeway",
            "version": env!("CARGO_PKG_VERSION"),
            "url": "https://github.com/fbalazsy/breezeway",
            "interfaces": ["org.varlink.service", ORG_BREEZEWAY_PEER_INTERFACE]
        })),
        "org.varlink.service.GetInterfaceDescription" => {
            let iface = req
                .parameters
                .get("interface")
                .and_then(Value::as_str)
                .unwrap_or("");
            if iface == ORG_BREEZEWAY_PEER_INTERFACE {
                VarlinkResponse::ok(json!({ "description": ORG_BREEZEWAY_PEER_IDL }))
            } else {
                VarlinkResponse::err(
                    "org.varlink.service.InterfaceNotFound",
                    json!({ "interface": iface }),
                )
            }
        }
        "org.breezeway.Peer.GetInfo" => {
            let activity = state.lock().ok().and_then(|s| s.activity.clone());
            let info = system::read_device_info(cfg, activity);
            VarlinkResponse::ok(json!({ "info": info }))
        }
        "org.breezeway.Peer.AnnounceClipboard" => {
            if !cfg.clipboard {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.FeatureDisabled",
                    json!({ "feature": "clipboard" }),
                );
            }
            let entry: ClipboardEntry = match req
                .parameters
                .get("entry")
                .cloned()
                .ok_or_else(|| "missing entry".to_string())
                .and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
            {
                Ok(e) => e,
                Err(_) => {
                    return VarlinkResponse::err(
                        "org.breezeway.Peer.InvalidParameter",
                        json!({ "parameter": "entry" }),
                    );
                }
            };
            if entry.sensitive || system::is_sensitive_mime(&entry.mime_types) {
                return VarlinkResponse::ok(json!({
                    "accepted": false,
                    "reason": "sensitive clipboard item blocked"
                }));
            }
            let mut st = state.lock().unwrap();
            if st.last_clip_sha256.as_deref() == Some(entry.sha256.as_str()) {
                return VarlinkResponse::ok(json!({
                    "accepted": false,
                    "reason": "duplicate clipboard hash"
                }));
            }
            if let Some(ref text) = entry.inline_utf8 {
                if text.len() > cfg.clipboard_max_bytes {
                    return VarlinkResponse::ok(json!({
                        "accepted": false,
                        "reason": "inline payload exceeds max size"
                    }));
                }
                if apply_side_effects {
                    if let Err(e) = system::wl_write_text(text) {
                        return VarlinkResponse::err(
                            "org.breezeway.Peer.CommandFailed",
                            json!({ "message": e }),
                        );
                    }
                }
                st.store_clip(
                    entry.id.clone(),
                    text.as_bytes().to_vec(),
                    entry.ttl_seconds.min(cfg.clipboard_ttl_seconds),
                );
            }
            st.last_clip_sha256 = Some(entry.sha256);
            st.last_clip_origin = Some(entry.origin);
            st.last_clip_at = Some(Instant::now());
            st.clip_seq = st.clip_seq.wrapping_add(1);
            VarlinkResponse::ok(json!({ "accepted": true, "reason": Value::Null }))
        }
        "org.breezeway.Peer.FetchClipboard" => {
            let id = req
                .parameters
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("");
            if id.is_empty() {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.InvalidParameter",
                    json!({ "parameter": "id" }),
                );
            }
            let mut st = state.lock().unwrap();
            match st.fetch_clip(id) {
                Some(bytes) => VarlinkResponse::ok(json!({
                    "data_base64": BASE64.encode(bytes)
                })),
                None => VarlinkResponse::err("org.breezeway.Peer.NotFound", json!({ "id": id })),
            }
        }
        "org.breezeway.Peer.PushNotification" => {
            if !cfg.notifications {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.FeatureDisabled",
                    json!({ "feature": "notifications" }),
                );
            }
            let app = req
                .parameters
                .get("app")
                .and_then(Value::as_str)
                .unwrap_or("Breezeway");
            let summary = req
                .parameters
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or("");
            let body = req
                .parameters
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("");
            if summary.is_empty() {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.InvalidParameter",
                    json!({ "parameter": "summary" }),
                );
            }
            if apply_side_effects {
                if let Err(e) = system::send_notification(app, summary, body) {
                    return VarlinkResponse::err(
                        "org.breezeway.Peer.CommandFailed",
                        json!({ "message": e }),
                    );
                }
            }
            VarlinkResponse::ok(json!({}))
        }
        "org.breezeway.Peer.PublishActivity" => {
            let activity: Option<Activity> = match req.parameters.get("activity") {
                None | Some(Value::Null) => None,
                Some(v) => match serde_json::from_value(v.clone()) {
                    Ok(a) => Some(a),
                    Err(_) => {
                        return VarlinkResponse::err(
                            "org.breezeway.Peer.InvalidParameter",
                            json!({ "parameter": "activity" }),
                        );
                    }
                },
            };
            state.lock().unwrap().activity = activity;
            VarlinkResponse::ok(json!({}))
        }
        "org.breezeway.Peer.OpenUri" => {
            let uri = req
                .parameters
                .get("uri")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !system::is_safe_uri(uri) {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.InvalidParameter",
                    json!({ "parameter": "uri" }),
                );
            }
            if apply_side_effects {
                if let Err(e) = system::open_uri(uri) {
                    return VarlinkResponse::err(
                        "org.breezeway.Peer.CommandFailed",
                        json!({ "message": e }),
                    );
                }
            }
            VarlinkResponse::ok(json!({}))
        }
        "org.breezeway.Peer.SetMirror" => {
            if !cfg.mirror {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.FeatureDisabled",
                    json!({ "feature": "mirror" }),
                );
            }
            let enabled = req
                .parameters
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !apply_side_effects {
                let endpoint = if enabled {
                    Some(format!("{}:5900", system::local_hostname()))
                } else {
                    None
                };
                return VarlinkResponse::ok(json!({ "endpoint": endpoint }));
            }
            match system::toggle_mirror(enabled) {
                Ok(endpoint) => VarlinkResponse::ok(json!({ "endpoint": endpoint })),
                Err(e) => {
                    VarlinkResponse::err("org.breezeway.Peer.CommandFailed", json!({ "message": e }))
                }
            }
        }
        "org.breezeway.Peer.SetHotspot" => {
            if !cfg.hotspot {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.FeatureDisabled",
                    json!({ "feature": "hotspot" }),
                );
            }
            let enabled = req
                .parameters
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !apply_side_effects {
                return VarlinkResponse::ok(json!({
                    "active": enabled,
                    "ssid": if enabled { Some(system::local_hostname()) } else { None }
                }));
            }
            match system::toggle_hotspot(enabled) {
                Ok((active, ssid)) => VarlinkResponse::ok(json!({ "active": active, "ssid": ssid })),
                Err(e) => {
                    VarlinkResponse::err("org.breezeway.Peer.CommandFailed", json!({ "message": e }))
                }
            }
        }
        "org.breezeway.Peer.SetCamera" => {
            if !cfg.camera {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.FeatureDisabled",
                    json!({ "feature": "camera" }),
                );
            }
            let enabled = req
                .parameters
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            state.lock().unwrap().camera_active = enabled;
            let endpoint = if enabled {
                Some(format!("pipewire://{}/camera", system::local_hostname()))
            } else {
                None
            };
            VarlinkResponse::ok(json!({ "endpoint": endpoint }))
        }
        "org.breezeway.Peer.ListApps" => {
            if !apply_side_effects {
                return VarlinkResponse::ok(json!({ "apps": [] }));
            }
            match system::list_apps() {
                Ok(apps) => VarlinkResponse::ok(json!({ "apps": apps })),
                Err(e) => {
                    VarlinkResponse::err("org.breezeway.Peer.CommandFailed", json!({ "message": e }))
                }
            }
        }
        "org.breezeway.Peer.LaunchApp" => {
            let app_id = req
                .parameters
                .get("app_id")
                .and_then(Value::as_str)
                .unwrap_or("");
            if app_id.is_empty() {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.InvalidParameter",
                    json!({ "parameter": "app_id" }),
                );
            }
            if !apply_side_effects {
                return VarlinkResponse::ok(json!({}));
            }
            match system::launch_app(app_id) {
                Ok(()) => VarlinkResponse::ok(json!({})),
                Err(e) => {
                    VarlinkResponse::err("org.breezeway.Peer.CommandFailed", json!({ "message": e }))
                }
            }
        }
        "org.breezeway.Peer.StopApp" => {
            let app_id = req
                .parameters
                .get("app_id")
                .and_then(Value::as_str)
                .unwrap_or("");
            if app_id.is_empty() {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.InvalidParameter",
                    json!({ "parameter": "app_id" }),
                );
            }
            if !apply_side_effects {
                return VarlinkResponse::ok(json!({}));
            }
            match system::stop_app(app_id) {
                Ok(()) => VarlinkResponse::ok(json!({})),
                Err(e) => {
                    VarlinkResponse::err("org.breezeway.Peer.CommandFailed", json!({ "message": e }))
                }
            }
        }
        "org.breezeway.Peer.ScreenShot" => {
            if !apply_side_effects {
                return VarlinkResponse::ok(json!({ "png_base64": "" }));
            }
            match system::take_screenshot_png() {
                Ok(bytes) => VarlinkResponse::ok(json!({ "png_base64": BASE64.encode(bytes) })),
                Err(e) => {
                    VarlinkResponse::err("org.breezeway.Peer.CommandFailed", json!({ "message": e }))
                }
            }
        }
        "org.breezeway.Peer.InputAction" => {
            let kind = req
                .parameters
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("");
            if kind.is_empty() {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.InvalidParameter",
                    json!({ "parameter": "kind" }),
                );
            }
            if !apply_side_effects {
                return VarlinkResponse::ok(json!({}));
            }
            let x = req.parameters.get("x").and_then(Value::as_i64);
            let y = req.parameters.get("y").and_then(Value::as_i64);
            let x2 = req.parameters.get("x2").and_then(Value::as_i64);
            let y2 = req.parameters.get("y2").and_then(Value::as_i64);
            let text = req.parameters.get("text").and_then(Value::as_str);
            let key = req.parameters.get("key").and_then(Value::as_str);
            match system::input_action(kind, x, y, x2, y2, text, key) {
                Ok(()) => VarlinkResponse::ok(json!({})),
                Err(e) => {
                    VarlinkResponse::err("org.breezeway.Peer.CommandFailed", json!({ "message": e }))
                }
            }
        }
        "org.breezeway.Peer.Exec" => {
            let command = req
                .parameters
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("");
            if command.is_empty() {
                return VarlinkResponse::err(
                    "org.breezeway.Peer.InvalidParameter",
                    json!({ "parameter": "command" }),
                );
            }
            if !apply_side_effects {
                return VarlinkResponse::ok(json!({ "exit_code": 0, "stdout": "", "stderr": "" }));
            }
            match system::exec_command(command) {
                Ok((exit_code, stdout, stderr)) => VarlinkResponse::ok(json!({
                    "exit_code": exit_code,
                    "stdout": stdout,
                    "stderr": stderr
                })),
                Err(e) => {
                    VarlinkResponse::err("org.breezeway.Peer.CommandFailed", json!({ "message": e }))
                }
            }
        }
        other => VarlinkResponse::err(
            "org.varlink.service.MethodNotFound",
            json!({ "method": other }),
        ),
    }
}

fn handle_client(
    stream: UnixStream,
    cfg: &BreezewayConfig,
    state: &Arc<Mutex<BreezewayState>>,
    apply_side_effects: bool,
) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    while let Ok(Some(raw)) = read_varlink_frame(&mut reader) {
        let resp = match serde_json::from_slice::<VarlinkRequest>(&raw) {
            Ok(req) => {
                let oneway = req.oneway;
                let r = dispatch_request(&req, cfg, state, apply_side_effects);
                if oneway {
                    continue;
                }
                r
            }
            Err(_) => VarlinkResponse::err("org.varlink.service.InvalidParameter", json!({})),
        };
        if write_varlink_frame(&mut writer, &resp).is_err() {
            break;
        }
    }
}

pub fn cleanup_socket(path: &Path) {
    let _ = fs::remove_file(path);
}
