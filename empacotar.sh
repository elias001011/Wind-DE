#!/bin/sh
# Compila e monta o pacote wind_<versão>_<arquitetura>.deb em dist/.
set -e
cd "$(dirname "$0")"
[ -n "$WIND_BIN" ] || cargo build --release --locked
# "0.7.0-beta.1" vira "0.7.0~beta.1", que o apt entende como anterior à 0.7.0. SUFIXO="~teste" faz o mesmo com a versão
# que já está no Cargo.toml, para a ISO de teste do Wind OS.
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1 | tr - '~')$SUFIXO
arch=$(dpkg --print-architecture)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
DESTDIR="$root/pkg" ./install.sh
install -Dm644 README.md -t "$root/pkg/usr/share/doc/wind"
{
    echo "Wind, ambiente gráfico"
    echo "https://github.com/elias001011/Wind-DE"
    echo
    echo "Copyright (C) 2026 Elias Nunes"
    echo
    echo "A Wind é software livre: você pode redistribuí-la e modificá-la nos termos da versão 3 da"
    echo "GNU General Public License (GPL-3.0-only), publicada pela Free Software Foundation."
    echo "Ela é distribuída na esperança de ser útil, mas SEM NENHUMA GARANTIA."
    echo "O texto completo está em /usr/share/common-licenses/GPL-3."
    echo
    cat licencas/terceiros.txt
} > "$root/pkg/usr/share/doc/wind/copyright"

# Descobre as bibliotecas e versões mínimas de verdade.
mkdir -p "$root/debian" "$root/pkg/DEBIAN" dist
printf 'Source: wind\n\nPackage: wind\nArchitecture: any\n' > "$root/debian/control"
libs=$(cd "$root" && dpkg-shlibdeps -O pkg/usr/bin/wind-shell 2>/dev/null | sed -n 's/^shlibs:Depends=//p')
cat > "$root/pkg/DEBIAN/control" <<C
Package: wind
Version: $version
Architecture: $arch
Maintainer: Wind <wind@localhost>
Section: x11
Priority: optional
Installed-Size: $(du -sk "$root/pkg/usr" | cut -f1)
Depends: $libs, labwc (>= 0.8), dbus-daemon, dconf-gsettings-backend, gsettings-desktop-schemas, pipewire-pulse, wireplumber, grim, xdg-utils, polkitd, pkexec, python3, dconf-cli, desktop-file-utils, shared-mime-info
Recommends: fonts-inter, xwayland, xdg-desktop-portal-gtk, xdg-desktop-portal-wlr, yaru-theme-icon, yaru-theme-gtk | gnome-themes-extra, qt6-gtk-platformtheme, network-manager, bluez, gnome-keyring, libpam-gnome-keyring, curl, upower, power-profiles-daemon | tuned-ppd, ddcutil, flatpak, udisks2, xdg-user-dirs, pci.ids
Suggests: greetd, xinit, gnome-software, gnome-software-plugin-flatpak, resources, wlsunset, wf-recorder, kdeconnect, fwupd, timeshift, gnome-online-accounts-gtk, wvkbd, orca, speech-dispatcher-espeak-ng, nftables, smartmontools, distrobox, podman
Description: ambiente gráfico Wind
 Dock, menu iniciar, ilha do sistema, notificações, bandeja, tela de bloqueio,
 papel de parede e configurações com atualizador, sobre o compositor labwc.
 Aparece como uma sessão a mais na tela de login e não altera o ambiente atual.
C
(cd "$root/pkg" && find etc -type f | sort | sed 's|^|/|') > "$root/pkg/DEBIAN/conffiles"
cat > "$root/pkg/DEBIAN/prerm" <<'C'
#!/bin/sh
# Ao desinstalar, a limpeza automática sai junto se estava ligada.
[ "$1" = remove ] && [ -d /run/systemd/system ] && systemctl disable --now wind-limpeza.timer 2>/dev/null
# Só a tabela que a Wind criou, pelo seu próprio serviço.
if [ "$1" = remove ] && [ -d /run/systemd/system ]; then
    systemctl disable --now wind-firewall.service 2>/dev/null
    # A tabela pode ter ficado carregada sem a unidade ativa. O ajudante
    # confere sua marca privada e só tira a tabela que criou, não outra.
    [ ! -x /usr/sbin/nft ] || /usr/lib/wind/wind-firewall stop
fi
[ "$1" = remove ] && rm -f /etc/systemd/system/wind-limpeza.timer.d/dez-dias.conf && rmdir /etc/systemd/system/wind-limpeza.timer.d 2>/dev/null
exit 0
C
chmod 755 "$root/pkg/DEBIAN/prerm"
dpkg-deb --root-owner-group -Zxz --build "$root/pkg" "dist/wind_${version}_${arch}.deb"
