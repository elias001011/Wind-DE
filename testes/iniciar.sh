#!/bin/bash
# Sobe a Wind sem monitor, com sistema falso, para testes automáticos.
# Uso: iniciar.sh [notebook|desktop] [largura x altura]
kind=${1:-notebook}; size=${2:-1920x1080}
here=$(cd "$(dirname "$0")" && pwd)
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/tmp/wind-run}; mkdir -p -m700 "$XDG_RUNTIME_DIR"
cd "$HOME"; export LANG=${IDIOMA:-pt_BR.UTF-8} XDG_CURRENT_DESKTOP=Wind:wlroots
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
# Brilho da tela e luz do teclado de mentira, só no notebook.
rm -rf /tmp/wind-backlight /tmp/wind-leds; mkdir -p /tmp/wind-backlight /tmp/wind-leds/input3::capslock
if [ "$kind" = notebook ]; then
    mkdir -p /tmp/wind-backlight/amdgpu_bl0 "/tmp/wind-leds/asus::kbd_backlight"
    echo 255 > /tmp/wind-backlight/amdgpu_bl0/max_brightness; echo 160 > /tmp/wind-backlight/amdgpu_bl0/brightness
    echo 3 > "/tmp/wind-leds/asus::kbd_backlight/max_brightness"; echo 2 > "/tmp/wind-leds/asus::kbd_backlight/brightness"
fi
export WIND_BACKLIGHT=/tmp/wind-backlight WIND_LEDS=/tmp/wind-leds
export WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=${TELAS:-1} WLR_LIBINPUT_NO_DEVICES=1
[ -n "$SESSAO_INTEIRA" ] && export XDG_SESSION_ID=1 || export WIND_NESTED=1
wind-session > /tmp/wind-labwc.log 2>&1 &
# Numa máquina ocupada o compositor demora: sem esperar, a tela ficaria no tamanho errado e os testes falhariam à toa.
for _ in $(seq 100); do [ -S "$XDG_RUNTIME_DIR/wayland-0" ] && break; sleep .1; done; sleep 1.5
export WAYLAND_DISPLAY=wayland-0
[ -n "$WIND_NESTED" ] && export DCONF_PROFILE=$XDG_RUNTIME_DIR/wind-janela/dconf-profile || export DCONF_PROFILE=$XDG_RUNTIME_DIR/wind/dconf-profile
for _ in $(seq 20); do
    wlr-randr --output HEADLESS-1 --custom-mode "$size" 2>/dev/null
    wlr-randr | grep -q "$size px.*current" && break
    sleep .5
done
export -p | grep -E 'DBUS_|XDG_RUNTIME|WAYLAND_DISPLAY|LANG|WIND_|DCONF|XDG_SESSION' > /tmp/wind-env
echo ok
