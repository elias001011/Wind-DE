#!/bin/bash
# Faz de conta que é o Timeshift, para testar a página Restauração sem um disco de verdade.
# Apenas em ambiente descartável, copie por cima de /usr/bin/timeshift.
set -eu
umask 077
d=/tmp/pontos-falsos-$(id -u)
mkdir -m700 "$d" 2>/dev/null || true
[ -d "$d" ] && [ ! -L "$d" ] && [ -O "$d" ] || exit 1
valid() { [[ "$1" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}_[0-9]{2}-[0-9]{2}-[0-9]{2}$ ]]; }
case "${1:-}" in
--list)
    echo "Num     Name                 Tags  Description  "
    n=0
    shopt -s nullglob
    for f in "$d"/*; do
        name=${f##*/}
        if valid "$name" && [ -f "$f" ] && [ ! -L "$f" ]; then
            echo "$n    >  $name  O     $(cat -- "$f")"; n=$((n + 1))
        fi
    done ;;
--create)
    text=
    while [ $# -gt 0 ]; do
        if [ "$1" = --comments ]; then [ $# -ge 2 ] || exit 2; text=$2; shift; fi
        shift
    done
    sleep 1
    # Não segue ou sobrescreve um arquivo existente com o mesmo nome.
    (set -C; printf '%s\n' "$text" > "$d/$(date +%Y-%m-%d_%H-%M-%S)") ;;
--delete)
    while [ $# -gt 0 ]; do
        if [ "$1" = --snapshot ]; then
            [ $# -ge 2 ] && valid "$2" && [ ! -L "$d/$2" ] && [ -f "$d/$2" ] || exit 2
            rm -- "$d/$2"; exit
        fi
        shift
    done
    exit 2 ;;
*) exit 2 ;;
esac
