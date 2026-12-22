#!/usr/bin/env bash
# Wrapper forwarding Sailfish OS RPM builds to the standalone EON-connect repository.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
EON_CONNECT_DIR="${EON_CONNECT_DIR:-$(cd "${ROOT_DIR}/../EON-connect" 2>/dev/null && pwd || true)}"
[ -n "${EON_CONNECT_DIR}" ] && [ -x "${EON_CONNECT_DIR}/scripts/build-sailfish-rpm.sh" ] \
    || { echo "[eon-de] ERROR: Standalone EON-connect repo not found at ${ROOT_DIR}/../EON-connect" >&2; exit 1; }

exec "${EON_CONNECT_DIR}/scripts/build-sailfish-rpm.sh" "$@"
