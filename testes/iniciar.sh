#!/bin/bash
# Sobe a Wind sem monitor, com sistema falso, para testes automáticos.
# Uso: iniciar.sh [notebook|desktop] [largura x altura]
set -eo pipefail
[ "${WIND_TESTE_DESCARTAVEL:-}" = 1 ] && [ "$(id -u)" != 0 ] || { echo "Use uma conta descartável sem root, com WIND_TESTE_DESCARTAVEL=1." >&2; exit 2; }
# Nunca inicia os mocks na sessão de áudio/Wayland que uma pessoa está usando.
if pgrep -u "$(id -u)" -x wind-shell >/dev/null; then
    echo "Já existe uma sessão Wind nesta conta; use outra conta descartável." >&2; exit 2
fi
kind=${1:-notebook}; size=${2:-1920x1080}
case "$kind" in notebook|desktop) ;; *) echo "perfil inválido" >&2; exit 2;; esac
here=$(cd "$(dirname "$0")" && pwd)
export WIND_TEST_DIR=$(mktemp -d /tmp/wind-test.XXXXXXXX)
chmod 700 "$WIND_TEST_DIR"
export XDG_RUNTIME_DIR="$WIND_TEST_DIR/run"; mkdir -m700 "$XDG_RUNTIME_DIR"
mkdir -m700 "$WIND_TEST_DIR/config" "$WIND_TEST_DIR/data" "$WIND_TEST_DIR/cache"
export XDG_CONFIG_HOME="$WIND_TEST_DIR/config" XDG_DATA_HOME="$WIND_TEST_DIR/data" XDG_CACHE_HOME="$WIND_TEST_DIR/cache"
export PULSE_SERVER="unix:$XDG_RUNTIME_DIR/pulse/native" PIPEWIRE_RUNTIME_DIR="$XDG_RUNTIME_DIR"
export LANG=${IDIOMA:-pt_BR.UTF-8} XDG_CURRENT_DESKTOP=Wind:wlroots
cd "$HOME"
unset DISPLAY WAYLAND_DISPLAY
# BARRAMENTO=endereço usa um sistema de verdade (polkit, por exemplo) no lugar do falso.
if [ -z "${BARRAMENTO:-}" ]; then
    sys=$(dbus-daemon --session --fork --print-address=1 --print-pid=1)
    export DBUS_SYSTEM_BUS_ADDRESS=$(echo "$sys" | head -1)
else
    export DBUS_SYSTEM_BUS_ADDRESS=$BARRAMENTO
fi
ses=$(dbus-daemon --session --fork --print-address=1 --print-pid=1)
export DBUS_SESSION_BUS_ADDRESS=$(echo "$ses" | head -1)
[ -n "${BARRAMENTO:-}" ] || "$here/sistema-falso.py" "$kind" > "$WIND_TEST_DIR/wind-mock.log" 2>&1 &
[ -n "${BARRAMENTO:-}" ] || for _ in $(seq 50); do grep -q pronto "$WIND_TEST_DIR/wind-mock.log" && break; sleep .1; done
pipewire > "$WIND_TEST_DIR/wind-pw.log" 2>&1 & sleep .3
wireplumber > "$WIND_TEST_DIR/wind-wp.log" 2>&1 &
pipewire-pulse > "$WIND_TEST_DIR/wind-pp.log" 2>&1 &
sleep 1
pactl load-module module-null-sink sink_name=caixas sink_properties=device.description=Caixas >/dev/null
pactl load-module module-null-sink sink_name=fone sink_properties=device.description=Fone >/dev/null
pactl load-module module-null-sink media.class=Audio/Source/Virtual sink_name=mic sink_properties=device.description=Mic >/dev/null
pactl set-default-sink caixas; pactl set-default-source mic; pactl set-sink-volume caixas 62%
# Brilho da tela e luz do teclado de mentira, só no notebook.
mkdir -p "$WIND_TEST_DIR/wind-backlight" "$WIND_TEST_DIR/wind-leds/input3::capslock"
if [ "$kind" = notebook ]; then
    mkdir -p "$WIND_TEST_DIR/wind-backlight/amdgpu_bl0" "$WIND_TEST_DIR/wind-leds/asus::kbd_backlight"
    echo 255 > "$WIND_TEST_DIR/wind-backlight/amdgpu_bl0"/max_brightness; echo 160 > "$WIND_TEST_DIR/wind-backlight/amdgpu_bl0"/brightness
    echo 3 > "$WIND_TEST_DIR/wind-leds/asus::kbd_backlight/max_brightness"; echo 2 > "$WIND_TEST_DIR/wind-leds/asus::kbd_backlight/brightness"
fi
export WIND_BACKLIGHT="$WIND_TEST_DIR/wind-backlight" WIND_LEDS="$WIND_TEST_DIR/wind-leds"
export WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=${TELAS:-1} WLR_LIBINPUT_NO_DEVICES=1
[ -n "${SESSAO_INTEIRA:-}" ] && export XDG_SESSION_ID=1 || export WIND_NESTED=1
wind-session > "$WIND_TEST_DIR/wind-labwc.log" 2>&1 &
# Numa máquina ocupada o compositor demora: sem esperar, a tela ficaria no tamanho errado e os testes falhariam à toa.
for _ in $(seq 100); do [ -S "$XDG_RUNTIME_DIR/wayland-0" ] && break; sleep .1; done; [ -S "$XDG_RUNTIME_DIR/wayland-0" ] || { echo "Compositor de teste não abriu. Veja $WIND_TEST_DIR." >&2; exit 1; }; sleep 1.5
export WAYLAND_DISPLAY=wayland-0
[ -n "${WIND_NESTED:-}" ] && export DCONF_PROFILE=$XDG_RUNTIME_DIR/wind-janela/dconf-profile || export DCONF_PROFILE=$XDG_RUNTIME_DIR/wind/dconf-profile
for _ in $(seq 20); do
    wlr-randr --output HEADLESS-1 --custom-mode "$size" 2>/dev/null || true
    wlr-randr | grep "$size px.*current" >/dev/null && break
    sleep .5
done
wlr-randr | grep "$size px.*current" >/dev/null || { echo "Resolução simulada não foi aplicada." >&2; exit 1; }
(umask 077; export -p | grep -E 'DBUS_|XDG_(RUNTIME|CONFIG_HOME|DATA_HOME|CACHE_HOME)|WAYLAND_DISPLAY|LANG|WIND_|DCONF|XDG_SESSION|PULSE_SERVER|PIPEWIRE_RUNTIME_DIR' > "$WIND_TEST_DIR/env")
echo "ok — source $WIND_TEST_DIR/env"
