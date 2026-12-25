#!/usr/bin/python3
"""Tocador de música de mentira (MPRIS). Uso: tocador.py [nome] [capa.png]"""
import sys

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
name = sys.argv[1] if len(sys.argv) > 1 else "Tocador"
cover = "file://" + sys.argv[2] if len(sys.argv) > 2 else ""
P = "org.mpris.MediaPlayer2.Player"
songs = [("Asa Branca", "Luiz Gonzaga"), ("Um título de música bem comprido que não cabe na linha", "Orquestra de Teste"), ("Trem das Onze", "Adoniran Barbosa")]


class Player(dbus.service.Object):
    at, on = 0, True

    def props(self):
        title, artist = songs[self.at]
        meta = dbus.Dictionary({"xesam:title": title, "xesam:artist": dbus.Array([artist], signature="s"), "mpris:artUrl": cover}, signature="sv")
        return dbus.Dictionary({"PlaybackStatus": "Playing" if self.on else "Paused", "Metadata": meta, "CanGoNext": self.at < 2, "CanGoPrevious": self.at > 0}, signature="sv")

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}")
    def GetAll(self, iface):
        print("leitura", iface, flush=True)
        return self.props() if iface == P else dbus.Dictionary({"Identity": name, "DesktopEntry": ""}, signature="sv")

    @dbus.service.signal("org.freedesktop.DBus.Properties", signature="sa{sv}as")
    def PropertiesChanged(self, iface, changed, gone):
        pass

    def say(self):
        self.PropertiesChanged(P, self.props(), dbus.Array([], signature="s"))

    @dbus.service.method(P)
    def Next(self):
        self.at = min(self.at + 1, 2)
        self.say()

    @dbus.service.method(P)
    def Previous(self):
        self.at = max(self.at - 1, 0)
        self.say()

    @dbus.service.method(P)
    def PlayPause(self):
        self.on = not self.on
        self.say()


bus = dbus.SessionBus()
own = dbus.service.BusName("org.mpris.MediaPlayer2." + name.lower(), bus)
Player(bus, "/org/mpris/MediaPlayer2")
GLib.MainLoop().run()
