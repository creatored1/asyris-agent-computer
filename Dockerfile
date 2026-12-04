# Asyris agent computer: one shared Linux machine, a separate XFCE desktop per ghost.
# Build:  docker build -t asyris/agent-computer .
# Run:    docker compose up -d      (see compose.yaml)

FROM rust:1-trixie AS builder
WORKDIR /src
COPY service/Cargo.toml service/Cargo.lock* ./
COPY service/src ./src
RUN cargo build --release && strip target/release/asyris-agentpc

FROM debian:trixie-slim
ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8 LC_ALL=C.UTF-8
RUN apt-get update && apt-get install -y --no-install-recommends \
      tini ca-certificates procps passwd locales tzdata \
      xvfb xauth x11-utils x11-xserver-utils x11-xkb-utils x11vnc xdotool xclip \
      dbus dbus-x11 at-spi2-core xfce4-session xfwm4 xfdesktop4 xfce4-panel xfce4-terminal xfconf thunar \
      picom hsetroot \
      adwaita-icon-theme gnome-themes-extra \
      chromium fonts-dejavu fonts-noto-core fonts-noto-color-emoji fonts-noto-cjk fonts-liberation2 \
      novnc curl git xdg-utils \
      mousepad ristretto atril \
      libreoffice-writer libreoffice-calc libreoffice-impress libreoffice-gtk3 libreoffice-l10n-ru \
      nodejs npm python3 python3-pip python3-venv \
      ffmpeg zip unzip p7zip-full xz-utils zstd \
    && sed -i 's/^# *\(ru_RU.UTF-8\)/\1/; s/^# *\(en_US.UTF-8\)/\1/' /etc/locale.gen && locale-gen \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /src/target/release/asyris-agentpc /usr/local/bin/asyris-agentpc
COPY scripts /opt/agentpc/scripts
COPY web /opt/agentpc/web
COPY etc/wsl.conf /etc/wsl.conf
COPY skel /opt/agentpc/skel
RUN chmod +x /opt/agentpc/scripts/*.sh /opt/agentpc/scripts/bin/* /opt/agentpc/scripts/asyris-agentpc-launch \
 && install -m 0755 /opt/agentpc/scripts/asyris-agentpc-launch /usr/local/bin/asyris-agentpc-launch \
 && mkdir -p /var/lib/agentpc

# The container itself is the sandbox; Chromium's own namespace sandbox needs
# extra seccomp/userns privileges that we don't want to grant.
ENV AGENTPC_BIND=0.0.0.0:8797 \
    AGENTPC_ISOLATION=users \
    AGENTPC_SCRIPTS=/opt/agentpc/scripts \
    AGENTPC_SKEL=/opt/agentpc/skel \
    AGENTPC_WEB=/opt/agentpc/web \
    AGENTPC_NOVNC=/usr/share/novnc \
    AGENTPC_DATA=/var/lib/agentpc \
    AGENTPC_WIDTH=1920 \
    AGENTPC_HEIGHT=1200 \
    AGENTPC_CHROME_NO_SANDBOX=1

EXPOSE 8797
VOLUME ["/home", "/var/lib/agentpc"]
HEALTHCHECK --interval=30s --timeout=3s CMD curl -fsS http://127.0.0.1:8797/health || exit 1
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/asyris-agentpc"]
