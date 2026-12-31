#!/bin/bash
# Testa a tela de bloqueio numa sessão aberta por iniciar.sh (1920x1080), inclusive quando ela cai.
# A senha da conta de teste vem em WIND_SENHA_TESTE. Não use com uma conta de verdade.
. "$(dirname "$0")/contexto.sh"
[ -n "$WIND_SENHA_TESTE" ] || { echo "falta WIND_SENHA_TESTE"; exit 2; }
fails=0
ok() { if [ "$2" = 1 ]; then echo "certo  $1"; else echo "ERRADO $1"; fails=$((fails + 1)); fi; }
screen() { pgrep -u "$(id -u)" -f -- '--tela-de-bloqueio' | head -1; }
watcher() { pgrep -u "$(id -u)" -f 'wind-shell bloquear' | head -1; }
# Cor de um ponto. O papel de parede ali é quase branco; no bloqueio ele fica escuro.
point() { grim -g "${1:-300,1000} 1x1" -t ppm - | tail -c 3 | od -An -tu1 | awk '{print $1}'; }
hidden() { [ "$(point)" -lt 200 ] && echo 1 || echo 0; }
type_in() { wtype -k Shift_L; wtype "$1"; wtype -k Return; }
wait_for() { for _ in $(seq 60); do [ -n "$($1)" ] && return; sleep .1; done; }
lock() { setsid wind-shell bloquear >>"$WIND_TEST_DIR/bloqueio.log" 2>&1 & wait_for screen; sleep 1.2; }
open_screen() { [ -z "$(watcher)" ] && [ "$(hidden)" = 0 ] && echo 1 || echo 0; }
pt 900 200 none

ok "área de trabalho à vista antes" "$(open_screen)"
lock
ok "bloqueia e esconde a área de trabalho" "$(hidden)"
[ "$(screen)" ] && ok "a memória da tela é protegida" "$([ -r /proc/$(screen)/environ ] && echo 0 || echo 1)"
type_in "senha errada"; sleep 3
ok "senha errada continua bloqueado" "$([ -n "$(screen)" ] && hidden)"
wtype -k Shift_L; wtype -k Return; sleep .5; wtype -k Return; sleep 3
ok "senha vazia continua bloqueado" "$([ -n "$(screen)" ] && hidden)"
wind-shell bloquear; ok "segundo bloqueio não atrapalha o primeiro" "$([ "$(pgrep -u "$(id -u)" -fc -- '--tela-de-bloqueio')" = 1 ] && echo 1)"
type_in "$WIND_SENHA_TESTE"; sleep 1.5
ok "senha certa libera" "$(open_screen)"

lock
first=$(screen); kill -9 "$first"
# Olha a tela sem parar enquanto a tela de bloqueio está fora do ar.
seen=0; n=0
while [ -z "$(screen)" ] || [ $n -lt 25 ]; do [ "$(hidden)" = 1 ] || seen=1; n=$((n + 1)); [ $n -gt 80 ] && break; done
ok "caiu: a área de trabalho nunca aparece ($n olhadas)" "$([ $seen = 0 ] && echo 1)"
ok "caiu: a tela de bloqueio volta sozinha" "$([ -n "$(screen)" ] && [ "$(screen)" != "$first" ] && echo 1)"
type_in "$WIND_SENHA_TESTE"; sleep 1.5
ok "caiu: a senha certa libera depois" "$(open_screen)"

lock
for _ in 1 2 3 4 5; do kill -9 "$(screen)"; sleep .2; wait_for screen; sleep .5; done; sleep 1
ok "cinco quedas: continua bloqueado, na tela simples" "$(pgrep -u "$(id -u)" -f -- '--tela-de-bloqueio simples' >/dev/null && hidden)"
type_in "$WIND_SENHA_TESTE"; sleep 1.5
ok "cinco quedas: a senha certa ainda libera" "$(open_screen)"

lock
kill -9 "$(watcher)"; kill -9 "$(screen)"; sleep 1
ok "sem vigia e sem tela: continua escondido" "$(hidden)"
lock
ok "sem vigia: bloquear de novo (Super + L) recupera" "$([ -n "$(screen)" ] && hidden)"
type_in "$WIND_SENHA_TESTE"; sleep 1.5
ok "sem vigia: e a senha libera" "$(open_screen)"

lock
wlr-randr --output HEADLESS-1 --custom-mode 1366x768; sleep 1.5
ok "mudar o tamanho da tela mantém bloqueado" "$([ -n "$(screen)" ] && [ "$(point 300,700)" -lt 200 ] && echo 1)"
wlr-randr --output HEADLESS-1 --off; sleep 1; wlr-randr --output HEADLESS-1 --on --custom-mode 1920x1080; sleep 2
ok "desligar e ligar o monitor mantém bloqueado" "$([ -n "$(screen)" ] && hidden)"
type_in "$WIND_SENHA_TESTE"; sleep 2.5
ok "e a senha certa libera" "$(open_screen)"

lock; pkill -u "$(id -u)" -9 -x wind-shell -f 'wind-shell$' 2>/dev/null; kill -9 $(pgrep -u "$(id -u)" -x wind-shell | grep -v -e "^$(watcher)$" -e "^$(screen)$") 2>/dev/null; sleep .5
ok "a interface cair não libera a tela" "$([ -n "$(screen)" ] && hidden)"
pkill -u "$(id -u)" -USR1 wind-shell; sleep 1.5
ok "SIGUSR1 não libera a tela sem senha" "$([ -n "$(watcher)" ] && hidden)"
type_in "$WIND_SENHA_TESTE"; sleep 1.5
ok "a senha certa ainda libera depois do sinal" "$(open_screen)"
if [ -f "$WIND_TEST_DIR/bloqueio.log" ] && ! grep -qF -- "$WIND_SENHA_TESTE" "$WIND_TEST_DIR/bloqueio.log"; then
    ok "a senha não aparece no registro" 1
else
    ok "a senha não aparece no registro" 0
fi
[ $fails = 0 ] && echo "tudo certo" || echo "$fails erro(s)"
exit $fails
