#!/usr/bin/env bash
# Build all modular EON-DE Rust + GTK4 binaries inside Alpine 3.25 musl.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ ! -f /etc/alpine-release ]; then
    exec "${SCRIPT_DIR}/dev-shell.sh" /workspace/scripts/build-shell.sh "$@"
fi

PROFILE="debug"
CARGO_FLAGS=()
if [ "${1:-}" = "--release" ]; then
    PROFILE="release"
    CARGO_FLAGS+=(--release)
fi

cd /workspace
cargo build --workspace "${CARGO_FLAGS[@]}"

BIN_DIR="/workspace/build/bin"
mkdir -p "${BIN_DIR}"
for bin in eon-surface eon-dock eon-control eon-drawer eon-settings eon-phone; do
    if [ -x "${CARGO_TARGET_DIR}/${PROFILE}/${bin}" ]; then
        cp -f "${CARGO_TARGET_DIR}/${PROFILE}/${bin}" "${BIN_DIR}/${bin}.new"
        chmod 755 "${BIN_DIR}/${bin}.new"
        mv -f "${BIN_DIR}/${bin}.new" "${BIN_DIR}/${bin}"
        echo "[eon-de] Built: ${BIN_DIR}/${bin}"
    fi
done

# Also build standalone EON Connect desktop daemon if mounted
if [ -f /eon-connect/Cargo.toml ]; then
    (cd /eon-connect && cargo build -p eon-connect "${CARGO_FLAGS[@]}")
    if [ -x "${CARGO_TARGET_DIR}/${PROFILE}/eon-connect" ]; then
        cp -f "${CARGO_TARGET_DIR}/${PROFILE}/eon-connect" "${BIN_DIR}/eon-connect.new"
        chmod 755 "${BIN_DIR}/eon-connect.new"
        mv -f "${BIN_DIR}/eon-connect.new" "${BIN_DIR}/eon-connect"
        echo "[eon-de] Built (from /eon-connect): ${BIN_DIR}/eon-connect"
    fi
fi
