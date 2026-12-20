# EON-DE

Modular Wayland desktop environment targeting **Alpine Linux 3.25 (`musl`)** (OpenRC + `elogind` + `greetd` + PipeWire), designed to replace COSMIC DE in `EONos` as `--edition=eon-de`.

## Modular Architecture

| Module | Path | Role |
| :--- | :--- | :--- |
| **EON Frame** | `patches/eon-frame-labwc.patch` (`build/bin/eon-frame`) | Wayland compositor & WM (16 px top bar, floating corner buttons, split-screen glow, vertical workspaces + 3-finger swipe) |
| **EON Surface** | `crates/eon-surface/` | Standalone `Layer::Background` wallpaper daemon |
| **EON Dock** | `crates/eon-dock/` | Left vertical dock, 3-zone telemetry/power morphing ring, Ubuntu-style window tracker & split-screen half-arcs |
| **EON Control** | `crates/eon-control/` | Standalone slide-out Control Center + Notifications daemon |
| **EON Settings** | `crates/eon-settings/` | Isolated inline-accordion Settings library embedded in `eon-control` |
| **EON Drawer** | `crates/eon-drawer/` | Standalone slide-out 5-column Applications launcher + live search |
| **EON Core** | `crates/eon-core/` | Shared telemetry, Unix-socket IPC (`eon-*.sock`), and dark theme loader |
| **EON Greeter** | `greeter/` + `config/greetd/` | `greetd` login greeter & `ext-session-lock-v1` lock screen |

## Quickstart

1. Install host tools (`podman`, `qemu-system-x86`, `ovmf`) and build the Alpine 3.25 image:
   ```bash
   ./scripts/setup-host.sh
   ```
2. Install the Fluent icon theme and build **EON Frame** + all modular Rust/GTK4 components inside Alpine 3.25 (`musl`):
   ```bash
   ./scripts/install-icons.sh
   ./scripts/build-labwc.sh
   ./scripts/build-shell.sh
   ```
3. Preview **EON-DE** nested inside your current Wayland desktop:
   ```bash
   ./scripts/run-nested.sh
   ```
   - `Super+Return` — terminal (`foot`), `Super+Q` — close, `Super+Left/Right` — split-screen
   - `Super+Scroll` / `Ctrl+Alt+Up/Down` — vertical workspaces
   - `Super+L` / Control Center **Lock** — lock screen (dev password: `eon`)
   - `./scripts/run-greeter-preview.sh` — preview login greeter
4. QEMU/KVM virtual machine:
   ```bash
   ./scripts/vm.sh init
   ./scripts/vm.sh boot-iso            # boots ../EONos/out/eon-os.iso (or --alpine)
   ```
