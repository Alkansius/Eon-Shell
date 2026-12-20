#!/usr/bin/env bash
# Install host prerequisites on Ubuntu/Debian and build the Alpine 3.25 dev image.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IMAGE_NAME="${EON_DE_IMAGE:-eon-de-dev:alpine3.25}"

echo "[eon-de] Installing host packages (Podman + QEMU/KVM + OVMF)..."
sudo apt-get update
sudo apt-get install -y \
    podman \
    fuse-overlayfs \
    uidmap \
    qemu-system-x86 \
    ovmf \
    curl

if getent group kvm >/dev/null 2>&1 && ! id -nG "$USER" | grep -qw kvm; then
    echo "[eon-de] Adding $USER to 'kvm' group (re-login if /dev/kvm denies access)..."
    sudo usermod -aG kvm "$USER"
fi

echo "[eon-de] Building Alpine 3.25 musl dev image: ${IMAGE_NAME}"
podman build -t "${IMAGE_NAME}" -f "${ROOT_DIR}/Containerfile" "${ROOT_DIR}"

echo "[eon-de] Initializing persistent Podman cache volumes..."
for vol in eon-de-cargo eon-de-target eon-de-ccache; do
    podman volume exists "$vol" 2>/dev/null || podman volume create "$vol" >/dev/null
done

echo
echo "[eon-de] Host setup complete!"
echo "  - Enter dev shell : ./scripts/dev-shell.sh"
echo "  - Build labwc     : ./scripts/build-labwc.sh"
echo "  - Build UI shell  : ./scripts/build-shell.sh"
echo "  - Run nested      : ./scripts/run-nested.sh"
echo "  - Initialize VM   : ./scripts/vm.sh init"
