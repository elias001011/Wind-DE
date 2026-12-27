#!/usr/bin/python3
"""Tocador de música de mentira (MPRIS). Uso: tocador.py [nome] [capa.png ou https://...] [radio|simples|longa]"""
import sys
import time

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
name = sys.argv[1] if len(sys.argv) > 1 else "Tocador"
cover = sys.argv[2] if len(sys.argv) > 2 else ""
if cover.startswith("/"):
    cover = "file://" + cover
kind = sys.argv[3] if len(sys.argv) > 3 else ""
P = "org.mpris.MediaPlayer2.Player"
songs = [("Asa Branca", "Luiz Gonzaga"), ("Um título de música bem comprido que não cabe na linha", "Orquestra de Teste"), ("Trem das Onze", "Adoniran Barbosa")]
length = [210, 374, 187]
if kind == "longa":
    songs[0], length[0] = (songs[1][0], "Orquestra Sinfônica de Teste, Coral Convidado e Participação Especial"), 5025


class Player(dbus.service.Object):
    at, on = 0, True
    base, since, mix, loop = 6.0, time.monotonic(), False, "None"

    def now(self):
        return self.base + (time.monotonic() - self.since if self.on else 0)

    def go(self, to):
        self.base, self.since = max(0.0, to), time.monotonic()

    def props(self):
        title, artist = songs[self.at]
        meta = dbus.Dictionary({"xesam:title": title, "xesam:artist": dbus.Array([artist], signature="s"), "mpris:artUrl": cover}, signature="sv")
        extra = {"CanSeek": kind != "radio", "Position": dbus.Int64(int(self.now() * 1e6)), "Rate": 1.0}
        if kind != "radio":
            meta["mpris:length"] = dbus.Int64(length[self.at] * 10**6)
            meta["mpris:trackid"] = dbus.ObjectPath(f"/musica/{self.at}")
        if kind in ("", "longa"):
            extra |= {"Shuffle": self.mix, "LoopStatus": self.loop}
        return dbus.Dictionary(extra | {"PlaybackStatus": "Playing" if self.on else "Paused", "Metadata": meta, "CanGoNext": self.at < 2, "CanGoPrevious": self.at > 0}, signature="sv")

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}")
    def GetAll(self, iface):
        print("leitura", iface, flush=True)
        return self.props() if iface == P else dbus.Dictionary({"Identity": name, "DesktopEntry": ""}, signature="sv")

    @dbus.service.signal("org.freedesktop.DBus.Properties", signature="sa{sv}as")
    def PropertiesChanged(self, iface, changed, gone):
        pass

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, iface, what):
        print("posição", flush=True)
        return self.props()[what]

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ssv")
    def Set(self, iface, what, to):
        print("mudou", what, to, flush=True)
        if what == "Shuffle":
            self.mix = bool(to)
        else:
            self.loop = str(to)
        self.say()

    @dbus.service.signal(P, signature="x")
    def Seeked(self, at):
        pass

    @dbus.service.method(P, in_signature="ox")
    def SetPosition(self, track, to):
        print("foi para", to / 1e6, flush=True)
        self.go(to / 1e6)
        self.Seeked(to)

    def say(self):
        self.PropertiesChanged(P, self.props(), dbus.Array([], signature="s"))

    @dbus.service.method(P)
    def Next(self):
        self.at = min(self.at + 1, 2)
        self.go(0)
        self.say()

    @dbus.service.method(P)
    def Previous(self):
        self.at = max(self.at - 1, 0)
        self.go(0)
        self.say()

    @dbus.service.method(P)
    def PlayPause(self):
        self.go(self.now())
        self.on = not self.on
        self.since = time.monotonic()
        self.say()


bus = dbus.SessionBus()
own = dbus.service.BusName("org.mpris.MediaPlayer2." + name.lower(), bus)
Player(bus, "/org/mpris/MediaPlayer2")
GLib.MainLoop().run()
