#!/usr/bin/env bash
# Preview the EON-DE login greeter UI directly on your host Wayland desktop.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ ! -f /etc/alpine-release ]; then
    exec "${SCRIPT_DIR}/dev-shell.sh" /workspace/scripts/run-greeter-preview.sh "$@"
fi

export GDK_BACKEND=wayland
export GTK_THEME="Adwaita:dark"
export XDG_CONFIG_HOME="/workspace/config"
export XDG_DATA_DIRS="/workspace/share:/workspace/build/share:/usr/local/share:/usr/share"

exec /workspace/greeter/eon-greeter --preview "$@"
