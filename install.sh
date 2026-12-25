#!/bin/sh
# Copia a Wind já compilada para DESTDIR (usado pelo pacote .deb).
set -e
cd "$(dirname "$0")"
d="${DESTDIR:-}"
bin="${WIND_BIN:-target/release/wind-shell}"
install -Dm755 "$bin" "$d/usr/bin/wind-shell"
install -Dm755 data/bin/wind-session data/bin/wind-janela -t "$d/usr/bin"
install -Dm644 data/labwc/* -t "$d/usr/share/wind/labwc"
# Mesma configuração, com a moldura em grafite por cima.
install -Dm644 data/labwc-escuro/themerc-override -t "$d/usr/share/wind/labwc-escuro"
for f in data/labwc/*; do ln -sf "../labwc/$(basename "$f")" "$d/usr/share/wind/labwc-escuro/"; done
install -Dm644 data/wallpapers/* -t "$d/usr/share/wind/wallpapers"
install -Dm644 data/dconf/dconf-profile -t "$d/usr/share/wind"
dconf compile "$d/usr/share/wind/dconf-defaults" data/dconf/defaults.d
install -Dm644 data/themes/Wind/labwc/themerc -t "$d/usr/share/themes/Wind/labwc"
install -Dm644 data/session/wind.desktop -t "$d/usr/share/wayland-sessions"
install -Dm644 data/session/wind-janela.desktop -t "$d/usr/share/applications"
install -Dm644 data/session/wind.svg -t "$d/usr/share/icons/hicolor/scalable/apps"
install -Dm644 data/systemd/wind-session.target -t "$d/usr/lib/systemd/user"
install -Dm644 data/pam/wind-bloqueio -t "$d/etc/pam.d"
install -Dm644 data/portal/wind-portals.conf -t "$d/usr/share/xdg-desktop-portal"
