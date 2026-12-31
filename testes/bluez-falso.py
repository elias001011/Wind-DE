#!/usr/bin/python3
"""BlueZ de mentira, com aparelhos que fazem cada tipo de pergunta ao parear."""
import os

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

DBusGMainLoop(set_as_default=True)
bus = dbus.SystemBus()
name = dbus.service.BusName("org.bluez", bus)
OM, PROPS = "org.freedesktop.DBus.ObjectManager", "org.freedesktop.DBus.Properties"
A1, D1 = "org.bluez.Adapter1", "org.bluez.Device1"
ADAPTER = "/org/bluez/hci0"
agent = None
found = []


class Failed(dbus.DBusException):
    def __init__(self, kind):
        super().__init__(kind, name="org.bluez.Error." + kind)


class Obj(dbus.service.Object):
    def __init__(self, path, iface, props):
        self.path, self.iface, self.props, self.extra = path, iface, props, {}
        super().__init__(bus, path)

    def all(self):
        return {self.iface: dbus.Dictionary(self.props, signature="sv"), **self.extra}

    def put(self, **kw):
        self.props.update(kw)
        self.PropertiesChanged(self.iface, dbus.Dictionary(kw, signature="sv"), dbus.Array([], signature="s"))

    @dbus.service.signal(PROPS, signature="sa{sv}as")
    def PropertiesChanged(self, _i, _c, _x):
        pass

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}")
    def GetAll(self, iface):
        return dbus.Dictionary(self.all().get(iface, {}), signature="sv")

    @dbus.service.method(PROPS, in_signature="ssv")
    def Set(self, _i, k, v):
        print("muda", self.path.rsplit("/")[-1], k, v, flush=True)
        self.put(**{str(k): v})


class Root(dbus.service.Object):
    @dbus.service.method(OM, out_signature="a{oa{sa{sv}}}")
    def GetManagedObjects(self):
        return dbus.Dictionary({dbus.ObjectPath(o.path): o.all() for o in [adapter, *found]}, signature="oa{sa{sv}}")

    @dbus.service.signal(OM, signature="oa{sa{sv}}")
    def InterfacesAdded(self, _p, _i):
        pass

    @dbus.service.signal(OM, signature="oas")
    def InterfacesRemoved(self, _p, _i):
        pass


class Manager(dbus.service.Object):
    @dbus.service.method("org.bluez.AgentManager1", in_signature="os", sender_keyword="who")
    def RegisterAgent(self, path, kind, who=None):
        global agent
        print("agente", kind, flush=True)
        agent = dbus.Interface(bus.get_object(who, path, introspect=False), "org.bluez.Agent1")

    @dbus.service.method("org.bluez.AgentManager1", in_signature="o")
    def UnregisterAgent(self, _p):
        global agent
        print("agente saiu", flush=True)
        agent = None

    @dbus.service.method("org.bluez.AgentManager1", in_signature="o")
    def RequestDefaultAgent(self, _p):
        pass


class Adapter(Obj):
    @dbus.service.method(A1)
    def StartDiscovery(self):
        print("procura ligada", flush=True)
        self.put(Discovering=True)
        GLib.timeout_add(600, self.near)

    def near(self):
        for d in waiting[:]:
            waiting.remove(d)
            found.append(d)
            root.InterfacesAdded(dbus.ObjectPath(d.path), d.all())
        return False

    @dbus.service.method(A1)
    def StopDiscovery(self):
        print("procura desligada", flush=True)
        self.put(Discovering=False)

    @dbus.service.method(A1, in_signature="o")
    def RemoveDevice(self, path):
        found[:] = [d for d in found if d.path != path]
        print("esquecido", path.rsplit("/")[-1], flush=True)
        root.InterfacesRemoved(path, [D1])


class Device(Obj):
    ask = None

    @dbus.service.method(D1, async_callbacks=("ok", "err"))
    def Pair(self, ok, err):
        def yes(*answer):
            print("resposta", self.ask, *answer, flush=True)
            if self.ask == "pin" and answer != ("1234",):
                return err(Failed("AuthenticationFailed"))
            self.put(Paired=True)
            ok()

        def no(e):
            print("recusa", self.ask, e.get_dbus_name(), flush=True)
            err(Failed("AuthenticationRejected"))

        me = dbus.ObjectPath(self.path)
        kw = {"reply_handler": yes, "error_handler": no, "timeout": 60}
        if self.ask == "confirma":
            agent.RequestConfirmation(me, dbus.UInt32(4821), **kw)
        elif self.ask == "pin":
            agent.RequestPinCode(me, **kw)
        elif self.ask == "teclado":
            agent.DisplayPasskey(me, dbus.UInt32(73015), dbus.UInt16(0), reply_handler=lambda: None, error_handler=no)
            GLib.timeout_add(3000, lambda: yes() or False)
        elif self.ask == "longe":
            GLib.timeout_add(500, lambda: err(Failed("ConnectionAttemptFailed")) or False)
        else:
            yes()

    @dbus.service.method(D1)
    def CancelPairing(self):
        print("pareamento cancelado", flush=True)

    @dbus.service.method(D1)
    def Connect(self):
        self.put(Connected=True)

    @dbus.service.method(D1)
    def Disconnect(self):
        self.put(Connected=False)


def device(n, title, icon, rssi, ask=None, paired=False, connected=False, battery=None):
    path = f"{ADAPTER}/dev_11_22_33_44_55_{n:02X}"
    p = {"Icon": icon, "Paired": paired, "Connected": connected, "Trusted": paired, "RSSI": dbus.Int16(rssi), "Alias": title or "11-22"}
    if title:
        p["Name"] = title
    d = Device(path, D1, p)
    d.ask = ask
    if battery:
        d.extra["org.bluez.Battery1"] = dbus.Dictionary({"Percentage": dbus.Byte(battery)}, signature="sv")
    return d


root = Root(bus, "/")
manager = Manager(bus, "/org/bluez")
adapter = Adapter(ADAPTER, A1, {"Powered": os.getenv("WIND_BT_ON", "1") == "1", "Discovering": False, "Alias": "wind", "Address": "11:22:33:44:55:66"})
found += [
    device(1, "Fone de ouvido", "audio-headset", -40, paired=True, connected=True, battery=80),
    device(2, "Controle sem fio", "input-gaming", -50, paired=True),
]
waiting = [
    device(3, "Celular", "phone", -45, "confirma"),
    device(4, "Controle antigo", "input-gaming", -55, "pin"),
    device(5, "Teclado novo", "input-keyboard", -60, "teclado"),
    device(6, "Caixa de som", "audio-card", -65),
    device(7, "Aparelho longe", "", -90, "longe"),
    device(8, "", "", -70),
]
print("pronto", flush=True)
GLib.MainLoop().run()
