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

for mod in eon-surface eon-dock eon-control eon-drawer; do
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
export XDG_CONFIG_HOME="/workspace/config"
export XDG_DATA_DIRS="/workspace/share:/workspace/build/share:/usr/local/share:/usr/share"
export WLR_BACKENDS="${WLR_BACKENDS:-wayland}"
export WLR_WL_OUTPUTS="${WLR_WL_OUTPUTS:-1}"

exec "${FRAME_BIN}" -C /workspace/config/labwc -t "EON-DE (nested)" "$@"
