#!/usr/bin/python3
"""Barramento de sistema falso para testar a ilha sem Wi-Fi, Bluetooth ou bateria de verdade.

Precisa de python3-dbusmock. Uso: DBUS_SYSTEM_BUS_ADDRESS=... sistema-falso.py [notebook|desktop]
"""
import os
import pwd
import subprocess
import sys
import time
from pathlib import Path

import dbus
import dbusmock

if os.environ.get("WIND_TESTE_DESCARTAVEL") != "1" or not os.environ.get("WIND_TEST_DIR") or not os.environ.get("DBUS_SYSTEM_BUS_ADDRESS"):
    sys.exit("Use o barramento de sistema simulado da sessão descartável")
test_dir = Path(os.environ["WIND_TEST_DIR"])
kind = sys.argv[1] if len(sys.argv) > 1 else "notebook"
S = dbusmock.DBusTestCase
MOCK = "org.freedesktop.DBus.Mock"
procs = []


def template(name, params):
    p, obj = S.spawn_server_template(name, params, stdout=sys.stderr)
    procs.append(p)
    return obj


def put(path, iface, name, value):
    o = dbus.SystemBus().get_object("org.freedesktop.NetworkManager", path)
    try:
        o.AddProperty(iface, name, value, dbus_interface=MOCK)
    except dbus.DBusException:
        o.UpdateProperties(iface, {name: value}, dbus_interface=MOCK)


nm = template("networkmanager", {})
m = dbus.Interface(nm, MOCK)
if kind == "notebook":
    w = m.AddWiFiDevice("wifi0", "wlan0", 100)
    KEY = 0x100
    a = m.AddAccessPoint(w, "AP0", "Casa 5G", "00:00:00:00:00:01", 2, 5180, 300, dbus.Byte(88), dbus.UInt32(KEY))
    m.AddAccessPoint(w, "AP1", "Casa", "00:00:00:00:00:02", 2, 2437, 100, dbus.Byte(71), dbus.UInt32(KEY))
    m.AddAccessPoint(w, "AP2", "Vizinho", "00:00:00:00:00:03", 2, 2437, 100, dbus.Byte(35), dbus.UInt32(KEY))
    m.AddAccessPoint(w, "AP3", "Praça livre", "00:00:00:00:00:04", 2, 2437, 100, dbus.Byte(28), dbus.UInt32(0))
    c = m.AddWiFiConnection(w, "Casa", "Casa 5G", "wpa-psk")
    act = m.AddActiveConnection([w], c, a, "casa", 2)
    put(act, "org.freedesktop.NetworkManager.Connection.Active", "Id", "Casa 5G")
    m.SetDeviceActive(w, act)
    put("/org/freedesktop/NetworkManager/Devices/wifi0", "org.freedesktop.NetworkManager.Device.Wireless", "ActiveAccessPoint", dbus.ObjectPath(a))
    put("/org/freedesktop/NetworkManager", "org.freedesktop.NetworkManager", "PrimaryConnectionType", "802-11-wireless")
    # Entrar numa rede nova: a senha certa é "senha1234".
    NMI = "org.freedesktop.NetworkManager"
    for n, state in (("certa", 2), ("errada", 4)):
        nm.AddObject(f"/teste/{n}", NMI + ".Connection.Active", {"State": dbus.UInt32(state)}, [], dbus_interface=MOCK)
    nm.AddObject("/teste/nova", NMI + ".Settings.Connection", {}, [("Delete", "", "", "")], dbus_interface=MOCK)
    manager = dbus.SystemBus().get_object(NMI, "/org/freedesktop/NetworkManager")
    dbus.SystemBus().get_object(NMI, w).AddMethod(NMI + ".Device", "Disconnect", "", "", "", dbus_interface=MOCK)
    manager.AddMethod(NMI, "AddAndActivateConnection", "a{sa{sv}}oo", "oo",
                "k = args[0].get('802-11-wireless-security', {}).get('psk', 'senha1234')\n"
                "ret = (dbus.ObjectPath('/teste/nova'), dbus.ObjectPath('/teste/certa' if k == 'senha1234' else '/teste/errada'))", dbus_interface=MOCK)
    put("/org/freedesktop/NetworkManager/Devices/wifi0", NMI + ".Device", "StateReason", dbus.Struct((dbus.UInt32(120), dbus.UInt32(7)), signature="uu"))
else:
    e = m.AddEthernetDevice("eth0", "enp4s0", 100)
    put("/org/freedesktop/NetworkManager", "org.freedesktop.NetworkManager", "PrimaryConnectionType", "802-3-ethernet")
put("/org/freedesktop/NetworkManager", "org.freedesktop.NetworkManager", "PrimaryConnection", dbus.ObjectPath(act if kind == "notebook" else "/"))
m.SetGlobalConnectionState(dbus.UInt32(70))

if kind == "notebook":
    log = open(test_dir / "wind-bluez.log", "w")
    bz = subprocess.Popen([os.path.join(os.path.dirname(os.path.abspath(__file__)), "bluez-falso.py")], stdout=log, stderr=log)
    procs.append(bz)
    S.wait_for_bus_object("org.bluez", "/org/bluez/hci0", system_bus=True)

pp = template("upower_power_profiles_daemon", {"ActiveProfile": "balanced"})

def battery():
    up = template("upower", {"OnBattery": True, "DaemonVersion": "1.90"})
    up.UpdateProperties("org.freedesktop.UPower", {"LidIsPresent": True, "LidIsClosed": False}, dbus_interface=MOCK)
    dbus.Interface(up, MOCK).SetupDisplayDevice(2, 2, 76.0, 40.0, 50.0, 8.0, dbus.Int64(0), dbus.Int64(0), True, "", 1)


# Só para teste: deixar o UPower entrar depois do início da interface.
delay = max(0, float(os.getenv("WIND_UPOWER_DELAY", "0")))
if kind == "notebook" and delay == 0:
    battery()

login = template("logind", {})
# Quem pede para cuidar da tampa e do botão de ligar aparece no registro.
dbus.Interface(login, MOCK).AddMethod("org.freedesktop.login1.Manager", "Inhibit", "ssss", "h",
                                      "import os\nr, w = os.pipe()\nret = dbus.types.UnixFd(w)\nprint('segurar', args[0], flush=True)")
for name in ("PowerOff", "Reboot"):
    dbus.Interface(login, MOCK).AddMethod("org.freedesktop.login1.Manager", name, "b", "", f"print('energia {name}', flush=True)")
dbus.Interface(login, MOCK).AddMethod("org.freedesktop.login1.Manager", "Suspend", "b", "", "print('energia Suspend', flush=True)")
session = dbus.Interface(login, "org.freedesktop.DBus.Mock").AddSession("1", "seat0", os.getuid(), pwd.getpwuid(os.getuid()).pw_name, True)
dbus.Interface(login, MOCK).AddMethod("org.freedesktop.login1.Manager", "GetSession", "s", "o", f"ret = dbus.ObjectPath('{session}')")
dbus.Interface(login, MOCK).AddMethod("org.freedesktop.login1.Manager", "GetSessionByPID", "u", "o", f"ret = dbus.ObjectPath('{session}')")
dbus.SystemBus().get_object("org.freedesktop.login1", session).AddMethod("org.freedesktop.login1.Session", "SetLockedHint", "b", "", "print('bloqueio', args[0])", dbus_interface=MOCK)
login.AddObject("/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session", dbus.Dictionary({}, signature="sv"), [
    # O brilho vai para as pastas de mentira que iniciar.sh monta.
    ("SetBrightness", "ssu", "", f"import pathlib\nbase=pathlib.Path({str(test_dir)!r})\np=(base / ('wind-' + args[0]) / args[1] / 'brightness').resolve()\nif p.is_relative_to(base) and p.is_file(): p.write_text(str(args[2]))")])

# UDisks2: "pendrive.py poe" e "pendrive.py tira" mexem nele de fora.
UD = "org.freedesktop.UDisks2"
ud, _ = S.spawn_server(UD, "/org/freedesktop/UDisks2", UD + ".Manager", system_bus=True, stdout=sys.stderr), None
procs.append(ud)
S.wait_for_bus_object(UD, "/org/freedesktop/UDisks2", system_bus=True)
print("pronto", flush=True)
try:
    if kind == "notebook" and delay > 0:
        time.sleep(delay)
        battery()
        print("bateria pronta", flush=True)
    while True:
        time.sleep(3600)
finally:
    for p in procs:
        p.terminate()
