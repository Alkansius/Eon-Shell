# EON-DE development & build environment (Alpine Linux 3.25 / musl)
# Includes:
#   - C11 / Meson / Samurai / wlroots 0.20 toolchain for building labwc
#   - Rust / Cargo / GTK4 / Libadwaita / gtk4-layer-shell for the UI shell
#   - Minimal Mesa + Wayland runtime for running labwc nested on the host

FROM docker.io/library/alpine:3.25

RUN printf '%s\n' \
    'https://cdn.alpinelinux.org/v3.25/main' \
    'https://cdn.alpinelinux.org/v3.25/community' \
    > /etc/apk/repositories

RUN apk update && apk add --no-cache \
    # Base utilities & build toolchain
    bash \
    coreutils \
    git \
    build-base \
    pkgconf \
    meson \
    samurai \
    scdoc \
    ccache \
    # Wayland & labwc dependencies (matches Alpine 3.25 community/labwc)
    wayland-dev \
    wayland-protocols \
    wlroots0.20-dev \
    xwayland-dev \
    cairo-dev \
    glib-dev \
    libinput-dev \
    libsfdo-dev \
    librsvg-dev \
    libxml2-dev \
    pango-dev \
    pixman-dev \
    libxkbcommon-dev \
    libdrm-dev \
    mesa-dev \
    eudev-dev \
    libseat-dev \
    dbus-dev \
    fontconfig-dev \
    # Rust + GTK4 / Libadwaita / Layer Shell (EON-DE shell)
    rust \
    cargo \
    rustfmt \
    rust-clippy \
    gtk4.0-dev \
    libadwaita-dev \
    gtk4-layer-shell-dev \
    # Runtime for nested Wayland preview inside the container
    mesa-dri-gallium \
    mesa-egl \
    mesa-vulkan-swrast \
    mesa-vulkan-intel \
    mesa-vulkan-ati \
    xwayland \
    font-inter \
    font-dejavu \
    adwaita-icon-theme \
    foot

# Persistent cache directories and writable host Wayland mount dir
RUN mkdir -p /cache/cargo /cache/target /cache/ccache /workspace /run/host-user \
    && chmod -R 1777 /cache /run/host-user

# Desktop apps (Nautilus, Ptyxis, Epiphany, Mousepad, GNOME Disks, Baobab, File Roller) + GVFS + D-Bus + PyGObject
RUN apk add --no-cache \
    nautilus \
    ptyxis \
    file-roller \
    gvfs \
    epiphany \
    gnome-disk-utility \
    baobab \
    ca-certificates \
    dbus-x11 \
    mousepad \
    py3-gobject3 \
    && apk del foot || true

# External USB/MTP/SMB/filesystem automount stack + GNOME Calendar, Clocks & Text Editor
RUN apk add --no-cache \
    gvfs-mtp \
    gvfs-gphoto2 \
    gvfs-afc \
    gvfs-smb \
    gvfs-fuse \
    udiskie \
    ntfs-3g \
    exfatprogs \
    e2fsprogs \
    gnome-calendar \
    gnome-clocks \
    gnome-text-editor \
    && apk del mousepad || true

# Flatpak App Store (GNOME Software + Flatpak plugin)
RUN apk add --no-cache \
    flatpak \
    gnome-software \
    gnome-software-plugin-flatpak

# Media & document suite (Amberol Music, Showtime Videos, Loupe Images, Papers PDF + codecs)
RUN apk add --no-cache \
    amberol \
    showtime \
    loupe \
    papers \
    gst-plugins-bad \
    gst-plugins-ugly \
    gst-libav

# GNOME Settings (gnome-control-center + schemas), GNOME Camera (snapshot) & Wayland output helper
RUN apk add --no-cache \
    gnome-control-center \
    gnome-settings-daemon \
    snapshot \
    wlr-randr

# Desktop portals, Polkit auth agent, NetworkManager secret agent, Keyring & screenshot tool
RUN apk add --no-cache \
    xdg-desktop-portal \
    xdg-desktop-portal-gtk \
    xdg-desktop-portal-wlr \
    network-manager-applet \
    polkit-gnome \
    gnome-keyring \
    grim

# Amberol fork (EON Music) build toolchain (GStreamer dev, Blueprint compiler, gettext, curl)
RUN apk add --no-cache \
    gstreamer-dev \
    gst-plugins-base-dev \
    gst-plugins-bad-dev \
    blueprint-compiler \
    gettext-dev \
    desktop-file-utils \
    curl

# Default browser (Chromium) + VA-API hardware video decoding stack (matches EONos 02-edition-eon-de.sh)
RUN apk add --no-cache \
    chromium \
    libva \
    libva-utils \
    intel-media-driver \
    mesa-va-gallium \
    ffmpeg-libs \
    && apk del epiphany firefox || true

# Link workspace EON-DE Chromium flags & managed policies into dev container for live preview
RUN mkdir -p /etc/chromium/policies/managed \
    && ln -sfn /workspace/config/chromium/chromium.conf /etc/chromium/chromium.conf \
    && ln -sfn /workspace/config/chromium/policies.json /etc/chromium/policies/managed/eon-de.json

# Match EONos Alpine 3.25 musl/Wayland runtime contract
ENV LANG=en_US.UTF-8 \
    MUSL_LOCPATH=/usr/share/i18n/locales/musl \
    LIBSEAT_BACKEND=logind \
    RUST_MIN_STACK=8388608 \
    CARGO_HOME=/cache/cargo \
    CARGO_TARGET_DIR=/cache/target \
    CCACHE_DIR=/cache/ccache \
    XDG_CONFIG_HOME=/workspace/config \
    XDG_DATA_DIRS=/workspace/share:/workspace/build/share:/usr/local/share:/usr/share \
    XDG_CURRENT_DESKTOP=EON-DE:wlroots

WORKDIR /workspace
CMD ["/bin/bash"]
