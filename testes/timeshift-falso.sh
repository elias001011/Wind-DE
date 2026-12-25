#!/bin/bash
# Faz de conta que é o Timeshift, para testar a página Restauração sem um disco de verdade.
# No ambiente de teste, copie por cima de /usr/bin/timeshift.
d=/tmp/pontos-falsos; mkdir -p $d
case "$1" in
--list) echo "Num     Name                 Tags  Description  "; n=0; for f in $(ls $d); do echo "$n    >  $f  O     $(cat $d/$f)"; n=$((n + 1)); done ;;
--create) while [ $# -gt 0 ]; do [ "$1" = --comments ] && t=$2; shift; done; sleep 1; echo "$t" >$d/$(date +%Y-%m-%d_%H-%M-%S) ;;
--delete) while [ $# -gt 0 ]; do [ "$1" = --snapshot ] && rm "$d/$2"; shift; done ;;
esac
