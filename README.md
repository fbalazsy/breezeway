# Breezeway

**A native passage between your Omarchy desktops and Omamobile phones — built 100% on vanilla Linux primitives.**

No pairing codes. No custom crypto daemons. No open TCP ports. No duplicate apps. If your devices share a Tailscale tailnet (or SSH keys on LAN / USB), they connect automatically.

## Features

- **Shared Clipboard** — Copy on your laptop, paste on your phone (and back). Password manager hints (`x-kde-passwordManagerHint`, `application/x-password`, KeePass) are hard-blocked. Entries auto-expire after 120 seconds.
- **Send (Files & Links)** — `breezeway send photo.jpg phone` transfers files via Taildrop (`tailscale file cp`, with `scp` fallback); `breezeway send https://… phone` opens the link via `xdg-open`.
- **Notifications** — Phone notifications appear natively on your desktop via `notify-send` / `org.freedesktop.Notifications`.
- **Battery & Status** — `breezeway status` and `breezeway peers --probe` show online devices, role, battery percentage, charging state, and capabilities.
- **Resume** — Pick up the active link or activity from another device (`breezeway resume <peer>`).
- **Phone Screen** — `breezeway mirror <peer>` triggers stock `omamobile-mirror` (`wayvnc`) and opens a native Wayland VNC viewer.
- **Hotspot** — `breezeway hotspot <peer> on|off` toggles your phone's NetworkManager hotspot from your desk.
- **Phone Camera** — `breezeway camera <peer> on|off` toggles the PipeWire camera stream hook.

## Architecture

- **Single Binary:** `breezeway` serves both the daemon (`breezeway daemon`) and the CLI.
- **Trust & Discovery:** Tailscale (`tailscale status --json`) + OpenSSH (and optional USB `adb` transport for `omandy` devices).
- **Control Plane:** Standard **Varlink** (`org.breezeway.Peer`) on `$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer`, tunneled over `ssh <peer> breezeway stdio`.
- **Debuggable with standard systemd tools:**
  ```bash
  varlinkctl info unix:$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer
  varlinkctl introspect unix:$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer org.breezeway.Peer
  varlinkctl call unix:$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer org.breezeway.Peer.GetInfo '{}'
  ```

## Quickstart

```bash
cargo build --release
sudo install -Dm755 target/release/breezeway /usr/local/bin/breezeway
install -Dm644 systemd/breezeway.service ~/.config/systemd/user/breezeway.service
systemctl --user daemon-reload
systemctl --user enable --now breezeway.service

breezeway status
breezeway peers --probe
breezeway send https://omarchy.org phone
```

See [DESIGN.md](DESIGN.md) for the full architecture and roadmap.
