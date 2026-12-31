#!/bin/bash
# Memória e processador da interface parada. Uso: medir.sh [segundos] [espera]
. "$(dirname "$0")/contexto.sh"
s=${1:-40}
sleep "${2:-16}" # espera as threads temporárias acabarem
hz=$(getconf CLK_TCK)
for n in wind-shell labwc; do
    p=$(pgrep -u "$(id -u)" -x $n | head -1); [ -n "$p" ] || continue
    eval "a_${n//-/_}=$(awk '{print $14+$15}' /proc/$p/stat)"
    eval "c_${n//-/_}=$(cat /proc/$p/task/*/status | awk '/ctxt/{s+=$2} END{print s}')"
done
sleep "$s"
for n in wind-shell labwc; do
    p=$(pgrep -u "$(id -u)" -x $n | head -1); [ -n "$p" ] || continue
    a="a_${n//-/_}"; c="c_${n//-/_}"
    b=$(awk '{print $14+$15}' /proc/$p/stat); d=$(cat /proc/$p/task/*/status | awk '/ctxt/{s+=$2} END{print s}')
    awk -v n=$n '/^Rss:/{r=$2} /^Pss:/{p=$2} /^Private/{u+=$2} END{printf "%-10s RSS %.1f MB  PSS %.1f MB  só dela %.1f MB", n, r/1024, p/1024, u/1024}' /proc/$p/smaps_rollup
    echo "  processador $(((b - ${!a}) * 1000 / hz)) ms e $((d - ${!c})) despertares em ${s}s"
done
