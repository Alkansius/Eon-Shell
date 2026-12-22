#!/usr/bin/env bash
# QEMU + KVM + OVMF virtual machine helper for testing EON-DE on Alpine Linux / EONos.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VM_DIR="${ROOT_DIR}/vm"
DISK_IMG="${VM_DIR}/eon-de.qcow2"
DISK_SIZE="${EON_VM_DISK_SIZE:-20G}"
VM_RAM="${EON_VM_RAM:-4096}"
VM_CPUS="${EON_VM_CPUS:-4}"
SSH_PORT="${EON_VM_SSH_PORT:-2222}"
SHARE_DIR="${VM_DIR}/share"
EONOS_EON_DE_ISO="${ROOT_DIR}/../EONos/out/eon-os-eon-de.iso"
EONOS_ISO="${ROOT_DIR}/../EONos/out/eon-os.iso"
ALPINE_ISO="${VM_DIR}/alpine-standard-3.25.0-x86_64.iso"
ALPINE_ISO_URL="https://dl-cdn.alpinelinux.org/alpine/v3.25/releases/x86_64/alpine-standard-3.25.0-x86_64.iso"

find_ovmf_code() {
    for p in \
        /usr/share/OVMF/OVMF_CODE_4M.fd \
        /usr/share/OVMF/OVMF_CODE.fd \
        /usr/share/ovmf/OVMF.fd; do
        if [ -r "$p" ]; then
            echo "$p"
            return 0
        fi
    done
    return 1
}

find_ovmf_vars_template() {
    for p in \
        /usr/share/OVMF/OVMF_VARS_4M.fd \
        /usr/share/OVMF/OVMF_VARS.fd; do
        if [ -r "$p" ]; then
            echo "$p"
            return 0
        fi
    done
    return 1
}

require_qemu() {
    if ! command -v qemu-system-x86_64 >/dev/null 2>&1; then
        echo "[eon-vm] ERROR: qemu-system-x86_64 not installed. Run ./scripts/setup-host.sh first." >&2
        exit 1
    fi
}

cmd_init() {
    require_qemu
    mkdir -p "${VM_DIR}" "${SHARE_DIR}"

    if [ ! -f "${DISK_IMG}" ]; then
        echo "[eon-vm] Creating sparse disk ${DISK_IMG} (${DISK_SIZE})..."
        qemu-img create -f qcow2 "${DISK_IMG}" "${DISK_SIZE}"
    else
        echo "[eon-vm] Disk already exists: ${DISK_IMG}"
    fi

    if vars_tpl="$(find_ovmf_vars_template)"; then
        if [ ! -f "${VM_DIR}/OVMF_VARS.fd" ]; then
            cp "${vars_tpl}" "${VM_DIR}/OVMF_VARS.fd"
            echo "[eon-vm] Created UEFI NVRAM copy: ${VM_DIR}/OVMF_VARS.fd"
        fi
    fi

    echo "[eon-vm] VM initialized in ${VM_DIR}"
    echo "  Share folder (inside guest): mount -t 9p -o trans=virtio,version=9p2000.L eon_share /mnt"
}

launch_qemu() {
    local extra_args=("$@")
    require_qemu
    [ -f "${DISK_IMG}" ] || cmd_init

    mkdir -p "${SHARE_DIR}"

    local accel=(-enable-kvm -cpu host)
    if [ ! -r /dev/kvm ] || [ ! -w /dev/kvm ]; then
        echo "[eon-vm] WARNING: /dev/kvm not accessible; falling back to slow TCG emulation." >&2
        accel=(-cpu max)
    fi

    local fw_args=()
    if ovmf_code="$(find_ovmf_code)"; then
        if [ -f "${VM_DIR}/OVMF_VARS.fd" ] && [[ "${ovmf_code}" == *CODE* ]]; then
            fw_args=(
                -drive "if=pflash,format=raw,readonly=on,file=${ovmf_code}"
                -drive "if=pflash,format=raw,file=${VM_DIR}/OVMF_VARS.fd"
            )
        else
            fw_args=(-bios "${ovmf_code}")
        fi
    fi

    local display="${EON_VM_DISPLAY:-gtk,gl=on}"
    local vga_dev="virtio-vga-gl"
    if [[ "${display}" == *"gl=off"* ]]; then
        vga_dev="virtio-vga"
    fi

    exec qemu-system-x86_64 \
        -name "EON-DE (Alpine 3.25)" \
        -machine "q35" \
        "${accel[@]}" \
        -m "${VM_RAM}" \
        -smp "${VM_CPUS}" \
        "${fw_args[@]}" \
        -device "${vga_dev}" \
        -display "${display}" \
        -device qemu-xhci -device usb-tablet -device usb-kbd \
        -audiodev pipewire,id=snd0 -device ich9-intel-hda -device hda-output,audiodev=snd0 \
        -netdev "user,id=net0,hostfwd=tcp::${SSH_PORT}-:22" \
        -device virtio-net-pci,netdev=net0 \
        -drive "if=virtio,format=qcow2,file=${DISK_IMG}" \
        -virtfs "local,path=${SHARE_DIR},mount_tag=eon_share,security_model=mapped-xattr" \
        "${extra_args[@]}"
}

cmd_boot_iso() {
    local iso="${1:-}"
    if [ "${iso}" = "--alpine" ]; then
        mkdir -p "${VM_DIR}"
        if [ ! -f "${ALPINE_ISO}" ]; then
            echo "[eon-vm] Downloading Alpine 3.25 standard ISO..."
            curl -fL --progress-bar -o "${ALPINE_ISO}" "${ALPINE_ISO_URL}"
        fi
        iso="${ALPINE_ISO}"
    elif [ -z "${iso}" ]; then
        if [ -f "${EONOS_EON_DE_ISO}" ]; then
            iso="${EONOS_EON_DE_ISO}"
        elif [ -f "${EONOS_ISO}" ]; then
            iso="${EONOS_ISO}"
        elif [ -f "${ALPINE_ISO}" ]; then
            iso="${ALPINE_ISO}"
        else
            echo "[eon-vm] Usage: $0 boot-iso [--alpine | /path/to/file.iso]" >&2
            exit 1
        fi
    fi

    [ -r "${iso}" ] || { echo "[eon-vm] ERROR: ISO not found: ${iso}" >&2; exit 1; }
    echo "[eon-vm] Booting ISO: ${iso} (SSH forward: localhost:${SSH_PORT})"
    launch_qemu -cdrom "${iso}" -boot d
}

cmd_sync_bins() {
    mkdir -p "${SHARE_DIR}/bin" "${SHARE_DIR}/config"
    if [ -d "${ROOT_DIR}/build/bin" ]; then
        cp -av "${ROOT_DIR}/build/bin/." "${SHARE_DIR}/bin/"
    fi
    cp -av "${ROOT_DIR}/config/." "${SHARE_DIR}/config/"
    echo "[eon-vm] Synced binaries and configs to ${SHARE_DIR}"
}

usage() {
    cat <<EOF
Usage: $0 <command> [args]

Commands:
  init                      Create 20G qcow2 disk, UEFI NVRAM, and vm/share/
  boot-iso [--alpine|FILE]  Boot an ISO (default: ../EONos/out/eon-os.iso if present)
  run                       Boot the installed vm/eon-de.qcow2 disk
  sync                      Copy build/bin and config into vm/share/ for 9p mount

Environment overrides:
  EON_VM_RAM=4096  EON_VM_CPUS=4  EON_VM_DISK_SIZE=20G  EON_VM_SSH_PORT=2222
  EON_VM_DISPLAY=gtk,gl=on  (use gtk,gl=off if host GL has issues)
EOF
}

case "${1:-}" in
    init) shift; cmd_init "$@" ;;
    boot-iso) shift; cmd_boot_iso "$@" ;;
    run) shift; launch_qemu "$@" ;;
    sync) shift; cmd_sync_bins "$@" ;;
    -h|--help|"") usage ;;
    *) echo "[eon-vm] Unknown command: $1" >&2; usage; exit 1 ;;
esac
