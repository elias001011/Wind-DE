<p align="center">
  <img src="docs/banner.png" alt="Wind, the Wind OS desktop. Light, beautiful, and nothing runs unless you ask." width="100%">
</p>

<p align="center">
  <a href="https://github.com/elias001011/Wind-DE/releases/latest"><img alt="Latest version" src="https://img.shields.io/github/v/release/elias001011/Wind-DE?label=version&color=2ea44f"></a>
  <img alt="Made for Debian Testing" src="https://img.shields.io/badge/for-Debian%20Testing-a80030">
  <img alt="Rust and GTK4" src="https://img.shields.io/badge/Rust%20%2B%20GTK4-000000">
  <img alt="Wayland on labwc" src="https://img.shields.io/badge/Wayland-labwc-111111">
  <img alt="GPL-3.0 license" src="https://img.shields.io/badge/license-GPL--3.0-blue">
</p>

<p align="center"><strong>English</strong> · <a href="README.pt-BR.md">Português</a></p>

<h1 align="center">A desktop that stays out of your way</h1>

<p align="center">
Wind is a complete Linux desktop: dock, start menu, system panel and settings in a single light program.<br>
It looks good, it answers right away, and it does nothing behind your back.
</p>

<p align="center">
  <a href="https://github.com/elias001011/Wind-DE/releases/latest"><strong>Download Wind</strong></a> ·
  <a href="https://github.com/elias001011/Wind-OS"><strong>Get the whole system, Wind OS</strong></a> ·
  <a href="docs/manual.md">Manual</a>
</p>

<p align="center">
  <img src="docs/images/en/desktop.jpg" alt="The Wind desktop with a photo folder open, the music player and the system panel" width="100%">
</p>

> [!NOTE]
> **Wind is in public testing.** It works from end to end, but it's new and still needs time on many different computers. [See where it stands.](#where-it-stands)

## Why Wind

- **Light for real.** The whole interface is one program. Sitting idle, it uses about 35 MB of memory.
- **Quiet by default.** No update checks, no indexing, no usage tracking. What ships off doesn't run until you turn it on.
- **Yours.** Pure black, graphite or light. Nine accent colors. Dock on any side of the screen.
- **Easy to try, easy to leave.** It installs next to the desktop you already have and comes out with one command.

## Every game, set up its way

> **Coming in the next version.** The Games page is ready in the code and arrives with the next release.

Add a game once and choose what it gets: which **graphics card** runs it, the **MangoHud** meter with frame rate and temperatures, and **GameMode** for more performance while it's open. It works with installed games, Flatpak games and loose files like an AppImage. Steam has its own entry, for the games it opens.

<p align="center">
  <img src="docs/images/en/games.jpg" alt="Games page in Settings, with the graphics card, MangoHud and GameMode of one game" width="85%">
  <br><sub>The page as it is, in a test session. The graphics cards listed are examples.</sub>
</p>

You decide what the meter shows, where it sits, how big it is and the frame rate limit, with a preview right there. The game's files are never touched, and when it closes, everything goes back to normal.

## Everything one key away

Press **Super** and start typing. The menu finds your apps, your files and the right settings page, and keeps your favorites at hand. Weather can join the clock, if you want it there.

<p align="center">
  <img src="docs/images/en/menu.jpg" alt="Start menu with search, favorites, the app list and the clock" width="100%">
</p>

## The system in one corner

Sound, brightness, Wi-Fi, Bluetooth, VPN, power, notifications and your music live in one place: the island, in the corner of the screen. What your computer doesn't have, like a battery or a keyboard light, simply doesn't show up.

<p align="center">
  <img src="docs/images/en/panel.jpg" alt="System panel with the music player, volume, brightness and quick buttons" width="420">
</p>

## Workspaces that appear as you need them

You start with one. Use it, and an empty one is waiting right after it, up to nine. **Super + Tab** shows every open window, and dragging one onto another workspace takes it there.

<p align="center">
  <img src="docs/images/en/workspaces.jpg" alt="Overview of the workspaces, with a preview of each open window" width="100%">
</p>

## Split the screen in two clicks

**Super + Z** offers ready-made layouts: halves, thirds, a big window with two small ones. Pick a spot and choose what goes in the next one.

<p align="center">
  <img src="docs/images/en/layouts.jpg" alt="Layout bar over two windows side by side" width="100%">
</p>

## Your look, down to the color

| Black | Graphite | Light |
|:---:|:---:|:---:|
| <img src="docs/images/en/desktop.jpg" alt="Black theme"> | <img src="docs/images/en/theme-graphite.jpg" alt="Graphite theme with purple accent"> | <img src="docs/images/en/theme-light.jpg" alt="Light theme with blue accent"> |

GNOME, KDE and older GTK apps follow the theme, the font and the color you choose, so the desktop feels like one thing.

## Updates that wait for you

One list for everything: the desktop, the system and your apps, from apt and Flatpak. Update it all or just one group. Wind **never installs anything on its own**, and it only looks for updates when you ask.

<p align="center">
  <img src="docs/images/en/updates.jpg" alt="Updates page, with one group for the desktop and another for the system" width="85%">
</p>

## Capture what's on screen

**Print** opens the bar: photo or video, of the whole screen, a window or an area. The photo is ready to paste right away.

<p align="center">
  <img src="docs/images/en/capture.jpg" alt="Capture bar with an area selected on the screen" width="100%">
</p>

## And while you play

- **Nothing pops up over your game.** With a game or video in full screen, notifications go straight to the list and the screen doesn't turn off.
- **The graphics card is for the game.** Wind draws its interface on the processor.
- **Cleanup waits too.** Automatic cleaning, if you turn it on, holds until the full-screen game closes.
- **Power within reach.** Switch to performance mode from the panel.

## And there's more

| | |
|---|---|
| **Private lock screen** | It runs apart from the rest of the interface, so a failure in the desktop doesn't unlock the computer. |
| **Screen sharing with consent** | You choose what each app sees, and a sign on the island shows while someone is watching. |
| **Shortcuts your way** | Change almost any of them, or create one for an app or a command. |
| **Accessibility** | Magnifier, high contrast, screen reader, on-screen keyboard, and moving the mouse from the keyboard. |
| **Storage made clear** | See what takes up the disk in plain words, and clean up after seeing the list. |
| **Printers, phone and VPN** | All in Settings, with nothing running until you use them. |
| **English and Portuguese** | It follows the system language, or the one you pick. |

## Install

**Want the complete system?** Go with [Wind OS](https://github.com/elias001011/Wind-OS): Wind comes ready, with an installer.

**Already on Debian Testing?** Download the `.deb` from the [latest version](https://github.com/elias001011/Wind-DE/releases/latest) and install it:

```sh
sudo apt install ./wind_*_amd64.deb
```

Log out, choose **Wind** on the login screen and log in. Your current desktop stays exactly as it is, and the next versions arrive on the Updates page.

## Where it stands

Wind hasn't reached version 1.0 yet, and we prefer to be clear about it.

- **Tested:** the whole interface, in English and Portuguese, in sessions and virtual machines with Debian Testing, plus more than 170 automated tests that run before each version comes out.
- **Still needs people testing:** different computers, laptops and graphics cards (NVIDIA above all), games, real printers, WireGuard VPN and Nextcloud accounts.

Found something wrong? [Tell us](https://github.com/elias001011/Wind-DE/issues). In Settings, **About**, the problem report puts together what we need to know, and nothing is sent without you.

## Join in

We're gathering developers and testers who want a desktop that respects the person using it. Install it, try to break it and [say what happened](https://github.com/elias001011/Wind-DE/issues). Every report makes the next version better.

- [Manual](docs/manual.md): shortcuts, preferences and what to do if something fails
- [Development](docs/development.md): build it, and where each thing lives
- [Wind OS](https://github.com/elias001011/Wind-OS): the system that ships with Wind

## License

Free software, under the [GPL-3.0](LICENSE). Copyright (C) 2026 Elias Nunes.
