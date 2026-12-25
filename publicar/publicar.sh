#!/bin/bash
# Assina o pacote pronto em dist/ e cria a release com ele e o repositório apt. Chamado pela ação do GitHub.
#
#   WIND_CHAVE=<chave secreta> publicar/publicar.sh <tag>
#
# A release nasce como rascunho e só aparece quando todos os arquivos já subiram, então ninguém pega metade.
# Uma versão com "-" (v0.7.0-beta.1) vira pré-lançamento: não chega a quem atualiza, só a quem baixar à mão.
set -euo pipefail
cd "$(dirname "$0")/.."
tag="$1"
[ -n "${WIND_CHAVE:-}" ] || { echo "Falta o segredo WIND_CHAVE. Veja publicar/LEIA-ME.md." >&2; exit 1; }
[ -s publicar/wind.asc ] || { echo "Falta a chave pública publicar/wind.asc. Veja publicar/LEIA-ME.md." >&2; exit 1; }
novos=(dist/wind_*_amd64.deb)
[ ${#novos[@]} = 1 ] && [ -s "${novos[0]}" ] || { echo "Esperava um pacote em dist/." >&2; exit 1; }

t=$(mktemp -d)
export GNUPGHOME="$t/gpg"
trap 'gpgconf --kill all 2>/dev/null || true; rm -rf "$t"' EXIT
mkdir -m700 "$GNUPGHOME"
gpg --batch --quiet --import <<<"$WIND_CHAVE"
unset WIND_CHAVE

# O pacote da release anterior vai junto: quem leu a lista antes da troca ainda consegue baixar.
mkdir "$t/antes"
anterior=$(gh release list --exclude-drafts --exclude-pre-releases --limit 1 --json tagName --jq '.[].tagName')
if [ -n "$anterior" ]; then
    gh release download "$anterior" --pattern "wind_${anterior#v}_amd64.deb" --dir "$t/antes"
fi
publicar/repositorio.sh Wind "$t/release" "${novos[0]}" $(find "$t/antes" -name '*.deb')

# Confere com a chave pública que vai no pacote, como o apt de cada pessoa vai fazer.
gpg --dearmor < publicar/wind.asc > "$t/publica.gpg"
gpgv --keyring "$t/publica.gpg" --output /dev/null "$t/release/InRelease" ||
    { echo "A chave do segredo não é a de publicar/wind.asc." >&2; exit 1; }

git log --format='- %s' ${anterior:+"$anterior.."}"$tag" > "$t/notas"
tipo=(--latest)
case "$tag" in *-*) tipo=(--prerelease --latest=false) ;; esac
gh release create "$tag" "$t/release"/* --verify-tag --draft --title "Wind ${tag#v}" --notes-file "$t/notas"
gh release edit "$tag" --draft=false "${tipo[@]}"
