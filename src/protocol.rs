use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, BufRead, Write};

pub const ORG_BREEZEWAY_PEER_INTERFACE: &str = "org.breezeway.Peer";
pub const ORG_BREEZEWAY_PEER_IDL: &str = include_str!("../spec/org.breezeway.Peer.varlink");
pub const MAX_VARLINK_FRAME_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceRole {
    Desktop,
    Laptop,
    Phone,
}

impl std::fmt::Display for DeviceRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeviceRole::Desktop => write!(f, "desktop"),
            DeviceRole::Laptop => write!(f, "laptop"),
            DeviceRole::Phone => write!(f, "phone"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub id: String,
    pub origin: String,
    pub app_id: String,
    pub title: String,
    pub uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub role: DeviceRole,
    pub battery_percent: Option<i64>,
    pub charging: Option<bool>,
    pub signal_percent: Option<i64>,
    pub capabilities: Vec<String>,
    pub activity: Option<Activity>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: String,
    pub origin: String,
    pub mime_types: Vec<String>,
    pub sha256: String,
    pub size_bytes: usize,
    pub ttl_seconds: u64,
    pub inline_utf8: Option<String>,
    pub sensitive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VarlinkRequest {
    pub method: String,
    #[serde(default)]
    pub parameters: Value,
    #[serde(default)]
    pub oneway: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VarlinkResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl VarlinkResponse {
    pub fn ok(parameters: Value) -> Self {
        Self {
            parameters: Some(parameters),
            error: None,
        }
    }

    pub fn err(name: impl Into<String>, parameters: Value) -> Self {
        Self {
            parameters: Some(parameters),
            error: Some(name.into()),
        }
    }
}

/// Reads a single NUL-terminated Varlink JSON message. Returns `Ok(None)` on clean EOF.
pub fn read_varlink_frame<R: BufRead>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut buf = Vec::new();
    let n = reader.read_until(0u8, &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > MAX_VARLINK_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "varlink frame exceeds max size",
        ));
    }
    if buf.last() == Some(&0u8) {
        buf.pop();
    }
    Ok(Some(buf))
}

/// Writes a single NUL-terminated Varlink JSON message.
pub fn write_varlink_frame<W: Write, T: Serialize>(writer: &mut W, msg: &T) -> io::Result<()> {
    let mut bytes =
        serde_json::to_vec(msg).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    bytes.push(0u8);
    writer.write_all(&bytes)?;
    writer.flush()
}
