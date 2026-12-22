#!/usr/bin/env bash
# Launch modular EON-DE (EON Frame + Surface + Dock + Control + Drawer) nested in Wayland.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ ! -f /etc/alpine-release ]; then
    exec "${SCRIPT_DIR}/dev-shell.sh" /workspace/scripts/run-nested.sh "$@"
fi

FRAME_BIN="/workspace/build/bin/eon-frame"
if [ ! -x "${FRAME_BIN}" ]; then
    echo "[eon-de] ${FRAME_BIN} not found; building EON Frame (labwc)..."
    /workspace/scripts/build-labwc.sh
fi

for mod in eon-surface eon-dock eon-control eon-drawer eon-settings eon-connect; do
    if [ ! -x "/workspace/build/bin/${mod}" ]; then
        echo "[eon-de] ${mod} not built yet; building modular shell workspace..."
        /workspace/scripts/build-shell.sh
        break
    fi
done

if [ ! -f /workspace/build/share/icons/Fluent-dark/index.theme ]; then
    echo "[eon-de] Installing Fluent icon theme into build/share/icons..."
    /workspace/scripts/install-icons.sh
fi

export XDG_RUNTIME_DIR="/tmp/eon-de-runtime"
mkdir -p -m 700 "${XDG_RUNTIME_DIR}"
export PATH="/workspace/build/bin:/workspace/scripts:${PATH}"
export EON_DE_DEV=1
export XDG_SESSION_TYPE="wayland"
export XDG_CONFIG_HOME="/workspace/config"
export XDG_DATA_DIRS="/workspace/share:/workspace/build/share:/usr/local/share:/usr/share"
# Never export GTK_THEME=Adwaita:dark — it overrides Libadwaita's native stylesheet and breaks GNOME Settings layout!
unset GTK_THEME
# Native Wayland & hardware acceleration for Firefox
export MOZ_ENABLE_WAYLAND=1
export MOZ_DISABLE_RDD_SANDBOX=0
export XKB_DEFAULT_LAYOUT="${XKB_DEFAULT_LAYOUT:-us,ua}"
export XKB_DEFAULT_OPTIONS="${XKB_DEFAULT_OPTIONS:-grp:win_space_toggle}"
export WLR_BACKENDS="${WLR_BACKENDS:-wayland}"
export WLR_WL_OUTPUTS="${WLR_WL_OUTPUTS:-1}"

# Inside rootless dev containers there is no host system D-Bus; provide a local stub bus
# so apps like gnome-control-center (Settings) open cleanly in nested preview.
if [ ! -S /run/dbus/system_bus_socket ] && [ -z "${DBUS_SYSTEM_BUS_ADDRESS:-}" ] \
    && command -v dbus-daemon >/dev/null 2>&1; then
    DEV_SYS_SOCK="${XDG_RUNTIME_DIR}/eon-dev-system.sock"
    rm -f "${DEV_SYS_SOCK}"
    dbus-daemon --session --address="unix:path=${DEV_SYS_SOCK}" --fork >/dev/null 2>&1 || true
    export DBUS_SYSTEM_BUS_ADDRESS="unix:path=${DEV_SYS_SOCK}"
fi

if [ -z "${DBUS_SESSION_BUS_ADDRESS:-}" ] && command -v dbus-run-session >/dev/null 2>&1; then
    exec dbus-run-session -- "${FRAME_BIN}" -C /workspace/config/labwc -t "EON-DE (nested)" "$@"
fi

exec "${FRAME_BIN}" -C /workspace/config/labwc -t "EON-DE (nested)" "$@"
