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
for bin in eon-surface eon-dock eon-control eon-drawer; do
    if [ -x "${CARGO_TARGET_DIR}/${PROFILE}/${bin}" ]; then
        cp -f "${CARGO_TARGET_DIR}/${PROFILE}/${bin}" "${BIN_DIR}/${bin}"
        echo "[eon-de] Built: ${BIN_DIR}/${bin}"
    fi
done
