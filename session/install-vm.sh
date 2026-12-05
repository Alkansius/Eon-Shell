#!/usr/bin/env bash
set -euo pipefail

if [[ $EUID -ne 0 ]]; then
  echo "Run with sudo: sudo bash $0" >&2
  exit 1
fi

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="$REPO_DIR/target/release"

for bin in eon-shell eon-greeter eon-session; do
  if [[ ! -x "$BIN_DIR/$bin" ]]; then
    echo "Missing release binary: $BIN_DIR/$bin (run cargo build --release first)" >&2
    exit 1
  fi
  install -Dm755 "$BIN_DIR/$bin" "/usr/local/bin/$bin"
done

install -Dm644 "$REPO_DIR/session/eon-shell.desktop" /usr/share/wayland-sessions/eon-shell.desktop

if [[ -f /etc/greetd/config.toml && ! -f /etc/greetd/config.toml.bak ]]; then
  cp /etc/greetd/config.toml /etc/greetd/config.toml.bak
fi
install -Dm644 "$REPO_DIR/session/greetd-config.toml" /etc/greetd/config.toml

if id _greetd >/dev/null 2>&1; then
  usermod -aG video _greetd || true
  getent group render >/dev/null 2>&1 && usermod -aG render _greetd || true
fi

echo "Installed Eon-Shell binaries and /etc/greetd/config.toml. Restarting greetd on VT 7..."
systemctl enable greetd
systemctl restart greetd
