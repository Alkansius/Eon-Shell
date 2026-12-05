#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SHELL_BIN="$ROOT_DIR/target/debug/eon-shell"

if ! command -v labwc >/dev/null 2>&1; then
  echo "labwc is not installed yet. Install it to run a nested borderless Eon-Shell Wayland session:"
  echo "  sudo apt update && sudo apt install -y labwc"
  exit 1
fi

if [[ ! -x "$SHELL_BIN" ]]; then
  echo "Building eon-shell..."
  export PATH="$HOME/.cargo/bin:$PATH"
  (cd "$ROOT_DIR" && cargo build -p eon-shell)
fi

exec labwc -C "$ROOT_DIR/session/labwc" -s "$SHELL_BIN --layer-shell"
