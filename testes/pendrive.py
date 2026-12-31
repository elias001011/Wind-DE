#!/usr/bin/python3
"""Liga e desliga um pendrive de mentira no UDisks2 falso. Uso: pendrive.py poe|tira [ocupado]"""
import os
import sys
from pathlib import Path

import dbus

UD = "org.freedesktop.UDisks2"
MOCK = "org.freedesktop.DBus.Mock"
DRIVE, BLOCK = "/org/freedesktop/UDisks2/drives/Kingston", "/org/freedesktop/UDisks2/block_devices/sdb1"
if os.environ.get("WIND_TESTE_DESCARTAVEL") != "1" or not os.environ.get("WIND_TEST_DIR"):
    sys.exit("Use a sessão descartável de testes")
mount = Path(os.environ["WIND_TEST_DIR"]) / "FOTOS"
bus = dbus.SystemBus()
root = bus.get_object(UD, "/org/freedesktop/UDisks2")
busy = "ocupado" in sys.argv


def added(path, ifaces):
    root.EmitSignal("org.freedesktop.DBus.ObjectManager", "InterfacesAdded", "oa{sa{sv}}", [dbus.ObjectPath(path), ifaces], dbus_interface=MOCK)


if sys.argv[1] == "poe":
    try:
        root.AddMethod("org.freedesktop.DBus.ObjectManager", "GetManagedObjects", "", "a{oa{sa{sv}}}",
                       "ret = dbus.Dictionary({dbus.ObjectPath(p): dbus.Dictionary({i: dbus.Dictionary(v, signature='sv') for i, v in o.props.items()}, signature='sa{sv}') for p, o in objects.items() if p != '/org/freedesktop/UDisks2'}, signature='oa{sa{sv}}')",
                       dbus_interface=MOCK)
    except dbus.DBusException:
        pass
    drive = dbus.Dictionary({"Vendor": "Kingston", "Model": "DataTraveler 3.0", "Removable": True, "MediaRemovable": True, "Ejectable": True, "CanPowerOff": True,
                             "Optical": False, "Media": "", "ConnectionBus": "usb", "RotationRate": dbus.Int32(0)}, signature="sv")
    gone = f"import subprocess; subprocess.Popen([{os.path.abspath(__file__)!r}, 'tira']); print('pendrive desligado', flush=True)"
    root.AddObject(DRIVE, UD + ".Drive", drive, [("Eject", "a{sv}", "", ""), ("PowerOff", "a{sv}", "", gone)], dbus_interface=MOCK)
    block = {"Drive": dbus.ObjectPath(DRIVE), "IdLabel": "FOTOS", "HintName": "", "HintSystem": False, "HintIgnore": False, "Size": dbus.UInt64(62109253632)}
    root.AddObject(BLOCK, UD + ".Block", dbus.Dictionary(block, signature="sv"), [], dbus_interface=MOCK)
    b = bus.get_object(UD, BLOCK)
    fs = UD + ".Filesystem"
    empty = dbus.Dictionary({"MountPoints": dbus.Array([], signature="ay")}, signature="sv")
    b.AddProperties(fs, empty, dbus_interface=MOCK)
    b.AddMethod(fs, "Mount", "a{sv}", "s",
                f"import os; os.makedirs({str(mount)!r}, exist_ok=True); ret = {str(mount)!r}\n"
                f"self.UpdateProperties('{fs}', {{'MountPoints': dbus.Array([dbus.ByteArray({os.fsencode(mount) + bytes([0])!r})], signature='ay')}})\nprint('montou', flush=True)", dbus_interface=MOCK)
    b.AddMethod(fs, "Unmount", "a{sv}", "",
                f"raise dbus.exceptions.DBusException('target is busy', name='{UD}.Error.DeviceBusy')" if busy else
                f"self.UpdateProperties('{fs}', {{'MountPoints': dbus.Array([], signature='ay')}})\nprint('desmontou', flush=True)", dbus_interface=MOCK)
    added(BLOCK, dbus.Dictionary({fs: empty}, signature="sa{sv}"))
else:
    for p in (BLOCK, DRIVE):
        root.RemoveObject(p, dbus_interface=MOCK)
    root.EmitSignal("org.freedesktop.DBus.ObjectManager", "InterfacesRemoved", "oas", [dbus.ObjectPath(BLOCK), [UD + ".Filesystem"]], dbus_interface=MOCK)
