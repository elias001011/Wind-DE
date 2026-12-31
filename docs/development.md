# Wind development

**English** · [Português](development.pt-BR.md)

Wind is written in Rust with GTK4 and runs on the official labwc compositor. The presentation is in the [README](../README.md) and the user manual is [here](manual.md).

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
| `src/areas.rs`, `src/shots.rs` | Workspaces, thumbnails and direct compositor switching |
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
| `publicar/` | Signing and releases; see [publicar/LEIA-ME.md](../publicar/LEIA-ME.md) |
| `testes/` | Session with no monitor and simulated Wi-Fi, Bluetooth and battery, and the lock, notice and frozen-screen tests |

## Real-use regression checks

In a disposable headless session (not on your live login):

- Start the notebook mock with `WIND_TESTE_DESCARTAVEL=1 WIND_UPOWER_DELAY=15 testes/iniciar.sh notebook`. The island should initially show no battery, then show 76% as soon as the mock starts UPower; no opening the panel or polling required. The desktop mock must keep the battery hidden.
- Run `testes/tocador.py` in that session and follow its output while using the music card. Hold the seek bar at a new point for longer than one second, continue dragging, and release. The fake player must print exactly one `foi para` on release. Repeat with a cancelled drag and keyboard adjustments.
- Close and reopen the start menu and its right-click and ordering menus rapidly. Repeat with reduced animations enabled. Check the session log for `gdk_frame_timings_presented` and `GDK_IS_SURFACE`; neither warning is considered resolved simply because it is absent from a headless session.

On the real notebook, check the wallpaper-only start, dock/island rise, menu, workspaces and dock with animations enabled and reduced. Compare actual responsiveness at native resolution, and collect the relevant warning lines (including the process name and time) from the session log or journal:

```sh
journalctl -b -o short-monotonic | grep -E 'gdk_frame_timings_presented|GDK_IS_SURFACE'
```

The headless checks cannot establish GPU or display timing on actual hardware.

## License

Copyright (C) 2026 Elias Nunes. Wind is free software, under the [GNU GPL, version 3](../LICENSE) (GPL-3.0-only), with no warranty at all.

The libraries that go inside the program have permissive licenses (MIT, Apache 2.0 and the like), compatible with GPL 3; the list and the texts are in `licencas/terceiros.txt` and ship in the package. The icons, the mountain wallpaper and the window themes were designed for Wind. labwc (GPL 2) and the other programs are installed by the distribution, separately.

## Screenshots

The pictures in the README are real: Wind 0.10.0 from the published package, running in a session with no monitor on Debian Testing (`testes/iniciar.sh`), with no retouching. In that session, the battery, the Wi-Fi and the Bluetooth are simulated, and the account is an example one. The photos on screen are the ones that ship with Wind OS. The Games page comes from the 0.11.0 code: the two graphics cards in it are simulated, and the numbers in the MangoHud preview are an example drawn by the page itself.

Run the headless helpers only in a disposable, unprivileged user account. Set `WIND_TESTE_DESCARTAVEL=1` and source the private `env` file printed by `testes/iniciar.sh` before running interactive helper scripts.
