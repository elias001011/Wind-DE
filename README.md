<p align="center">
  <img src="docs/banner.png" alt="Wind — the Wind OS desktop" width="100%">
</p>

<p align="center">
  <a href="https://github.com/elias001011/Wind-DE/releases/latest"><img alt="Latest version" src="https://img.shields.io/github/v/release/elias001011/Wind-DE?label=version&color=2ea44f"></a>
  <img alt="Rust + GTK4" src="https://img.shields.io/badge/Rust%20%2B%20GTK4-000000">
  <img alt="Wayland on labwc" src="https://img.shields.io/badge/Wayland-labwc-111111">
  <img alt="Made for Debian Testing" src="https://img.shields.io/badge/for-Debian%20Testing-a80030">
  <img alt="GPL-3.0 license" src="https://img.shields.io/badge/license-GPL--3.0-blue">
</p>

<p align="center"><strong>English</strong> · <a href="README.pt-BR.md">Português</a></p>

<h3 align="center">The <a href="https://github.com/elias001011/Wind-OS">Wind OS</a> desktop.<br>Light, beautiful, and nothing runs unless you ask.</h3>

> [!WARNING]
> **Not at version 1.0 yet.** Wind is already the daily desktop of the person building it, but it's only days old and still needs testing on varied hardware. We're calling a **rebellion** of developers and testers: install it, break it, tell us what happened, and help build it.

## Why it stands out

| | |
|---|---|
| 🪶 **One process** | The whole interface — dock, menu, island, settings — is one Rust + GTK4 program on top of the official **labwc** compositor. It sleeps until an event arrives and wakes once a minute for the clock. |
| 🎨 **Beautiful without costing you the GPU** | Drawing is done by the CPU: the interface doesn't take up the graphics card, which stays free for your game. Light, graphite or absolute black theme, accent color, and motion in everything that opens and closes. |
| 🏝️ **System island** | Sound, brightness, network, VPN, Bluetooth, power, tray, notifications and the music player in one place, in the corner of the screen. |
| 🗂️ **Workspaces that grow as you use them** | It starts with one; when you use the last one, a new empty one appears after it, up to nine. Window thumbnails, search, and dragging windows between workspaces. |
| ⚙️ **Settings that mean it** | Appearance, displays, sound, power, accounts, printers, phone, storage, restore and updates — all in one app, which truly closes: nothing stays running. |
| 🔄 **One polite updater** | apt and Flatpak in the same list, split into Wind DE, Wind OS, system and apps. It only checks when you ask and **never installs on its own**. |
| 🤫 **Off means it doesn't exist** | Weather, clipboard history, night light, cloud search, on-screen keyboard: whatever ships off doesn't run, doesn't check anything and doesn't show up until you turn it on. |
| 🔒 **Password outside the main process** | The lock screen and the password window run separately, only while they're on screen. A failure in the interface doesn't unlock the computer. |
| 🎮 **Built with games in mind** | Nothing pops up over a fullscreen game or video, the screen doesn't go dark in the middle, and system cleanup waits for the game to close. |
| 🧩 **Doesn't hijack your computer** | It comes in as one more session on the login screen. GNOME (or whatever you use) stays exactly as it was, and removing Wind is one command. |

## Screenshots

<p align="center">
  <img src="docs/desktop.jpg" alt="Wind desktop, with dock, system island and music player" width="100%">
  <br><em>Dock at the bottom, system island and music player on the right. The wallpaper is the house one: three mountains in the snow.</em>
</p>

## What's in it

- **Dock** centered at the bottom: start button and apps, exactly as wide as what's inside. It can move to another side of the screen, span the full width, go transparent and hide itself.
- **Start menu**: search, favorites, clock, app list (A to Z or by category) and session. Weather, if you turn it on, sits in a card next to the clock or in a pill by the buttons, with forecast and alerts on click.
- **Workspaces** with window thumbnails and search. It starts with one; when you use the last one, a new empty one appears after it, up to nine, and one that becomes empty disappears when you leave it. Dragging a window onto a thumbnail moves it there. Thumbnails need labwc 0.20 or newer; on older versions the icon shows instead.
- **System island** in the right corner, with icons on one side and the time on the other. The little arrow opens the tray, the bell opens notifications, and the rest opens the panel for sound, brightness, keyboard backlight, network, VPN, Bluetooth and power. The music player sits in a loose card next to the panel, and the note icon on the island opens just it.
- **Notifications**: a toast above the island, a list with "Clear" and "Do not disturb". Nothing appears over a fullscreen game or video.
- **Tray**: background apps like Steam and Discord. The little arrow only appears when there is one.
- **Lock screen** and **administrator password** in the same style.
- **Settings**: appearance, dock, menu, windows, displays and night light, sound, power, date and time, keyboard and mouse, accessibility, apps, accounts (your name and password, and your internet accounts), printers, phone, storage, restore and updates. It truly closes: nothing stays running.
- **One updater**: apt and Flatpak in the same list. It only checks when you ask, or once a day if you turn the switch on, and never installs on its own.
- **Outside apps** in the same look: GNOME apps, old GTK 3 ones and KDE ones follow the theme, font and color.
- Its own **wallpaper**: three mountains in the snow.

The interface runs in a single process (`wind-shell`, in Rust + GTK4), on top of the official **labwc** compositor. The lock screen and the password window run separately, and only while they're on screen: that way a failure in the interface doesn't unlock the computer, and the password never goes through the process that stays open all the time.

## Install

Made for Debian Testing. Download the `.deb` from the [latest version](https://github.com/elias001011/Wind-DE/releases/latest) and install it:

```sh
sudo apt install ./wind_*_amd64.deb
```

Later versions arrive through the Updates page, together with the system's.

GNOME (or whatever you use) stays exactly as it was. Wind comes in as one more option.

## Try it

**In a window**, without leaving your current desktop:

```sh
wind-janela
```

The Super key stays with the outside desktop; inside the window, click the start button. To close it: start menu, Log out. In this mode, notifications, locking and password prompts from the outside desktop stay with it; locking in there only locks the window.

**As a full session:** log out, pick your user on the login screen, click the gear and choose **Wind**. The "labwc" option next to it is the compositor itself, without the interface. To go back, log out and choose **Ubuntu** (or GNOME) in the same gear.

## Remove

```sh
sudo apt purge wind && sudo apt autoremove
rm -r ~/.config/wind    # only your Wind preferences
```

## If the lock screen or the password window fails

The lock screen checks the same password as your account. If it crashes, it comes back on its own, and the desktop stays hidden. If something still traps you:

1. Press **Super + L**, or the lock shortcut you chose. That reopens the lock screen if it disappeared.
2. Press **Ctrl + Alt + F3**, log in with your user and password in that terminal and run:
   ```sh
   pkill -USR1 wind-shell
   ```
   Come back with **Ctrl + Alt + F1** or **F2** (depends on the login screen).
3. As a last resort, in the same terminal, `pkill -x labwc` ends the Wind session and returns to the login screen. Anything unsaved is lost.

Afterwards, in Settings, **About**, "Problem report" gathers the versions, preferences and Wind and labwc messages into a text file. Nothing is sent. Your user name, computer name, weather city, displays and shortcut commands are left out. On the same page, "Restore defaults" undoes appearance and behavior changes, and you can undo that too.

If the administrator password window doesn't open, the command with `sudo` in a terminal still works the same.

The password rules live in `/etc/pam.d/wind-bloqueio`. Without that file Wind doesn't lock, so it never traps anyone.

## Switch or remove

You can install another desktop and remove Wind whenever you want. Before removing a package without which the computer would be left with no desktop, login screen, network, kernel or boot program, `apt` shows what will happen and asks you to type "sim". With another desktop installed it doesn't even ask. Without a terminal to ask in, the removal doesn't go ahead. People who build systems by script turn this off by creating `/etc/wind/sem-aviso`.

## Login screen

If you want, you can replace the computer's login screen with Wind's, which has the same look as the lock screen. It's optional, the package doesn't turn it on, and it uses **greetd**, which checks the password and opens the session. In `/etc/greetd/config.toml`:

```toml
[default_session]
command = "wind-entrada"
user = "_greetd"
```

With a single account, it asks for the password right away. With more than one, it starts with the last one used. The desktop choice only appears if another one is installed, including ones that still use X11, like Cinnamon and Xfce (those need the `xinit` package). No password is stored: on disk there's only the last user and their desktop, in `~_greetd/.cache/wind-entrada`.

## Shortcuts

These are the factory ones. In Settings, **Keyboard and mouse**, **Shortcuts**, almost all of them can be changed or removed, and you can create new ones for an app or a command.

| Key | What it does |
|---|---|
| Super | Start menu (type to search) |
| Super + A | System panel |
| Super + N | Notifications |
| Super + V | Clipboard history (ships off; the switch is in Keyboard and mouse) |
| Super + Z | Layouts: split the screen between windows (also with a right-click on maximize) |
| Super + Tab | Workspaces and windows |
| Ctrl + Super + arrows | Go to the workspace next door |
| Shift + Super + arrows | Take the window to the workspace next door |
| Ctrl + Alt + T | Terminal |
| Ctrl + Shift + Esc | System monitor, if one is installed |
| Super + I | Settings |
| Super + 1 to 9 | Open or bring up the app in that dock spot |
| Super + T | Use the dock from the keyboard |
| Super + B | Use the island and tray from the keyboard |
| Super + S | Shortcut button list (the button ships off; the choice is in Keyboard and mouse) |
| Super + L | Lock the screen |
| Super + E | Files |
| Super + arrows | Snap, maximize and restore the window |
| Super + F | Fullscreen |
| Super + Q or Alt + F4 | Close the window |
| Alt + Tab | Switch windows |
| Super + (+), (-) and 0 | Magnifier, with the switch in Accessibility |
| Super + M | Move the pointer from the keyboard, with the switch in Accessibility |
| Super + Alt + S | Turn the screen reader on and off |
| Print | Photo or video of the screen; while recording, stops |
| Shift + Print or Super + Shift + S | The same, with an area already picked |
| Ctrl + Print | Photo of the whole screen, right away |

In the dock and island from the keyboard: arrows move, Enter opens, the Menu key shows the options and Esc leaves. The brightness, volume and keyboard backlight keys and the power button work too.

In the dock: click opens, minimizes or brings back; middle-click opens another window; right-click shows the app's actions, pins, unpins and closes. In the start menu and in search, right-click also creates a desktop shortcut and uninstalls: the window shows what goes with it, what only it used and the config folders, and refuses to remove anything Wind or the system needs. In the panel, right-clicking a saved network or a paired Bluetooth device forgets it.

A downloaded program joins "Open file location" and "Uninstall" if its shortcut in `~/.local/share/applications` has `X-Wind-Caminho` (the file or folder), `X-Wind-Remover` (the command that removes it without asking) and, if there are any, `X-Wind-Dados` (the folders that are only its own, separated by `;`, deleted when the command gets `--dados`).

## Preferences

Almost everything is in the **Settings** app (Super + I) and applies right away. Underneath is the file `~/.config/wind/wind.conf`, with only what you changed:

```ini
[aparencia]
# light or dark (claro or escuro)
tema=escuro
# in dark: true is 100% black, false is graphite
preto_absoluto=true
# neutro, vermelho, laranja, amarelo, verde, turquesa, azul, roxo or rosa
destaque=azul
# size of the Wind interface only: 1 is the default. On short screens it already shrinks on its own.
escala=1

[fundo]
imagem=/caminho/da/imagem.png

[dock]
fixados=org.gnome.Ptyxis.desktop;firefox.desktop;org.gnome.Nautilus.desktop;
# flutuante (floating) or largura (full width)
estilo=flutuante
# embaixo, em-cima, esquerda or direita (bottom, top, left or right)
posicao=embaixo
tamanho=68
# in percent
transparencia=0
ocultar=false
# button that opens the workspaces
botao_areas=false

[menu]
favoritos=org.gnome.Ptyxis.desktop;steam.desktop;
# alfabetica (alphabetical) or categoria (category)
ordem=alfabetica
# false only hides: the favorites list stays saved
mostrar_favoritos=true
relogio=true
# menu, areas or nada (none)
botao=menu
tecla_super=menu

[sistema]
# sistema (system), pt or en; applies at the next login
idioma=sistema

[busca]
aplicativos=true
configuracoes=true
arquivos=true
internet=true
# asks the Nextcloud accounts
nuvem=false
web=https://www.google.com/search?q=%s

[janelas]
encaixar=true
maximizar=true
espaco=8
botoes_a_esquerda=false
foco_segue_o_mouse=false

[teclado e mouse]
# XKB names; empty follows the system
teclado=br
segundo_teclado=us(intl)
# super_espaco, alt_shift or caps_lock
trocar_teclado=super_espaco
# letters per second and milliseconds of delay
repeticao_velocidade=25
repeticao_espera=600
clique_duplo=500
# 24, 32, 48 or 64
ponteiro_tamanho=24
colar_botao_do_meio=true
touchpad_para_ao_digitar=true
touchpad_para_com_mouse=false
touchpad_dois_dedos=false
# in percent
touchpad_rolagem_velocidade=100

[atalhos]
# W is Super, C is Ctrl, A is Alt and S is Shift; "nenhum" removes the shortcut
painel=W-j

[atalho 1]
teclas=W-Return
# or comando=…
aplicativo=org.gnome.Ptyxis.desktop

[clima]
# nao (no), quadro (card) or compacto (compact)
estilo=nao
mostrar_cidade=true
mostrar_maxima_minima=true

[areas]
usar=true

[tela]
# idle minutes until the screen turns off; 0 never turns off. Doesn't apply with a fullscreen game or video.
apagar_minutos=10
apagar_minutos_bateria=5

[energia]
# idle minutes until suspend; 0, the default, never suspends
suspender_minutos=0
suspender_minutos_bateria=0

[atualizacoes]
# check on its own, once a day
procurar=false

[acessibilidade]
lupa=false
contraste=false
sem_animacoes=false
leitor=false
teclado_na_tela=false
mouse_pelo_teclado=false
```

If you edit the file by hand, `wind-shell recarregar` applies it. To go beyond what Settings changes in windows and shortcuts, copy `/usr/share/wind/labwc` to `~/.config/wind/labwc`, edit `rc.xml` and use the same command. From then on, Wind's shortcuts change only through that file.

Wind doesn't change GNOME's preferences or another desktop's: the theme, color and keyboard chosen here only apply in the Wind session.

## License

Copyright (C) 2026 Elias Nunes. Wind is free software, under the [GNU GPL, version 3](LICENSE) (GPL-3.0-only), with no warranty at all.

The libraries that go inside the program have permissive licenses (MIT, Apache 2.0 and the like), compatible with GPL 3; the list and the texts are in `licencas/terceiros.txt` and ship in the package. The icons, the mountain wallpaper and the window themes were designed for Wind. labwc (GPL 2) and the other programs are installed by the distribution, separately.

## Languages

Portuguese and English, following the system language. Anyone using another language sees English. The English texts live in `idiomas/en.po`, and one of the tests warns when one is missing.

## What depends on the computer

Bluetooth, airplane mode, battery, lid, touchpad, screen brightness, keyboard backlight, microphone, sound, suspend and performance modes only appear when the computer has them. Without Wi-Fi, the button becomes "Internet", for the wired network. Whatever gets plugged in later, like a USB adapter, appears the moment its service reports it or when the panel or page opens again.

The keyboard backlight uses Linux's `kbd_backlight` devices. When the notebook itself already changes the light with the key, Wind notices and doesn't change it again.

## What runs while idle

Nothing beyond the interface. It sleeps until an event arrives and wakes once a minute for the clock. Sound reports when it changes, with nobody asking; Bluetooth is only queried with the panel open and only looks for devices on its page, and file search reads the disk only while you type, with no index. Notifications live in memory and disappear when you log out. App passwords live in the system keyring (gnome-keyring), which only opens if an app asks. The interface is drawn by the CPU, so it doesn't take up the graphics card.

Whatever ships off doesn't exist for the system until you turn it on: clipboard history, night light, weather, cloud search, restore points, the on-screen keyboard, the screen reader and update checking. Weather only asks the internet when the menu opens and the saved answer is more than 30 minutes old.

## What only downloads when you use it

| Where | What it downloads |
|---|---|
| Screen, Night light | `wlsunset` |
| Capture, Video | `wf-recorder` |
| Accounts, Add | `gnome-online-accounts-gtk` and `gvfs` |
| Restore | `timeshift` |
| Accessibility, On-screen keyboard | `wvkbd` |
| Accessibility, Screen reader | `orca` and the `espeak-ng` voice |

It asks for the password once. None of these are Wind's: it uses the ready-made ones.

**Capture.** Print opens the bar: photo or video of the screen, of a window (photo only) or of an area. Photos go to Pictures/Screenshots and are ready to paste; videos go to Videos/Recordings. Video is compressed by the graphics card (H.264 via VA-API) and, without one, by the CPU. `wf-recorder` reads the screen through the compositor, with no special permission, and only exists while recording.

**Phone.** With the `kdeconnect` package installed, the Phone page appears: it starts its service, pairs, sends files and makes the device ring. It ships off, and turning it off ends everything right away.

**At startup.** In Apps you can set an app, a command or a script to open with the session. They run only as you, never as administrator, and a script another account can change doesn't open.

**Printers.** Discovery finds the ones that speak IPP, on the network or on a cable, which are almost all of today's and need no program of their own. For an old one on a cable, Wind downloads the free programs and picks its own. When Wind is the one installing CUPS, it stays asleep and wakes only to print or with this page open. For that, its web page (localhost:631) ships off, and it keeps no copy of what it printed.

**VPN.** Accepts WireGuard and OpenVPN files. Once added, it becomes a button in the island panel. None of them turns on by itself with the computer.

**Storage.** Shows what takes up the disk in plain names (System, Apps, Games, Photos…); opening the folders is the file app's job. "Clean up the system" gathers saved packages, unused Flatpak packages and pieces, logs older than two weeks and thumbnails, and shows everything first. "Clean on its own" turns on a systemd schedule, every 10 days or once a month, with a fixed list that can't see people's folders; off, it doesn't exist. The password is only asked when you choose. If a fullscreen game or video is running, cleanup waits.

**Store.** Wind doesn't bring one. If you install GNOME's (`gnome-software` and `gnome-software-plugin-flatpak`), here it only searches and installs: updates stay on the Updates page, and it's closed shortly after its window closes, once it finishes what it was doing.

**Weather.** With no sign-up, the data comes from [Open-Meteo](https://open-meteo.com) (CC BY 4.0, free for non-commercial use). With a key of your own you can use free OpenWeather or One Call 4.0, which brings the alerts. The key lives in the system keyring.

**Restore.** The point lives on the same disk and keeps the system, not your files. It doesn't replace a backup. On Wind OS, the system itself makes the copies (`windos-copia`), before each update: the page reads `/var/lib/windos/copias.json` and doesn't offer Timeshift. On a disk that doesn't allow those copies, the page goes back to Timeshift's. The "Space kept for the system" line, in Storage, also only exists on Wind OS (`windos-reserva`).

**Music.** Works with any program that speaks MPRIS, like browsers, Spotify and mpv. An icon appears on the island only while something is playing. The cover comes from the computer itself or, when the program only sends an address, like Spotify, from the internet: https only, never from the local network, with size and time limits, once per song and only with the player open. With the panel closed nothing is counted or asked; only the players' messages are heard.

**Swap on disk.** In Storage, off by default: a 2 to 32 GB file that only comes into use after the compressed memory (zram). On Btrfs it lives in the `@swap` subvolume, mounted at `/swap`, outside the system copies; on ext4 and XFS it's `/swapfile`. Its lines in `/etc/fstab` come after a Wind comment. With it on, the computer doesn't hibernate. An installer can create the file from inside the new system, after writing `fstab`: `/usr/lib/wind/wind-sistema swap 8 sem-ligar`.

## Sharing the screen

When an app asks to see the screen (video call, OBS), Wind asks what it can see: a screen or just a window. Nothing comes pre-checked, and canceling is refusing. While someone is watching, a monitor appears on the island; clicking it ends it. The image is delivered by `xdg-desktop-portal-wlr`, with its config in `/etc/xdg/xdg-desktop-portal-wlr/Wind`.

## Updates

"Check" reads the apt lists in a copy that's only yours, with no password, and asks Flatpak. The list comes split into Wind DE, Wind OS (only for those who use it), the distribution and the apps. "Update everything" does the same as `apt upgrade` and takes care of Flatpaks. "Update only this" stays within one group: it brings along only what that group needs, and the screen says how many packages that is. Neither one removes packages: if an update needs to remove something, the screen says how many are waiting. The administrator password is only asked if there's something from apt. Config files you changed stay as they are. Closing the window doesn't interrupt the install. Firmware for the computer's parts, with `fwupd` installed, is a separate group: it never joins "Update everything", only writes while plugged in, and only after a question and the password.

Each package's group comes from the label (Label) its repository signs: `Wind`, `WindOS`, the distribution's, or another one, which counts as an app. The helper that runs as administrator receives only one word, from a fixed list, and works out the packages on its own.

Third-party repositories already set up in apt (browser, Steam and others) join the same list. If one of them is down, the others carry on, and the screen warns you.

With the switch off, Wind checks nothing. The system itself may have its own service (`apt-daily`), which isn't Wind's.

## Build

```sh
sudo apt install build-essential cargo pkg-config libgtk-4-dev libgtk4-layer-shell-dev libpulse-dev libpam0g-dev libpolkit-agent-1-dev dconf-cli
./empacotar.sh        # builds the .deb in dist/
cargo test --workspace
```

Needs Rust 1.93 or newer.

## Where everything lives

| File | Contents |
|---|---|
| `src/dock.rs`, `src/menu.rs`, `src/island.rs` | The three parts of the interface |
| `wind-ui/`, `data/style.css`, `data/cores/` | Library with the pieces common to all Wind programs: rows, switches, questions, icons, colors and translation |
| `src/ui.rs` | What's only for the dock, the island and the panels |
| `data/cores/` | The colors, one file per theme: `dark.css` (black), `escuro.css` (graphite) and `claro.css` |
| `src/wl.rs` | Open windows and wallpaper, straight with the compositor |
| `src/printers.rs` | Printers through CUPS, which only wakes when the page opens or something is printed |
| `src/vpn.rs` | WireGuard and OpenVPN VPN through NetworkManager |
| `src/net.rs`, `src/bt.rs`, `src/audio.rs`, `src/power.rs` | NetworkManager, BlueZ, PipeWire, power, brightness and session |
| `src/notices.rs`, `src/tray.rs`, `src/awake.rs` | Notifications, tray and keep-awake requests |
| `src/lock.rs`, `src/pam.rs`, `src/secret.rs` | Lock screen and password checking |
| `src/greeter.rs`, `src/front.rs`, `data/entrada` | Login screen through greetd, and what it shares with the lock screen |
| `src/polkit.rs`, `src/ask.rs`, `src/dialog.rs` | Administrator requests, password window and questions before shutting down |
| `src/settings/` | The settings app, one page per file |
| `src/updates.rs`, `data/atualizar/` | Updater and the helper that installs as administrator |
| `src/session.rs`, `src/portal.rs` | What the session hands to the compositor and the apps: theme, color, keyboard |
| `src/energy.rs`, `src/outputs.rs`, `src/night.rs`, `src/autostart.rs` | Power, displays, night light and apps at startup |
| `src/areas.rs`, `src/shots.rs`, `src/slide.rs` | Workspaces, thumbnails and switching with motion |
| `src/desk.rs` | Desktop icons |
| `src/level.rs` | Volume, brightness and keyboard backlight indicator |
| `wind-ui/src/rise.rs`, `src/opening.rs` | The motion of what opens and closes, and the dock opening |
| `src/clips.rs`, `src/drives.rs` | Super + V and USB drives |
| `src/media.rs`, `src/player.rs` | Music: the conversation with players (MPRIS) and the card |
| `src/seek.rs`, `src/cover.rs` | The time bar, with the light at the tip, and safe cover fetching |
| `src/weather.rs`, `src/weather_view.rs`, `src/keyring.rs` | Weather and the key in the keyring |
| `src/report.rs` | Problem report |
| `src/support.rs`, `src/helper.rs`, `src/pointer.rs` | On-screen keyboard, screen reader, night light and mouse from the keyboard |
| `src/accounts.rs`, `src/store.rs`, `src/system.rs` | Accounts and Nextcloud, the GNOME store and what's downloaded on demand |
| `src/programs.rs`, `src/space.rs` | Installed apps and disk space |
| `idiomas/`, `wind-ui/idiomas/` | Translation |
| `src/files.rs`, `src/apps.rs` | File and app search |
| `data/labwc/`, `data/themes/` | Window config and frame |
| `publicar/` | Signing and releases; see [publicar/LEIA-ME.md](publicar/LEIA-ME.md) |
| `testes/` | Session with no monitor and simulated Wi-Fi, Bluetooth and battery, and the lock, notice and frozen-screen tests |

## What it doesn't do yet

- Old apps that only know the X11 tray (without StatusNotifier) don't show up in the little arrow.
- Google Drive doesn't appear in files: the GNOME piece that did that is gone and the new one hasn't been released yet.
- Company Wi-Fi (with user name and password) still needs to be set up from outside.
