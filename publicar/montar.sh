#!/bin/sh
# Compila, testa e empacota a Wind dentro de um contêiner limpo do Debian Testing. Chamado pela ação do GitHub.
# Aqui não entra a chave de assinatura nem senha nenhuma.
#
#   publicar/montar.sh <tag>      a tag é "v" e a versão do Cargo.toml: v0.6.0, ou v0.7.0-beta.1 para testes.
#                                 Com "teste" no lugar dela, só compila e confere.
set -e
cd "$(dirname "$0")/.."
versao=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ "$1" = teste ] || [ "$1" = "v$versao" ] || { echo "A tag é $1, mas o Cargo.toml diz $versao." >&2; exit 1; }
export DEBIAN_FRONTEND=noninteractive
apt-get -q update
apt-get -q -y install --no-install-recommends build-essential ca-certificates cargo dconf-cli dpkg-dev pkg-config xz-utils \
    libgtk-4-dev libgtk4-layer-shell-dev libpam0g-dev libpolkit-agent-1-dev libpulse-dev
cargo test --workspace --locked
./empacotar.sh
