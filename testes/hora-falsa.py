#!/usr/bin/env python3
"""Serviço de data e hora de mentira, para testar a página sem mexer no relógio do computador.
Pede a senha de verdade ao polkit, muda só o fuso (/etc/localtime) e anota o resto em /tmp/hora.log."""
import os, subprocess, sys
import dbus, dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

I = "org.freedesktop.timedate1"
state = {"NTP": True, "CanNTP": "--sem-internet" not in sys.argv}


class Refused(dbus.DBusException):
    _dbus_error_name = "org.freedesktop.DBus.Error.AccessDenied"


class Time(dbus.service.Object):
    def allowed(self, what, sender):
        cmd = ["pkcheck", "--system-bus-name", sender, "--allow-user-interaction", "-a", f"{I}.{what}"]
        if subprocess.run(cmd).returncode:
            raise Refused("Permission denied")

    def log(self, text):
        print(text, file=open("/tmp/hora.log", "a"), flush=True)

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}")
    def GetAll(self, _):
        return {"Timezone": os.readlink("/etc/localtime").split("zoneinfo/")[1], **state}

    @dbus.service.method(I, in_signature="sb", sender_keyword="who")
    def SetTimezone(self, zone, _, who=None):
        self.allowed("set-timezone", who)
        os.symlink(f"/usr/share/zoneinfo/{zone}", "/etc/localtime.novo")
        os.rename("/etc/localtime.novo", "/etc/localtime")
        self.log(f"fuso {zone}")

    @dbus.service.method(I, in_signature="bb", sender_keyword="who")
    def SetNTP(self, on, _, who=None):
        self.allowed("set-ntp", who)
        state["NTP"] = bool(on)
        self.log(f"automática {bool(on)}")

    @dbus.service.method(I, in_signature="xbb", sender_keyword="who")
    def SetTime(self, usec, relative, _, who=None):
        self.allowed("set-time", who)
        self.log(f"hora {usec // 1000000}")


DBusGMainLoop(set_as_default=True)
name = dbus.service.BusName(I, dbus.SystemBus())
Time(name, "/org/freedesktop/timedate1")
GLib.MainLoop().run()
