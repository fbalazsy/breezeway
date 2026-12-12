<p align="center">
  <img src="assets/breezeway-icon.svg" alt="Breezeway" width="84" height="84">
</p>

<h1 align="center">Breezeway</h1>

<p align="center">
  <strong>Vanilla-native continuity &amp; bidirectional agent bridge between Omarchy desktops and Omamobile / Android phones.</strong><br>
  Zero custom crypto. Zero open TCP ports. Zero pairing PINs. One ~710 KB Rust binary + a native Omarchy bar widget.
</p>

---

## Why Breezeway?

A breezeway is a covered architectural passage connecting two buildings so you move between them effortlessly. **Breezeway** connects your **Omarchy** Linux desktops/laptops and **Omamobile** (or `omandy` / Android) phones using **100% stock Linux primitives**:

- **Trust & Discovery:** Tailscale (`tailscale status --json`, same tailnet = trusted) + automatic USB-attached phone detection (`adb devices`).
- **Control Plane:** Real NUL-delimited **Varlink** (`org.breezeway.Peer` + `org.varlink.service`) on a `0600` `AF_UNIX` socket (`$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer`), tunneled over:
  - **Multiplexed OpenSSH** (`ControlMaster=auto`, `ControlPersist=600`, `Compression=no`) for Tailscale/LAN peers, or
  - **Zero-fork `adb forward`** (`localfilesystem` → `localabstract:org.breezeway.Peer`) for USB-attached phones.
- **Data Plane:** Never reimplements what Linux already ships — delegates to `wl-clipboard`, `tailscale file` (Taildrop), `xdg-open`, `notify-send`, `omamobile-mirror` (`wayvnc`), `nmcli`, and `PipeWire`.

## Features

| Feature | How it works |
|---|---|
| **Shared Clipboard** | Event-driven `wl-paste --watch` + `wl-copy`. Inline UTF-8 push for `<= 4 KiB`, lazy `FetchClipboard` for larger payloads, 120 s TTL, SHA-256 loop prevention, and hard-blocking of `x-kde-passwordManagerHint` / KeePass / password MIME types. |
| **Send (Files & Links)** | `breezeway send file.pdf phone` uses Taildrop (`tailscale file cp`), USB `adb push`, or `scp`. `breezeway send https://… phone` opens natively via `xdg-open` / Android Intent. |
| **Notifications** | `breezeway notify <peer> <title> [body]` delivers native desktop (`notify-send`) or Android notifications. |
| **Resume** | Publish and pick up active URLs/activities across devices (`breezeway resume publish` / `breezeway resume <peer>`). |
| **Phone Screen & Hotspot** | `breezeway mirror <peer>` wraps stock `omamobile-mirror` (`wayvnc`); `breezeway hotspot <peer> on\|off` toggles NetworkManager hotspot. |
| **Bidirectional Agent Control** | Full Varlink interface for local or remote AI agents: `apps`, `launch`, `stop`, `shot` (live PNG screenshot), `input` (`tap`/`swipe`/`text`/`key`), and `exec`. |
| **Omarchy Bar Widget** | Native Quickshell `bar-widget` (`io.github.fbalazsy.breezeway`) with an architectural bridge icon, live phone battery %, Varlink RTT latency, ON/OFF daemon toggle, and one-click actions. |

## Inspect with Standard `varlinkctl`

```bash
varlinkctl info unix:$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer
varlinkctl introspect unix:$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer org.breezeway.Peer
varlinkctl call unix:$XDG_RUNTIME_DIR/breezeway/org.breezeway.Peer org.breezeway.Peer.GetInfo '{}'
```

## Installation

### 1. Build & install the `breezeway` binary + systemd user service

```bash
git clone https://github.com/fbalazsy/breezeway.git
cd breezeway
cargo build --release
sudo install -Dm755 target/release/breezeway /usr/local/bin/breezeway
install -Dm644 systemd/breezeway.service ~/.config/systemd/user/breezeway.service
systemctl --user daemon-reload
systemctl --user enable --now breezeway.service
```

*(Arch Linux users can also build directly from [`packaging/PKGBUILD`](packaging/PKGBUILD).)*

### 2. Install the Omarchy bar widget (`io.github.fbalazsy.breezeway`)

Clone or symlink this repository into `~/.config/omarchy/plugins/breezeway`:

```bash
ln -sfn "$(pwd)" ~/.config/omarchy/plugins/breezeway
```

Then add `{"id": "io.github.fbalazsy.breezeway"}` to `bar.layout.right` in `~/.config/omarchy/shell.json` (or enable it from the Omarchy bar settings).

### 3. Optional: static ARM64 binary for an Android / `omandy` phone over USB

```bash
cargo build --release --target aarch64-unknown-linux-musl
adb push target/aarch64-unknown-linux-musl/release/breezeway /data/local/tmp/breezeway
adb shell 'chmod 755 /data/local/tmp/breezeway && setsid /data/local/tmp/breezeway daemon --no-clip-watch >/data/local/tmp/breezeway.log 2>&1 </dev/null &'
```

## CLI Quick Reference

```bash
breezeway status                     # Local device info & online peers
breezeway status --json              # Live JSON telemetry (used by the bar widget)
breezeway peers --probe              # Parallel live Varlink probe with RTT & battery
breezeway bench <peer> 5             # Measure Varlink roundtrip latency
breezeway send <file|url> <peer>     # Send file (Taildrop/USB/scp) or open URL
breezeway clip push <peer>           # Push Wayland clipboard (blocks sensitive items)
breezeway notify <peer> <title> [body]
breezeway apps <peer>                # List Android apps or Hyprland windows
breezeway launch <peer> <app_id>     # Launch app on peer
breezeway shot <peer> out.png        # Capture live PNG screenshot over Varlink
breezeway exec <peer> "<cmd>"        # Bidirectional command execution
```

## External Dependencies

- **Required:** `openssh` (remote SSH transport), `breezeway` binary in `PATH` (for the Omarchy bar widget).
- **Optional (used when present):** `tailscale` (peer discovery & Taildrop), `wl-clipboard` (Wayland shared clipboard), `libnotify` (`notify-send`), `xdg-utils` (`xdg-open`), `networkmanager` (`nmcli`), `omamobile-mirror` (`wayvnc`), `android-tools` (`adb`, for USB-attached phones), `grim` (desktop screenshots).

## Removal

```bash
systemctl --user disable --now breezeway.service
rm -f ~/.config/systemd/user/breezeway.service
sudo rm -f /usr/local/bin/breezeway
rm -rf ~/.config/omarchy/plugins/breezeway ~/.config/breezeway
```

Remove the `{"id": "io.github.fbalazsy.breezeway"}` entry from `~/.config/omarchy/shell.json`.

## License

[MIT](LICENSE)
