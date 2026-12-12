use crate::protocol::{read_varlink_frame, write_varlink_frame, VarlinkRequest, VarlinkResponse};
use serde_json::Value;
use std::io::{self, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

/// Calls a Varlink method on a local `AF_UNIX` socket.
pub fn call_unix(socket: &Path, method: &str, parameters: Value) -> Result<VarlinkResponse, String> {
    let stream = UnixStream::connect(socket)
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

/// Calls a Varlink method on a remote peer over stock OpenSSH (`ssh <target> breezeway stdio`).
/// Zero custom TCP server, zero custom crypto, zero open ports.
pub fn call_ssh(
    target: &str,
    ssh_user: Option<&str>,
    ssh_port: Option<u16>,
    method: &str,
    parameters: Value,
) -> Result<VarlinkResponse, String> {
    let dest = match ssh_user {
        Some(u) if !u.is_empty() && !target.contains('@') => format!("{u}@{target}"),
        _ => target.to_string(),
    };
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=5",
        "-o",
        "StrictHostKeyChecking=accept-new",
    ]);
    if let Some(port) = ssh_port {
        cmd.args(["-p", &port.to_string()]);
    }
    cmd.args([&dest, "breezeway", "stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("spawn ssh to {dest}: {e}"))?;

    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "missing ssh stdin".to_string())?;
        let req = VarlinkRequest {
            method: method.to_string(),
            parameters,
            oneway: false,
        };
        write_varlink_frame(&mut stdin, &req)
            .map_err(|e| format!("write ssh varlink request: {e}"))?;
    }

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "missing ssh stdout".to_string())?;
    let mut reader = BufReader::new(stdout);
    let raw = read_varlink_frame(&mut reader)
        .map_err(|e| format!("read ssh varlink response: {e}"))?;

    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait ssh {dest}: {e}"))?;

    match raw {
        Some(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("decode ssh varlink response: {e}"))
        }
        None => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(format!("ssh {dest} failed: {}", stderr.trim()))
        }
    }
}

/// Bridges stdin/stdout directly to the local `breezeway daemon` `AF_UNIX` Varlink socket.
/// Invoked remotely as `ssh <peer> breezeway stdio`.
pub fn bridge_stdio(socket: &Path) -> io::Result<()> {
    let mut sock_w = UnixStream::connect(socket)?;
    let mut sock_r = sock_w.try_clone()?;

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
