#!/usr/bin/python3
"""Dois aplicativos de mentira para testar a bandeja.

Uso: bandeja-falsa.py indicador   como a Steam: só menu, pela biblioteca AppIndicator
     bandeja-falsa.py direto      como o Discord: clique abre, botão direito mostra o menu, ícone em pontos
O que for clicado aparece na saída.
"""
import sys

import gi


def indicador():
    gi.require_version("Gtk", "3.0")
    gi.require_version("AyatanaAppIndicator3", "0.1")
    from gi.repository import AyatanaAppIndicator3 as App, Gtk

    menu = Gtk.Menu()

    def add(item, name):
        item.connect("activate", lambda *_: print("menu:", name, flush=True))
        menu.append(item)
        return item

    add(Gtk.MenuItem(label="Loja"), "loja")
    add(Gtk.MenuItem(label="Biblioteca"), "biblioteca")
    menu.append(Gtk.SeparatorMenuItem())
    check = Gtk.CheckMenuItem(label="Modo offline")
    check.set_active(True)
    add(check, "offline")
    sub = Gtk.MenuItem(label="Amigos")
    inner = Gtk.Menu()
    for n in ("Online", "Ausente"):
        i = Gtk.MenuItem(label=n)
        i.connect("activate", lambda *_, n=n: print("submenu:", n, flush=True))
        inner.append(i)
    sub.set_submenu(inner)
    menu.append(sub)
    off = Gtk.MenuItem(label="Atualizar")
    off.set_sensitive(False)
    menu.append(off)
    add(Gtk.MenuItem(label="Sair"), "sair").connect("activate", lambda *_: Gtk.main_quit())
    menu.show_all()
    ind = App.Indicator.new("jogos-teste", "applications-games", App.IndicatorCategory.APPLICATION_STATUS)
    ind.set_status(App.IndicatorStatus.ACTIVE)
    ind.set_title("Jogos de teste")
    ind.set_menu(menu)
    Gtk.main()


def direto():
    from gi.repository import Gio, GLib

    xml = """<node><interface name="org.kde.StatusNotifierItem">
    <method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
    <method name="SecondaryActivate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
    <method name="ContextMenu"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
    <property name="Id" type="s" access="read"/><property name="Title" type="s" access="read"/>
    <property name="Status" type="s" access="read"/><property name="IconPixmap" type="a(iiay)" access="read"/>
    <property name="ItemIsMenu" type="b" access="read"/>
    </interface></node>"""
    n = 48
    data = b"".join(bytes((255, 88, 101, 242) if (x - 24) ** 2 + (y - 24) ** 2 < 500 else (0, 0, 0, 0)) for y in range(n) for x in range(n))
    props = {
        "Id": GLib.Variant("s", "conversa-teste"),
        "Title": GLib.Variant("s", "Conversa de teste"),
        "Status": GLib.Variant("s", "Active"),
        "IconPixmap": GLib.Variant("a(iiay)", [(n, n, data)]),
        "ItemIsMenu": GLib.Variant("b", False),
    }

    def call(_c, _s, _p, _i, method, _a, inv):
        print("pedido:", method, flush=True)
        inv.return_value(None)

    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    info = Gio.DBusNodeInfo.new_for_xml(xml).interfaces[0]
    bus.register_object("/StatusNotifierItem", info, call, lambda _c, _s, _p, _i, name: props[name], None)

    def ready(*_):
        w = "org.kde.StatusNotifierWatcher"
        bus.call(w, "/StatusNotifierWatcher", w, "RegisterStatusNotifierItem", GLib.Variant("(s)", ("/StatusNotifierItem",)), None, 0, 3000)

    Gio.bus_watch_name_on_connection(bus, "org.kde.StatusNotifierWatcher", 0, ready, None)
    GLib.MainLoop().run()


{"indicador": indicador, "direto": direto}[sys.argv[1]]()
