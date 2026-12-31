#!/bin/sh
# Copia a Wind já compilada para DESTDIR (usado pelo pacote .deb).
set -e
cd "$(dirname "$0")"
d="${DESTDIR:-}"
bin="${WIND_BIN:-target/release/wind-shell}"
install -Dm755 "$bin" "$d/usr/bin/wind-shell"
install -Dm755 data/bin/wind-session data/bin/wind-janela data/bin/wind-entrada data/bin/wind-projeto -t "$d/usr/bin"
install -Dm644 data/labwc/* -t "$d/usr/share/wind/labwc"
install -Dm644 data/entrada/* -t "$d/usr/share/wind/entrada"
install -Dm644 data/molduras/* -t "$d/usr/share/wind/molduras"
install -Dm644 data/wallpapers/* -t "$d/usr/share/wind/wallpapers"

# Preferências que os aplicativos GTK leem: os padrões da Wind e um arquivo pronto por tema e cor.
mkdir -p "$d/usr/share/wind/dconf"
dconf compile "$d/usr/share/wind/dconf/padroes" data/dconf/padroes
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
locked() { # arquivo chave=valor...
    rm -rf "$t/k"; mkdir -p "$t/k/locks"
    echo "[org/gnome/desktop/interface]" > "$t/k/wind"
    out="$1"; shift
    for kv in "$@"; do
        echo "${kv%%=*}='${kv#*=}'" >> "$t/k/wind"
        echo "/org/gnome/desktop/interface/${kv%%=*}" >> "$t/k/locks/wind"
    done
    dconf compile "$d/usr/share/wind/dconf/$out" "$t/k"
}
for c in slate red orange yellow green teal blue purple pink; do
    locked "claro-$c" color-scheme=prefer-light "accent-color=$c"
    locked "escuro-$c" color-scheme=prefer-dark "accent-color=$c"
done
for y in Yaru Yaru-red Yaru-yellow Yaru-olive Yaru-prussiangreen Yaru-blue Yaru-purple Yaru-magenta Yaru-sage Adwaita; do
    for g in "$y" "$y-dark"; do locked "gtk-$g" "gtk-theme=$g"; done
    # Sem trava: vale enquanto a pessoa não escolher outros ícones.
    [ "$y" = Adwaita ] && continue
    rm -rf "$t/k"; mkdir -p "$t/k"
    printf "[org/gnome/desktop/interface]\nicon-theme='%s'\n" "$y" > "$t/k/wind"
    dconf compile "$d/usr/share/wind/dconf/icones-$y" "$t/k"
done

# Moldura das janelas. Os botões são iguais aos das configurações: um jogo para fundo escuro e outro para claro.
botao() { # tema nome cor-ativa cor-apagada desenho
    for par in "active $3" "inactive $4"; do
        printf '<svg xmlns="http://www.w3.org/2000/svg" width="28" height="28" viewBox="0 0 28 28"><path d="%s" fill="none" stroke="%s" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>\n' \
            "$5" "${par#* }" > "$d/usr/share/themes/$1/labwc/$2-${par%% *}.svg"
    done
}
moldura() { # tema cor-ativa cor-apagada
    install -Dm644 data/themes/Wind/labwc/themerc -t "$d/usr/share/themes/$1/labwc"
    botao "$1" iconify "$2" "$3" "M9 14h10"
    botao "$1" max "$2" "$3" "M10.5 9.5h7a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1z"
    botao "$1" max_toggled "$2" "$3" "M9.5 11.5h6a1 1 0 0 1 1 1v6h-6a1 1 0 0 1-1-1zM12 9h6a1 1 0 0 1 1 1v6"
    botao "$1" close "$2" "$3" "M9.7 9.7l8.6 8.6M18.3 9.7l-8.6 8.6"
}
moldura Wind '#ffffff' '#8a8a8a'
moldura Wind-claro '#17181b' '#8a8c92'
install -Dm644 data/session/wind.desktop -t "$d/usr/share/wayland-sessions"
install -Dm644 data/session/wind-janela.desktop -t "$d/usr/share/applications"
install -Dm644 data/session/io.github.elias001011.Wind.Configuracoes.desktop data/session/io.github.elias001011.Wind.Ambientes.desktop -t "$d/usr/share/applications"
install -Dm644 data/session/wind-configuracoes.svg data/session/wind-ambientes.svg -t "$d/usr/share/icons/hicolor/scalable/apps"
install -Dm644 data/session/wind.svg -t "$d/usr/share/icons/hicolor/scalable/apps"
install -Dm644 data/systemd/wind-session.target -t "$d/usr/lib/systemd/user"
# A limpeza automática fica parada até a pessoa ligar.
install -Dm644 data/systemd/wind-limpeza.service data/systemd/wind-limpeza.timer -t "$d/usr/lib/systemd/system"
install -Dm755 data/apt/wind-aviso -t "$d/usr/lib/wind"
install -Dm644 data/apt/70wind-aviso -t "$d/etc/apt/apt.conf.d"
install -Dm644 data/pam/wind-bloqueio -t "$d/etc/pam.d"
install -Dm644 data/portal/wind-portals.conf -t "$d/usr/share/xdg-desktop-portal"
install -Dm644 data/portal/Wind -t "$d/etc/xdg/xdg-desktop-portal-wlr"
install -Dm644 data/portal/wind.portal -t "$d/usr/share/xdg-desktop-portal/portals"
install -Dm755 data/atualizar/wind-atualizar data/atualizar/wind-sistema data/atualizar/wind-firewall data/atualizar/wind-saude -t "$d/usr/lib/wind"
install -Dm644 data/atualizar/wind-firewall.nft -t "$d/usr/lib/wind"
install -Dm644 data/systemd/wind-firewall.service -t "$d/usr/lib/systemd/system"
install -Dm644 data/atualizar/io.github.elias001011.wind.policy -t "$d/usr/share/polkit-1/actions"

# De onde vêm as versões novas. Só existe depois de criada a chave que assina os pacotes (publicar/LEIA-ME.md).
if [ -s publicar/wind.asc ]; then
    install -Dm644 publicar/wind.asc -t "$d/usr/share/keyrings"
    install -Dm644 publicar/wind.sources -t "$d/etc/apt/sources.list.d"
fi
