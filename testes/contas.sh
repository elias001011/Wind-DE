#!/bin/sh
# Testa apenas o miolo do ajudante de contas, com comandos de sistema falsos.
# Não toca nas contas, senhas ou pastas reais.
set -eu
repo=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/home"
cat > "$tmp/passwd" <<'PASSWD'
root:x:0:0:root:/root:/bin/bash
servico:x:996:996::/var/lib/servico:/usr/sbin/nologin
propria:x:1000:1000:Minha Conta:/home/propria:/bin/bash
outra:x:1001:1001:Outra,P:/home/outra:/bin/bash
PASSWD
# Testar o mesmo caso do código instalado, redirecionando a consulta e as pastas ao diretório temporário.
{
    cat <<'MOCKS'
#!/bin/sh
recusar() { printf '%s\n' "$1"; exit 2; }
export LC_ALL=C.UTF-8 PKEXEC_UID=1000
getent() { [ "$2" = outra ]; }
useradd() { printf 'useradd %s\n' "$*" >> "$TRACE"; }
usermod() { printf 'usermod %s\n' "$*" >> "$TRACE"; }
passwd() {
    if [ "$1" = -S ]; then
        printf '%s %s 2026-12-31 0 99999 7 -1\n' "$2" "${ESTADO-P}"
    else
        printf 'passwd %s\n' "$*" >> "$TRACE"
    fi
}
userdel() { printf 'userdel %s\n' "$*" >> "$TRACE"; }
chpasswd() {
    IFS= read -r line
    case "$line" in outra:12345678 | nova:12345678) ;; *) return 3 ;; esac
    # Só registra o nome recebido, nunca a senha.
    printf 'chpasswd %s\n' "${line%%:*}" >> "$TRACE"
    [ "${FALHA_SENHA-}" != 1 ]
}
case "$1" in
MOCKS
    awk '/^conta\)/ { in_case=1 } /^idioma\)/ { in_case=0 } in_case' "$repo/data/atualizar/wind-sistema" |
        sed "s@/etc/passwd@$tmp/passwd@g; s@/home/\\\$login@$tmp/home/\\\$login@g"
    printf '%s\n' 'esac'
} > "$tmp/ajudante"
export TRACE="$tmp/trace"
: > "$TRACE"
run() { printf '%s\n' "${SENHA-}" | sh "$tmp/ajudante" conta "$@"; }
refuses() {
    : > "$TRACE"
    if run "$@" >/dev/null 2>&1; then
        printf 'aceitou pedido inválido: %s\n' "$*" >&2; exit 1
    fi
    [ ! -s "$TRACE" ] || { echo "executou comando para pedido inválido: $*" >&2; exit 1; }
}
refuses criar ../etc
refuses criar A
refuses criar 'a:b'
refuses criar "$(printf '%033d' 0 | sed 's/^0/a/')"
SENHA=curta refuses criar nova
SENHA=12345678 refuses criar outra
mkdir "$tmp/home/ocupada"
SENHA=12345678 refuses criar ocupada
ln -s "$tmp/inexistente" "$tmp/home/ligacao"
SENHA=12345678 refuses criar ligacao
refuses criar nova argumento
refuses nome propria 'Novo Nome'
refuses nome root 'Novo Nome'
refuses nome servico 'Novo Nome'
refuses nome outra 'Nome:ruim'
ESTADO=L SENHA=12345678 refuses senha outra
SENHA=12345678 run criar nova
grep -q '^useradd .* -- nova$' "$TRACE"
grep -q '^chpasswd nova$' "$TRACE"
! grep -q '12345678' "$TRACE"
: > "$TRACE"
SENHA=12345678 run senha outra
[ "$(cat "$TRACE")" = 'chpasswd outra' ]
: > "$TRACE"
run nome outra 'Novo Nome'
grep -q '^usermod -c Novo Nome,P -- outra$' "$TRACE"
: > "$TRACE"
if SENHA=12345678 FALHA_SENHA=1 run criar nova >/dev/null 2>&1; then exit 1; fi
grep -q '^passwd -l nova$' "$TRACE"
grep -q '^userdel -r -- nova$' "$TRACE"
printf '%s\n' 'Contas: validação, senha por pipe, renomeação e rollback corretos.'
