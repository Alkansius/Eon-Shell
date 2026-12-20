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

# Lightweight text editor (SSD, matches EON-DE window controls) + PyGObject for eon-greeter
RUN apk add --no-cache mousepad py3-gobject3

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
