use crate::config::{runtime_dir, BreezewayConfig};
use crate::protocol::{read_varlink_frame, write_varlink_frame, VarlinkRequest, VarlinkResponse};
use serde_json::Value;
use std::fs;
use std::io::{self, BufReader, Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{SocketAddr as UnixSocketAddr, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

fn connect_unix_or_abstract(socket: &Path) -> io::Result<UnixStream> {
    match UnixStream::connect(socket) {
        Ok(s) => Ok(s),
        Err(first_err) => {
            if let Ok(addr) = UnixSocketAddr::from_abstract_name(b"org.breezeway.Peer") {
                if let Ok(s) = UnixStream::connect_addr(&addr) {
                    return Ok(s);
                }
            }
            Err(first_err)
        }
    }
}

/// Calls a Varlink method on a local `AF_UNIX` socket (with abstract-namespace fallback).
pub fn call_unix(socket: &Path, method: &str, parameters: Value) -> Result<VarlinkResponse, String> {
    let stream = connect_unix_or_abstract(socket)
        .map_err(|e| format!("connect {}: {e}", socket.display()))?;
    let mut writer = stream
        .try_clone()
        .map_err(|e| format!("clone unix stream: {e}"))?;
    let mut reader = BufReader::new(stream);

    let req = VarlinkRequest {
        method: method.to_string(),
        parameters,
        oneway: false,
    };
    write_varlink_frame(&mut writer, &req).map_err(|e| format!("write varlink request: {e}"))?;

    let raw = read_varlink_frame(&mut reader)
        .map_err(|e| format!("read varlink response: {e}"))?
        .ok_or_else(|| "peer closed connection without response".to_string())?;
    serde_json::from_slice(&raw).map_err(|e| format!("decode varlink response: {e}"))
}

fn call_child_varlink(
    mut cmd: Command,
    label: &str,
    method: &str,
    parameters: Value,
) -> Result<VarlinkResponse, String> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn {label}: {e}"))?;

    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| format!("missing stdin for {label}"))?;
        let req = VarlinkRequest {
            method: method.to_string(),
            parameters,
            oneway: false,
        };
        write_varlink_frame(&mut stdin, &req)
            .map_err(|e| format!("write varlink request to {label}: {e}"))?;
    }

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| format!("missing stdout for {label}"))?;
    let mut reader = BufReader::new(stdout);
    let raw = read_varlink_frame(&mut reader)
        .map_err(|e| format!("read varlink response from {label}: {e}"))?;

    if let Some(bytes) = raw {
        let _ = child.kill();
        let _ = child.wait();
        return serde_json::from_slice(&bytes)
            .map_err(|e| format!("decode varlink response from {label}: {e}"));
    }

    // Do NOT use `wait_with_output()` here: OpenSSH ControlPersist spawns a background master
    // that may keep the inherited stderr pipe open for ControlPersist seconds.
    let status = child
        .wait()
        .map_err(|e| format!("wait {label}: {e}"))?;
    Err(format!("{label} failed (exit {status})"))
}

/// Calls a Varlink method on a remote peer over stock OpenSSH with ControlMaster multiplexing
/// (`ControlMaster=auto`, `ControlPersist=<N>`) for ~5 ms warm RPC latency.
pub fn call_ssh(
    target: &str,
    cfg: &BreezewayConfig,
    method: &str,
    parameters: Value,
) -> Result<VarlinkResponse, String> {
    let dest = match cfg.ssh_user.as_deref() {
        Some(u) if !u.is_empty() && !target.contains('@') => format!("{u}@{target}"),
        _ => target.to_string(),
    };
    let rt = runtime_dir();
    let _ = fs::create_dir_all(&rt);
    let _ = fs::set_permissions(&rt, fs::Permissions::from_mode(0o700));
    let ctl_path = rt.join("ssh-%C");

    let mut cmd = Command::new("ssh");
    cmd.args([
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=5",
        "-o",
        "StrictHostKeyChecking=accept-new",
        "-o",
        "ControlMaster=auto",
        "-o",
        &format!("ControlPersist={}", cfg.ssh_control_persist_seconds),
        "-o",
        &format!("ControlPath={}", ctl_path.display()),
        "-o",
        "Compression=no",
    ]);
    if let Some(port) = cfg.ssh_port {
        cmd.args(["-p", &port.to_string()]);
    }
    cmd.args([&dest, "breezeway", "stdio", "--once"]);
    call_child_varlink(cmd, &format!("ssh {dest}"), method, parameters)
}

/// Calls a Varlink method on a USB-connected phone via zero-fork `adb forward`
/// (`localfilesystem:<runtime>/adb-<serial>.sock` -> `localabstract:org.breezeway.Peer`).
/// Sub-millisecond latency once forwarded, zero per-RPC process spawn.
pub fn call_adb(
    serial: Option<&str>,
    method: &str,
    parameters: Value,
) -> Result<VarlinkResponse, String> {
    let rt = runtime_dir();
    let _ = fs::create_dir_all(&rt);
    let _ = fs::set_permissions(&rt, fs::Permissions::from_mode(0o700));
    let key = serial.filter(|s| !s.is_empty()).unwrap_or("default");
    let fwd_sock = rt.join(format!("adb-{key}.sock"));

    if fwd_sock.exists() {
        if let Ok(resp) = call_unix(&fwd_sock, method, parameters.clone()) {
            return Ok(resp);
        }
        let _ = fs::remove_file(&fwd_sock);
    }

    // Clear any stale adb forward entry so `adb forward` always recreates the socket file.
    let mut rm_cmd = Command::new("adb");
    if let Some(s) = serial {
        if !s.is_empty() {
            rm_cmd.args(["-s", s]);
        }
    }
    let _ = rm_cmd
        .args(["forward", "--remove", &format!("localfilesystem:{}", fwd_sock.display())])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    let mut cmd = Command::new("adb");
    if let Some(s) = serial {
        if !s.is_empty() {
            cmd.args(["-s", s]);
        }
    }
    let out = cmd
        .args([
            "forward",
            &format!("localfilesystem:{}", fwd_sock.display()),
            "localabstract:org.breezeway.Peer",
        ])
        .output()
        .map_err(|e| format!("run adb forward: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("adb forward failed: {}", stderr.trim()));
    }
    match call_unix(&fwd_sock, method, parameters.clone()) {
        Ok(resp) => Ok(resp),
        Err(_) => {
            // Auto-start daemon on the USB phone if binary is deployed there (survives replug/reboot).
            let mut wake = Command::new("adb");
            if let Some(s) = serial {
                if !s.is_empty() {
                    wake.args(["-s", s]);
                }
            }
            let _ = wake
                .args([
                    "shell",
                    "if [ -x /data/local/tmp/breezeway ]; then setsid /data/local/tmp/breezeway daemon --no-clip-watch >/data/local/tmp/breezeway.log 2>&1 </dev/null & fi",
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            thread::sleep(std::time::Duration::from_millis(250));
            call_unix(&fwd_sock, method, parameters)
        }
    }
}

/// Unified peer RPC dispatcher: routes `adb:<serial>` over USB ADB and everything else over
/// multiplexed OpenSSH.
pub fn call_peer(
    target: &str,
    cfg: &BreezewayConfig,
    method: &str,
    parameters: Value,
) -> Result<VarlinkResponse, String> {
    if let Some(serial) = target.strip_prefix("adb:") {
        call_adb(Some(serial), method, parameters)
    } else if target == "adb" {
        call_adb(None, method, parameters)
    } else {
        call_ssh(target, cfg, method, parameters)
    }
}

/// Bridges stdin/stdout directly to the local `breezeway daemon` `AF_UNIX` Varlink socket.
/// When `once` is true, forwards exactly one NUL-terminated Varlink request/response and exits
/// cleanly (prevents hangs on transports like `adb exec-out` that do not propagate stdin EOF).
pub fn bridge_stdio(socket: &Path, once: bool) -> io::Result<()> {
    let mut sock_w = connect_unix_or_abstract(socket)?;
    let sock_r = sock_w.try_clone()?;

    if once {
        let mut stdin_r = BufReader::new(io::stdin().lock());
        let Some(req) = read_varlink_frame(&mut stdin_r)? else {
            return Ok(());
        };
        sock_w.write_all(&req)?;
        sock_w.write_all(&[0u8])?;
        sock_w.flush()?;

        let mut sock_reader = BufReader::new(sock_r);
        if let Some(resp) = read_varlink_frame(&mut sock_reader)? {
            let mut stdout = io::stdout().lock();
            stdout.write_all(&resp)?;
            stdout.write_all(&[0u8])?;
            stdout.flush()?;
        }
        return Ok(());
    }

    let mut sock_r = sock_r;
    let t = thread::spawn(move || -> io::Result<()> {
        let mut stdin = io::stdin().lock();
        let mut buf = [0u8; 8192];
        loop {
            let n = stdin.read(&mut buf)?;
            if n == 0 {
                let _ = sock_w.shutdown(std::net::Shutdown::Write);
                break;
            }
            sock_w.write_all(&buf[..n])?;
            sock_w.flush()?;
        }
        Ok(())
    });

    let mut stdout = io::stdout().lock();
    let mut buf = [0u8; 8192];
    loop {
        let n = sock_r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        stdout.write_all(&buf[..n])?;
        stdout.flush()?;
    }
    let _ = t.join();
    Ok(())
}
