#!/bin/bash
# Per-agent desktop session. Runs as the agent user with DISPLAY/XAUTHORITY/HOME
# already set by asyris-agentpc.
#
# This is the same composition as the Asyris box desktop, not a stock
# xfce4-session: xfwm4 (compositor off) + picom + xfce4-panel, wallpaper
# painted on the root window with hsetroot. No xfdesktop, so no desktop icons
# and no default XFCE panels/dock. Wallpaper tones a/b/c follow the same
# time-of-day schedule as the box (night = the dark tone).
set -u
SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
SKEL="${AGENTPC_SKEL:-$SCRIPT_DIR/../skel}"
CONF="$HOME/.config"
WALLPAPER_OVERRIDE="${AGENTPC_WALLPAPER:-}"

# Same schedule as the box desktop: a at 08–16, b at 04–08 and 16–20, c at night.
pick_wallpaper() {
  if [ -n "$WALLPAPER_OVERRIDE" ] && [ -f "$WALLPAPER_OVERRIDE" ]; then
    printf '%s\n' "$WALLPAPER_OVERRIDE"
    return
  fi
  local hour tone=c
  hour=$(date +%H)
  hour=$((10#$hour))
  if [ "$hour" -ge 4 ] && [ "$hour" -lt 8 ]; then tone=b
  elif [ "$hour" -ge 8 ] && [ "$hour" -lt 16 ]; then tone=a
  elif [ "$hour" -ge 16 ] && [ "$hour" -lt 20 ]; then tone=b
  else tone=c
  fi
  local cand
  for cand in "$SKEL/wallpaper-$tone.png" "$SKEL/wallpaper.png"; do
    if [ -f "$cand" ]; then
      printf '%s\n' "$cand"
      return
    fi
  done
}

install_appearance() {
  mkdir -p "$CONF" "$HOME/Desktop" "$XDG_RUNTIME_DIR"
  chmod 700 "$XDG_RUNTIME_DIR" 2>/dev/null || true

  # Always refresh managed appearance so image updates apply on the next session.
  # Drop leftover first-run state from the old xfce4-session sessions.
  rm -rf "$HOME/.cache/sessions" 2>/dev/null || true

  if [ -d "$SKEL/config" ]; then
    cp -a "$SKEL/config/." "$CONF/"
    find "$CONF/xfce4/panel" -name '*.desktop' -exec chmod +x {} + 2>/dev/null || true
  fi
}

paint_wallpaper() {
  local wp
  wp=$(pick_wallpaper || true)
  if [ -n "${wp:-}" ] && [ -f "$wp" ] && command -v hsetroot >/dev/null; then
    hsetroot -cover "$wp" >/dev/null 2>&1 && return 0
  fi
  if command -v hsetroot >/dev/null; then
    hsetroot -solid "#1e2330" >/dev/null 2>&1 && return 0
  fi
  xsetroot -solid "#1e2330" >/dev/null 2>&1 || true
}

# Re-entered inside dbus-run-session.
if [ "${AGENTPC_SESSION_INNER:-0}" = "1" ]; then
  paint_wallpaper
  xfwm4 --compositor=off &
  if command -v picom >/dev/null; then
    picom --config /dev/null --backend xrender --no-vsync --no-frame-pacing --no-use-damage &
  fi
  # xfwm4 can reset the root pixmap as it starts; paint again once it is up.
  sleep 0.4
  paint_wallpaper
  xfce4-panel &
  PANEL=$!
  sleep 0.8
  paint_wallpaper
  # Refresh the tone if the session is still up when the schedule rolls over.
  (
    while true; do
      sleep 60
      paint_wallpaper
    done
  ) &
  wait "$PANEL"
  exit $?
fi

install_appearance
setxkbmap -layout us,ru -option grp:alt_shift_toggle 2>/dev/null || true
xset s off -dpms 2>/dev/null || true
paint_wallpaper

export AGENTPC_SESSION_INNER=1
exec dbus-run-session -- bash "$SCRIPT_DIR/$(basename "$0")"
