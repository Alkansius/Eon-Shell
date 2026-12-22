#!/usr/bin/env bash
# Run an interactive shell (or a command) inside the Alpine 3.25 musl dev container.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IMAGE_NAME="${EON_DE_IMAGE:-eon-de-dev:alpine3.25}"

if ! command -v podman >/dev/null 2>&1; then
    echo "[eon-de] ERROR: podman is not installed. Run ./scripts/setup-host.sh first." >&2
    exit 1
fi

if ! podman image exists "${IMAGE_NAME}" 2>/dev/null; then
    echo "[eon-de] Image ${IMAGE_NAME} not found; building..."
    podman build -t "${IMAGE_NAME}" -f "${ROOT_DIR}/Containerfile" "${ROOT_DIR}"
fi

ARGS=(
    --rm
    --userns=keep-id
    --security-opt label=disable
    -v "${ROOT_DIR}:/workspace"
    -v "eon-de-cargo:/cache/cargo"
    -v "eon-de-target:/cache/target"
    -v "eon-de-ccache:/cache/ccache"
    -w /workspace
    -e "TERM=${TERM:-xterm-256color}"
)

# Mount standalone sibling EON-music project if present
EON_MUSIC_DIR="${EON_MUSIC_DIR:-$(cd "${ROOT_DIR}/../EON-music" 2>/dev/null && pwd || true)}"
if [ -n "${EON_MUSIC_DIR}" ] && [ -d "${EON_MUSIC_DIR}" ]; then
    ARGS+=(-v "${EON_MUSIC_DIR}:/eon-music")
fi

# Mount standalone sibling EON-connect project if present
EON_CONNECT_DIR="${EON_CONNECT_DIR:-$(cd "${ROOT_DIR}/../EON-connect" 2>/dev/null && pwd || true)}"
if [ -n "${EON_CONNECT_DIR}" ] && [ -d "${EON_CONNECT_DIR}" ]; then
    ARGS+=(-v "${EON_CONNECT_DIR}:/eon-connect")
fi

if [ -t 0 ] && [ -t 1 ]; then
    ARGS+=(-it)
fi

# Pass host Wayland socket through for nested compositor/UI previews.
# Mount into /run/host-user and expose an absolute WAYLAND_DISPLAY path so
# nested compositors can own their own private 0700 XDG_RUNTIME_DIR.
if [ -n "${XDG_RUNTIME_DIR:-}" ] && [ -n "${WAYLAND_DISPLAY:-}" ] \
    && [ -S "${XDG_RUNTIME_DIR}/${WAYLAND_DISPLAY}" ]; then
    ARGS+=(
        -e "WAYLAND_DISPLAY=/run/host-user/${WAYLAND_DISPLAY}"
        -v "${XDG_RUNTIME_DIR}/${WAYLAND_DISPLAY}:/run/host-user/${WAYLAND_DISPLAY}"
    )
fi

# Pass GPU render nodes for hardware-accelerated nested rendering
if [ -d /dev/dri ]; then
    ARGS+=(--device /dev/dri --group-add keep-groups)
fi

# Match host local timezone inside Alpine container (for both musl and GLib)
if [ -d /usr/share/zoneinfo ]; then
    ARGS+=(-v "/usr/share/zoneinfo:/usr/share/zoneinfo:ro")
fi
if [ -r /etc/localtime ]; then
    ARGS+=(-v "/etc/localtime:/etc/localtime:ro")
fi
HOST_TZ="${TZ:-}"
if [ -z "${HOST_TZ}" ] && [ -L /etc/localtime ]; then
    _tz_target="$(readlink -f /etc/localtime 2>/dev/null || true)"
    case "${_tz_target}" in
        */zoneinfo/*) HOST_TZ="${_tz_target#*/zoneinfo/}" ;;
    esac
fi
if [ -z "${HOST_TZ}" ] && [ -r /etc/timezone ]; then
    HOST_TZ="$(tr -d '[:space:]' < /etc/timezone)"
fi
if [ -n "${HOST_TZ}" ]; then
    ARGS+=(-e "TZ=${HOST_TZ}")
fi

if [ "$#" -eq 0 ]; then
    exec podman run "${ARGS[@]}" "${IMAGE_NAME}" /bin/bash
else
    exec podman run "${ARGS[@]}" "${IMAGE_NAME}" "$@"
fi
