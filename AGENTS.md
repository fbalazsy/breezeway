# Breezeway — Native Continuity for Omarchy & Omamobile

A covered passage between your Omarchy Linux desktop/laptop and your Omamobile phone (native mainline `omamobile` or `omandy` on `andy`), built strictly on vanilla Linux primitives.

## Core Invariants

1. **Single binary (`breezeway`):** Both daemon (`breezeway daemon`) and CLI live in one binary — zero daemon-name collisions in `PATH`.
2. **Zero custom crypto, zero custom TCP server, zero pairing PINs:**
   - Identity & peer discovery come from **Tailscale** (`tailscale status --json`) or optional LAN/USB SSH.
   - Remote RPC rides over **OpenSSH** (`ssh -o BatchMode=yes <peer> breezeway stdio`), or **USB ADB** (`adb exec-out ... breezeway stdio`) when connected over USB cable, bridging directly to the peer's local `AF_UNIX` **Varlink** socket.
3. **Real Varlink (`org.breezeway.Peer` + `org.varlink.service`):**
   - NUL-terminated JSON on `$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer` (`0600`).
   - Works natively with systemd's `varlinkctl info`, `varlinkctl introspect`, and `varlinkctl call`.
4. **Never reimplement stock Linux tools:**
   - Shared Clipboard → `wl-paste` / `wl-copy` (hard-blocking `x-kde-passwordManagerHint` & sensitive MIME types)
   - Send (Files & URLs) → `tailscale file cp` (Taildrop) with `scp` fallback + `xdg-open` + `notify-send`
   - Notifications → `org.freedesktop.Notifications` / `notify-send`
   - Battery & Signal → `/sys/class/power_supply` (`UPower`) + `ModemManager1` (`mmcli`)
   - Phone Screen → stock `omamobile-mirror` (`wayvnc`) + Wayland VNC viewer
   - Hotspot → `NetworkManager` (`nmcli`)
   - Phone Camera → `PipeWire` native stream hook (`libcamera`)
5. **Opt-in & Arch-native:** Ships with `systemd --user` unit (`breezeway.service`), Arch `PKGBUILD`, `shell/BreezewayWidget.qml`, and `~/.config/breezeway/config.toml`.

## Layout

- `spec/org.breezeway.Peer.varlink` — Canonical Varlink interface definition.
- `src/` — Rust single-binary implementation (`breezeway`).
- `tests/` — Unit and live `AF_UNIX` Varlink integration tests.
- `systemd/` — `systemd --user` service unit.
- `packaging/` — Arch `PKGBUILD` and `config.example.toml`.
- `shell/` — `omarchy-shell` QML bar widget.
- `DESIGN.md` — Architecture and roadmap.
