#!/bin/bash
# Testa apagar a tela depois de um tempo parado, com 2,5 segundos no lugar de 10 minutos.
. "$(dirname "$0")/contexto.sh"
fails=0
ok() { if [ "$2" = 1 ]; then echo "certo  $1"; else echo "ERRADO $1"; fails=$((fails + 1)); fi; }
# Com a tela apagada o compositor não entrega imagem.
dark() { timeout 1 grim -g "10,10 1x1" /dev/null 2>/dev/null && echo 0 || echo 1; }
lit() { [ "$(dark)" = 0 ] && echo 1 || echo 0; }
inhibit() { gdbus call --session -d org.freedesktop.ScreenSaver -o /org/freedesktop/ScreenSaver -m org.freedesktop.ScreenSaver.Inhibit teste filme; }
pkill -u "$(id -u)" -9 -x wind-shell; sleep .3
WIND_APAGAR_MS=2500 setsid wind-shell >"$WIND_TEST_DIR/parada.log" 2>&1 &
sleep 1.5; pt 900 200 none; sleep 1
ok "acesa antes do tempo" "$(lit)"
sleep 2.5; ok "apaga depois do tempo parado" "$(dark)"
pt 905 205 none; sleep .4; ok "acende ao mexer" "$(lit)"
foot -F sleep 60 2>/dev/null & fullscreen=$!; sleep 6; ok "tela cheia mantém acesa" "$(lit)"
kill "$fullscreen"; sleep 6; ok "volta a apagar quando a tela cheia acaba" "$(dark)"
pt 900 200 none; sleep .3
# O pedido vale enquanto o programa que pediu existir.
python3 - <<'P' &
import time
from gi.repository import Gio, GLib
b = Gio.bus_get_sync(Gio.BusType.SESSION)
s = "org.freedesktop.ScreenSaver"
b.call_sync(s, "/ScreenSaver", s, "Inhibit", GLib.Variant("(ss)", ("teste", "filme")), None, 0, 3000)
time.sleep(6)
P
sleep 5.5; ok "pedido de aplicativo mantém acesa" "$(lit)"
sleep 6; ok "programa fechou sem avisar: volta a apagar" "$(dark)"
pkill -u "$(id -u)" -9 -x wind-shell; sleep .3; setsid wind-shell >"$WIND_TEST_DIR/parada.log" 2>&1 & sleep 1.5
ok "interface que caiu com a tela apagada volta acesa" "$(lit)"
# Suspender por tempo parado usa a mesma conta; o logind de mentira só anota o pedido.
before=$(grep -c 'energia Suspend' "$WIND_TEST_DIR/wind-mock.log")
pkill -u "$(id -u)" -9 -x wind-shell; sleep .3; WIND_APAGAR_MS=0 WIND_SUSPENDER_MS=1500 setsid wind-shell >"$WIND_TEST_DIR/parada.log" 2>&1 &
sleep 1.2; pt 910 210 none; sleep 3
ok "suspende depois do tempo parado, uma vez" "$([ $(($(grep -c 'energia Suspend' "$WIND_TEST_DIR/wind-mock.log") - before)) = 1 ] && echo 1)"
[ $fails = 0 ] && echo "tudo certo" || echo "$fails erro(s)"
exit $fails
