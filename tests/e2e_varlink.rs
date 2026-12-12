use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use breezeway::ble::{classify_rssi, decode_beacon, encode_beacon};
use breezeway::config::BreezewayConfig;
use breezeway::peers::{parse_adb_devices_output, parse_tailscale_status_json, resolve_peer_target};
use breezeway::protocol::{Activity, ClipboardEntry, DeviceInfo};
use breezeway::server::{cleanup_socket, BreezewayServer};
use breezeway::system::{is_safe_uri, is_sensitive_mime, sha256_hex};
use breezeway::transport::call_unix;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_socket(tag: &str) -> PathBuf {
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    PathBuf::from(format!("/tmp/bw-{tag}-{pid}-{nanos}.sock"))
}

#[test]
fn varlink_roundtrip_introspection_clipboard_activity_and_camera() {
    let sock = temp_socket("roundtrip");
    let mut server = BreezewayServer::new(sock.clone(), BreezewayConfig::default());
    server.apply_side_effects = false;
    let listener = server.bind().expect("bind unix socket");
    thread::spawn(move || {
        let _ = server.serve(listener);
    });

    // 1. Standard Varlink service introspection (`varlinkctl info` / `introspect`)
    let info = call_unix(&sock, "org.varlink.service.GetInfo", json!({})).expect("GetInfo");
    assert!(info.error.is_none());
    let ifaces = info.parameters.unwrap()["interfaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert!(ifaces.contains(&"org.breezeway.Peer".to_string()));

    let desc = call_unix(
        &sock,
        "org.varlink.service.GetInterfaceDescription",
        json!({ "interface": "org.breezeway.Peer" }),
    )
    .expect("GetInterfaceDescription");
    assert!(desc.error.is_none());
    assert!(desc.parameters.unwrap()["description"]
        .as_str()
        .unwrap()
        .contains("method AnnounceClipboard"));

    // 2. Device info
    let dev = call_unix(&sock, "org.breezeway.Peer.GetInfo", json!({})).expect("Peer.GetInfo");
    assert!(dev.error.is_none());
    let dev_info: DeviceInfo =
        serde_json::from_value(dev.parameters.unwrap()["info"].clone()).unwrap();
    assert!(!dev_info.name.is_empty());

    // 3. Sensitive clipboard MUST be hard-blocked
    let sensitive_entry = ClipboardEntry {
        id: "c1".into(),
        origin: "phone".into(),
        mime_types: vec!["text/plain".into(), "x-kde-passwordManagerHint".into()],
        sha256: sha256_hex(b"super-secret-password"),
        size_bytes: 21,
        ttl_seconds: 60,
        inline_utf8: Some("super-secret-password".into()),
        sensitive: false,
    };
    let r_sens = call_unix(
        &sock,
        "org.breezeway.Peer.AnnounceClipboard",
        json!({ "entry": sensitive_entry }),
    )
    .expect("AnnounceClipboard sensitive");
    assert_eq!(r_sens.parameters.unwrap()["accepted"], Value::Bool(false));

    // 4. Normal clipboard accepted once, duplicate hash rejected (loop prevention), fetchable
    let payload = "hello from breezeway";
    let entry = ClipboardEntry {
        id: "c2".into(),
        origin: "phone".into(),
        mime_types: vec!["text/plain;charset=utf-8".into()],
        sha256: sha256_hex(payload.as_bytes()),
        size_bytes: payload.len(),
        ttl_seconds: 60,
        inline_utf8: Some(payload.into()),
        sensitive: false,
    };
    let r_ok = call_unix(
        &sock,
        "org.breezeway.Peer.AnnounceClipboard",
        json!({ "entry": entry }),
    )
    .expect("AnnounceClipboard ok");
    assert_eq!(r_ok.parameters.unwrap()["accepted"], Value::Bool(true));

    let r_dup = call_unix(
        &sock,
        "org.breezeway.Peer.AnnounceClipboard",
        json!({ "entry": entry }),
    )
    .expect("AnnounceClipboard dup");
    assert_eq!(r_dup.parameters.unwrap()["accepted"], Value::Bool(false));

    let fetched = call_unix(
        &sock,
        "org.breezeway.Peer.FetchClipboard",
        json!({ "id": "c2", "mime_type": "text/plain" }),
    )
    .expect("FetchClipboard");
    let decoded = BASE64
        .decode(fetched.parameters.unwrap()["data_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(decoded, payload.as_bytes());

    // 5. PublishActivity + GetInfo roundtrip
    let act = Activity {
        id: "a1".into(),
        origin: "phone".into(),
        app_id: "firefox".into(),
        title: "Omarchy".into(),
        uri: "https://omarchy.org".into(),
    };
    let r_act = call_unix(
        &sock,
        "org.breezeway.Peer.PublishActivity",
        json!({ "activity": act }),
    )
    .expect("PublishActivity");
    assert!(r_act.error.is_none());

    let dev2 = call_unix(&sock, "org.breezeway.Peer.GetInfo", json!({})).expect("Peer.GetInfo 2");
    let dev_info2: DeviceInfo =
        serde_json::from_value(dev2.parameters.unwrap()["info"].clone()).unwrap();
    assert_eq!(
        dev_info2.activity.unwrap().uri,
        "https://omarchy.org".to_string()
    );

    // 6. Camera toggle
    let r_cam = call_unix(
        &sock,
        "org.breezeway.Peer.SetCamera",
        json!({ "enabled": true }),
    )
    .expect("SetCamera");
    assert!(r_cam.parameters.unwrap()["endpoint"]
        .as_str()
        .unwrap()
        .starts_with("pipewire://"));

    // 7. OpenUri rejects unsafe schemes
    let r_bad_uri = call_unix(
        &sock,
        "org.breezeway.Peer.OpenUri",
        json!({ "uri": "javascript:alert(1)" }),
    )
    .expect("OpenUri unsafe");
    assert_eq!(
        r_bad_uri.error.as_deref(),
        Some("org.breezeway.Peer.InvalidParameter")
    );

    cleanup_socket(&sock);
}

#[test]
fn tailscale_status_parsing_and_security_helpers() {
    let sample = r#"{
      "BackendState": "Running",
      "Self": {
        "HostName": "morpheus",
        "DNSName": "morpheus.tailnet.ts.net.",
        "TailscaleIPs": ["100.64.0.1"],
        "OS": "linux"
      },
      "Peer": {
        "k1": {
          "HostName": "pong",
          "DNSName": "pong.tailnet.ts.net.",
          "TailscaleIPs": ["100.64.0.2"],
          "OS": "linux",
          "Online": true
        }
      }
    }"#;
    let peers = parse_tailscale_status_json(sample).unwrap();
    assert_eq!(peers.len(), 2);
    assert_eq!(resolve_peer_target("pong", &peers), "pong");
    assert!(is_sensitive_mime(&["x-kde-passwordManagerHint".into()]));
    assert!(!is_sensitive_mime(&["text/plain;charset=utf-8".into()]));
    assert!(is_safe_uri("https://omarchy.org/docs"));
    assert!(!is_safe_uri("file:///etc/passwd"));

    let adb_raw = "List of devices attached\n71846c09               device usb:1-1 product:PongEEA model:A065 device:Pong transport_id:4\n";
    let adb_peers = parse_adb_devices_output(adb_raw);
    assert_eq!(adb_peers.len(), 1);
    assert_eq!(adb_peers[0].hostname, "Pong");
    assert_eq!(resolve_peer_target("pong", &adb_peers), "adb:71846c09");
    assert_eq!(resolve_peer_target("usb", &adb_peers), "adb:71846c09");
}

#[test]
fn ble_beacon_roundtrip_tamper_rejection_and_proximity() {
    let info = DeviceInfo {
        id: "morpheus".into(),
        name: "morpheus".into(),
        role: breezeway::protocol::DeviceRole::Laptop,
        battery_percent: Some(92),
        charging: Some(true),
        signal_percent: None,
        capabilities: vec!["hotspot".into(), "mirror".into()],
        activity: Some(Activity {
            id: "a1".into(),
            origin: "morpheus".into(),
            app_id: "firefox".into(),
            title: "Docs".into(),
            uri: "https://omarchy.org".into(),
        }),
    };
    let mut raw = encode_beacon(&info, 42);
    let dec = decode_beacon(&raw).expect("valid 12B beacon");
    assert_eq!(dec.version, 1);
    assert_eq!(dec.role, breezeway::protocol::DeviceRole::Laptop);
    assert_eq!(dec.battery_percent, Some(92));
    assert!(dec.charging);
    assert!(dec.hotspot_ready);
    assert!(dec.has_activity);
    assert!(dec.mirror_ready);
    assert_eq!(dec.clip_seq, 42);
    assert_eq!(dec.node_tag_hex.len(), 12);

    // Corrupted checksum MUST be rejected
    raw[11] ^= 0xFF;
    assert!(decode_beacon(&raw).is_none());

    assert_eq!(classify_rssi(Some(-48)), "desk");
    assert_eq!(classify_rssi(Some(-65)), "room");
    assert_eq!(classify_rssi(Some(-84)), "far");
    assert_eq!(classify_rssi(None), "unknown");
}
