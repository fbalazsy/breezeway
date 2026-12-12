# Breezeway — Architecture & Design

## 1. Philosophy: Vanilla-Native Continuity

Seamless multi-device UX works when **identity**, **lightweight signaling**, and **specialized data planes** stay cleanly separated:

1. **Automatic trust, zero pairing codes.** Devices on the same Tailscale tailnet (or trusted via OpenSSH keys / local USB) trust each other without PINs, QR codes, or custom PKI.
2. **Real Linux IPC.** `breezeway daemon` speaks standard NUL-delimited **Varlink** (`org.breezeway.Peer` + `org.varlink.service`) on a `0600` `AF_UNIX` socket at `$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer`. Remote peers tunnel directly to it via `ssh -o BatchMode=yes <peer> breezeway stdio` (or `adb:<serial>` over USB for `omandy` phones) — zero listening TCP ports.
3. **Delegate every data plane to stock tools:**
   - **Shared Clipboard:** `wl-paste` / `wl-copy` (`ext-data-control-v1` / `wlr-data-control`)
   - **Send (Files):** `tailscale file cp` (Taildrop) with `scp` fallback
   - **Send (URLs) & Resume:** `xdg-open`
   - **Notifications:** `notify-send` / `org.freedesktop.Notifications`
   - **Battery & Signal:** `/sys/class/power_supply` (`UPower`) + `mmcli` (`ModemManager1`)
   - **Phone Screen:** stock `omamobile-mirror` (`wayvnc`) + Wayland VNC viewer (`wlvncc` / `vncviewer`)
   - **Hotspot:** `nmcli` (`NetworkManager`)
   - **Phone Camera:** `PipeWire` native stream (`libcamera` / `gst-launch-1.0` / `pw-cli`)

## 2. Varlink Interface (`org.breezeway.Peer`)

Defined in [`spec/org.breezeway.Peer.varlink`](spec/org.breezeway.Peer.varlink):

- `GetInfo() -> (info: DeviceInfo)` — Hostname, role (`desktop`/`laptop`/`phone`), battery, charging, signal, capabilities, active resumable activity.
- `AnnounceClipboard(entry: ClipboardEntry) -> (accepted: bool, reason: ?string)` — Push clipboard metadata & inline UTF-8 (<= 64 KiB) with origin + SHA-256 deduplication and sensitive-MIME hard-blocking.
- `FetchClipboard(id: string, mime_type: string) -> (data_base64: string)` — Lazy fetch for cached payloads.
- `PushNotification(app: string, summary: string, body: string, id: string) -> ()` — Deliver a native desktop notification.
- `PublishActivity(activity: ?Activity) -> ()` — Publish or clear the device's active resumable URI/title.
- `OpenUri(uri: string) -> ()` — Open a validated URI via `xdg-open`.
- `SetMirror(enabled: bool) -> (endpoint: ?string)` — Toggle `omamobile-mirror` (`wayvnc`) on demand.
- `SetHotspot(enabled: bool) -> (active: bool, ssid: ?string)` — Toggle NetworkManager hotspot on demand.
- `SetCamera(enabled: bool) -> (endpoint: ?string)` — Toggle PipeWire camera stream on demand.

## 3. Security & Privacy

- **Zero listening network sockets:** `breezeway daemon` binds only a `0600` `AF_UNIX` socket inside `$XDG_RUNTIME_DIR/breezeway/`.
- **Sensitive clipboard hard-block:** Any selection offering `x-kde-passwordManagerHint`, `application/x-password`, `application/x-keepass`, `x-keepass`, `org.freedesktop.secret`, or `sensitive` is dropped locally before transmission.
- **Ephemeral clipboard TTL:** Cached clipboard items expire automatically (default 120 s) and SHA-256 deduplication prevents echo loops.
- **Strict URI validation:** `OpenUri` accepts only `https://`, `http://`, `mailto:`, `tel:`, and `ssh://`.
- **Per-feature toggles:** `~/.config/breezeway/config.toml` controls `clipboard`, `notifications`, `mirror`, `hotspot`, `camera`, and `allowed_peers`.

## 4. Transports

| Target format | Transport | Use case |
|---|---|---|
| `<hostname>` / `<magicdns>` / `<ip>` | `ssh -o BatchMode=yes <peer> breezeway stdio` | Tailscale tailnet or LAN SSH |
| `adb:<serial>` (or `adb`) | `adb [-s <serial>] exec-out ... breezeway stdio` | Direct USB cable to an `omandy` phone |
| local | `AF_UNIX` `$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer` | Local CLI, `varlinkctl`, `omarchy-shell` widget |
