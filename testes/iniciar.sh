#!/bin/bash
# Sobe a Wind sem monitor, com sistema falso, para testes automáticos.
# Uso: iniciar.sh [notebook|desktop] [largura x altura]
kind=${1:-notebook}; size=${2:-1920x1080}
here=$(cd "$(dirname "$0")" && pwd)
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/tmp/wind-run}; mkdir -p -m700 "$XDG_RUNTIME_DIR"
cd "$HOME"; export LANG=${IDIOMA:-pt_BR.UTF-8} DCONF_PROFILE=/usr/share/wind/dconf-profile XDG_CURRENT_DESKTOP=Wind:wlroots
# BARRAMENTO=endereço usa um sistema de verdade (polkit, por exemplo) no lugar do falso.
if [ -z "$BARRAMENTO" ]; then
    sys=$(dbus-daemon --session --fork --print-address=1 --print-pid=1)
    export DBUS_SYSTEM_BUS_ADDRESS=$(echo "$sys" | head -1)
else
    export DBUS_SYSTEM_BUS_ADDRESS=$BARRAMENTO
fi
ses=$(dbus-daemon --session --fork --print-address=1 --print-pid=1)
export DBUS_SESSION_BUS_ADDRESS=$(echo "$ses" | head -1)
[ -n "$BARRAMENTO" ] || "$here/sistema-falso.py" "$kind" > /tmp/wind-mock.log 2>&1 &
[ -n "$BARRAMENTO" ] || for _ in $(seq 50); do grep -q pronto /tmp/wind-mock.log && break; sleep .1; done
pipewire > /tmp/wind-pw.log 2>&1 & sleep .3
wireplumber > /tmp/wind-wp.log 2>&1 &
pipewire-pulse > /tmp/wind-pp.log 2>&1 &
sleep 1
pactl load-module module-null-sink sink_name=caixas sink_properties=device.description=Caixas >/dev/null
pactl load-module module-null-sink sink_name=fone sink_properties=device.description=Fone >/dev/null
pactl load-module module-null-sink media.class=Audio/Source/Virtual sink_name=mic sink_properties=device.description=Mic >/dev/null
pactl set-default-sink caixas; pactl set-default-source mic; pactl set-sink-volume caixas 62%
export WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=${TELAS:-1} WLR_LIBINPUT_NO_DEVICES=1
[ -n "$SESSAO_INTEIRA" ] && export XDG_SESSION_ID=1 || export WIND_NESTED=1
wind-session > /tmp/wind-labwc.log 2>&1 &
sleep 2
export WAYLAND_DISPLAY=wayland-0
wlr-randr --output HEADLESS-1 --custom-mode "$size"
export -p | grep -E 'DBUS_|XDG_RUNTIME|WAYLAND_DISPLAY|LANG|WIND_|DCONF|XDG_SESSION' > /tmp/wind-env
echo ok
