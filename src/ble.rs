use crate::protocol::{DeviceInfo, DeviceRole};
use crate::system::sha256_hex;
use serde::{Deserialize, Serialize};
use std::process::Command;

/// Distinct 128-bit GATT / Advertisement Service UUID for Breezeway BLE beacons.
pub const BREEZEWAY_BLE_SERVICE_UUID: &str = "b7ee2e00-0001-4000-8000-000000000001";
pub const BEACON_VERSION: u8 = 1;
pub const BEACON_LEN: usize = 12;

pub const FLAG_CHARGING: u8 = 1 << 2;
pub const FLAG_HOTSPOT_READY: u8 = 1 << 3;
pub const FLAG_HAS_ACTIVITY: u8 = 1 << 4;
pub const FLAG_MIRROR_READY: u8 = 1 << 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleBeacon {
    pub version: u8,
    pub role: DeviceRole,
    pub charging: bool,
    pub hotspot_ready: bool,
    pub has_activity: bool,
    pub mirror_ready: bool,
    pub battery_percent: Option<u8>,
    pub clip_seq: u8,
    pub node_tag_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleAdapterStatus {
    pub available: bool,
    pub powered: bool,
    pub address: String,
    pub alias: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleNearbyDevice {
    pub address: String,
    pub name: String,
    pub rssi: Option<i32>,
    pub proximity: String,
    pub paired: bool,
    pub connected: bool,
    pub is_breezeway: bool,
}

pub fn classify_rssi(rssi: Option<i32>) -> &'static str {
    match rssi {
        Some(r) if r >= -55 => "desk",
        Some(r) if r >= -72 => "room",
        Some(_) => "far",
        None => "unknown",
    }
}

fn beacon_checksum(payload_10: &[u8]) -> [u8; 2] {
    let mut a: u8 = 0x5A;
    let mut b: u8 = 0xA5;
    for &byte in payload_10 {
        a = a.wrapping_add(byte).rotate_left(1);
        b ^= a.wrapping_mul(31);
    }
    [a, b]
}

/// Encodes a 12-byte zero-PII BLE beacon payload (version, role+flags, battery, clip_seq,
/// 6-byte truncated SHA-256 node tag, 2-byte integrity checksum).
pub fn encode_beacon(info: &DeviceInfo, clip_seq: u8) -> [u8; BEACON_LEN] {
    let role_bits: u8 = match info.role {
        DeviceRole::Desktop => 0,
        DeviceRole::Laptop => 1,
        DeviceRole::Phone => 2,
    };
    let mut flags = role_bits;
    if info.charging == Some(true) {
        flags |= FLAG_CHARGING;
    }
    if info.capabilities.iter().any(|c| c == "hotspot") {
        flags |= FLAG_HOTSPOT_READY;
    }
    if info.activity.is_some() {
        flags |= FLAG_HAS_ACTIVITY;
    }
    if info.capabilities.iter().any(|c| c == "mirror") {
        flags |= FLAG_MIRROR_READY;
    }

    let bat: u8 = info
        .battery_percent
        .and_then(|v| u8::try_from(v.clamp(0, 100)).ok())
        .unwrap_or(255);

    let hash_hex = sha256_hex(info.id.as_bytes());
    let mut out = [0u8; BEACON_LEN];
    out[0] = BEACON_VERSION;
    out[1] = flags;
    out[2] = bat;
    out[3] = clip_seq;
    for i in 0..6 {
        let byte = u8::from_str_radix(&hash_hex[i * 2..i * 2 + 2], 16).unwrap_or(0);
        out[4 + i] = byte;
    }
    let csum = beacon_checksum(&out[0..10]);
    out[10] = csum[0];
    out[11] = csum[1];
    out
}

pub fn decode_beacon(raw: &[u8]) -> Option<BleBeacon> {
    if raw.len() != BEACON_LEN || raw[0] != BEACON_VERSION {
        return None;
    }
    if beacon_checksum(&raw[0..10]) != [raw[10], raw[11]] {
        return None;
    }
    let flags = raw[1];
    let role = match flags & 0x03 {
        0 => DeviceRole::Desktop,
        1 => DeviceRole::Laptop,
        2 => DeviceRole::Phone,
        _ => return None,
    };
    let battery_percent = if raw[2] <= 100 { Some(raw[2]) } else { None };
    let mut node_tag_hex = String::with_capacity(12);
    for b in &raw[4..10] {
        node_tag_hex.push_str(&format!("{b:02x}"));
    }
    Some(BleBeacon {
        version: raw[0],
        role,
        charging: (flags & FLAG_CHARGING) != 0,
        hotspot_ready: (flags & FLAG_HOTSPOT_READY) != 0,
        has_activity: (flags & FLAG_HAS_ACTIVITY) != 0,
        mirror_ready: (flags & FLAG_MIRROR_READY) != 0,
        battery_percent,
        clip_seq: raw[3],
        node_tag_hex,
    })
}

pub fn beacon_to_hex(raw: &[u8; BEACON_LEN]) -> String {
    let mut s = String::with_capacity(BEACON_LEN * 2);
    for b in raw {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Queries the local BlueZ adapter via stock `bluetoothctl show`.
pub fn query_adapter() -> BleAdapterStatus {
    let Ok(out) = Command::new("bluetoothctl").arg("show").output() else {
        return BleAdapterStatus {
            available: false,
            powered: false,
            address: String::new(),
            alias: String::new(),
        };
    };
    if !out.status.success() {
        return BleAdapterStatus {
            available: false,
            powered: false,
            address: String::new(),
            alias: String::new(),
        };
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut address = String::new();
    let mut alias = String::new();
    let mut powered = false;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Controller ") {
            if let Some(addr) = rest.split_whitespace().next() {
                address = addr.to_string();
            }
        } else if let Some(v) = t.strip_prefix("Powered:") {
            powered = v.trim() == "yes";
        } else if let Some(v) = t.strip_prefix("Alias:") {
            alias = v.trim().to_string();
        }
    }
    BleAdapterStatus {
        available: !address.is_empty(),
        powered,
        address,
        alias,
    }
}

/// Performs a bounded BlueZ BLE scan and returns discovered/known devices with live RSSI
/// proximity classification (`desk` / `room` / `far`).
pub fn scan_nearby(duration_secs: u64) -> Result<Vec<BleNearbyDevice>, String> {
    let secs = duration_secs.clamp(1, 15);
    let _ = Command::new("bluetoothctl")
        .args(["--timeout", &secs.to_string(), "scan", "le"])
        .output();

    let devs_out = Command::new("bluetoothctl")
        .arg("devices")
        .output()
        .map_err(|e| format!("run bluetoothctl devices: {e}"))?;
    if !devs_out.status.success() {
        return Err(String::from_utf8_lossy(&devs_out.stderr).trim().to_string());
    }

    let mut devices = Vec::new();
    for line in String::from_utf8_lossy(&devs_out.stdout).lines() {
        let Some(rest) = line.trim().strip_prefix("Device ") else {
            continue;
        };
        let mut parts = rest.splitn(2, ' ');
        let Some(addr) = parts.next() else { continue };
        let name = parts.next().unwrap_or(addr).trim().to_string();

        let info_out = Command::new("bluetoothctl").args(["info", addr]).output();
        let mut rssi: Option<i32> = None;
        let mut paired = false;
        let mut connected = false;
        let mut is_breezeway = false;

        if let Ok(io) = info_out {
            if io.status.success() {
                let txt = String::from_utf8_lossy(&io.stdout);
                for l in txt.lines() {
                    let lt = l.trim();
                    if let Some(v) = lt.strip_prefix("RSSI:") {
                        // Format: `0xffffffc6 (-58)` or `-58`
                        if let Some(start) = v.find('(') {
                            if let Some(end) = v[start + 1..].find(')') {
                                rssi = v[start + 1..start + 1 + end].trim().parse::<i32>().ok();
                            }
                        } else {
                            rssi = v.trim().parse::<i32>().ok();
                        }
                    } else if let Some(v) = lt.strip_prefix("Paired:") {
                        paired = v.trim() == "yes";
                    } else if let Some(v) = lt.strip_prefix("Connected:") {
                        connected = v.trim() == "yes";
                    } else if lt.to_ascii_lowercase().contains(BREEZEWAY_BLE_SERVICE_UUID) {
                        is_breezeway = true;
                    }
                }
            }
        }

        if rssi.is_some() || paired || connected || is_breezeway {
            devices.push(BleNearbyDevice {
                address: addr.to_string(),
                name,
                rssi,
                proximity: classify_rssi(rssi).to_string(),
                paired,
                connected,
                is_breezeway,
            });
        }
    }

    devices.sort_by(|a, b| {
        b.is_breezeway
            .cmp(&a.is_breezeway)
            .then_with(|| b.rssi.unwrap_or(-999).cmp(&a.rssi.unwrap_or(-999)))
    });
    Ok(devices)
}
