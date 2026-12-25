//! Atalhos para falar com os serviços do sistema por D-Bus, sempre por eventos.

use gtk::gio;
use gtk::glib::{self, Variant, VariantTy, prelude::*};
use std::collections::HashMap;

pub type Props = HashMap<String, Variant>;

/// Endereço de um objeto em um serviço.
#[derive(Clone, PartialEq, Debug)]
pub struct Object {
    pub bus: &'static str,
    pub path: String,
}

pub async fn system() -> Option<gio::DBusConnection> {
    gio::bus_get_future(gio::BusType::System).await.ok()
}

pub fn object(bus: &'static str, path: impl Into<String>) -> Object {
    Object { bus, path: path.into() }
}

pub async fn session() -> Option<gio::DBusConnection> {
    gio::bus_get_future(gio::BusType::Session).await.ok()
}

/// Chama um método que pode demorar (parear, por exemplo).
pub async fn call_slow(c: &gio::DBusConnection, o: &Object, iface: &str, method: &str) -> Result<(), glib::Error> {
    c.call_future(Some(o.bus), &o.path, iface, method, None, None, gio::DBusCallFlags::NO_AUTO_START, 90_000).await.map(|_| ())
}

/// Lê a descrição de uma interface que a Wind oferece a outros programas.
pub fn interface(xml: &str) -> gio::DBusInterfaceInfo {
    let node = gio::DBusNodeInfo::for_xml(xml).expect("descrição da interface");
    node.interfaces()[0].clone()
}

/// Responde a um pedido com erro.
pub fn refuse(i: gio::DBusMethodInvocation, name: &str, text: &str) {
    i.return_dbus_error(name, text);
}

/// Avisa quando um programa sai do barramento.
pub fn watch_gone(c: &gio::DBusConnection, name: &str, f: impl Fn() + 'static) -> Watch {
    watch_owner(c, name, move |here| {
        if !here {
            f();
        }
    })
}

/// Avisa quando um serviço entra (verdadeiro) ou sai do barramento.
pub fn watch_owner(c: &gio::DBusConnection, name: &str, f: impl Fn(bool) + 'static) -> Watch {
    c.subscribe_to_signal(
        Some("org.freedesktop.DBus"),
        Some("org.freedesktop.DBus"),
        Some("NameOwnerChanged"),
        Some("/org/freedesktop/DBus"),
        Some(name),
        gio::DBusSignalFlags::NONE,
        move |s| f(s.parameters.child_value(2).str() != Some("")),
    )
}

/// Chama um método. Nunca liga um serviço que esteja parado.
pub async fn call(c: &gio::DBusConnection, o: &Object, iface: &str, method: &str, args: Option<&Variant>) -> Result<Variant, glib::Error> {
    c.call_future(Some(o.bus), &o.path, iface, method, args, None, gio::DBusCallFlags::NO_AUTO_START, 25_000).await
}

pub async fn props(c: &gio::DBusConnection, o: &Object, iface: &str) -> Option<Props> {
    let v = call(c, o, "org.freedesktop.DBus.Properties", "GetAll", Some(&(iface,).to_variant())).await.ok()?;
    v.child_value(0).get::<Props>()
}

pub async fn set(c: &gio::DBusConnection, o: &Object, iface: &str, name: &str, value: Variant) -> Result<(), glib::Error> {
    let args = Variant::tuple_from_iter([iface.to_variant(), name.to_variant(), Variant::from_variant(&value)]);
    call(c, o, "org.freedesktop.DBus.Properties", "Set", Some(&args)).await.map(|_| ())
}

pub trait PropsExt {
    fn text(&self, k: &str) -> String;
    fn flag(&self, k: &str) -> bool;
    fn uint(&self, k: &str) -> u32;
    fn paths(&self, k: &str) -> Vec<String>;
}

impl PropsExt for Props {
    fn text(&self, k: &str) -> String {
        self.get(k).and_then(|v| v.str().map(str::to_string)).unwrap_or_default()
    }
    fn flag(&self, k: &str) -> bool {
        self.get(k).and_then(|v| v.get()).unwrap_or(false)
    }
    fn uint(&self, k: &str) -> u32 {
        self.get(k).and_then(|v| v.get::<u32>().or_else(|| v.get::<u8>().map(u32::from))).unwrap_or(0)
    }
    fn paths(&self, k: &str) -> Vec<String> {
        self.get(k).map(object_paths).unwrap_or_default()
    }
}

pub fn object_paths(v: &Variant) -> Vec<String> {
    if v.type_().is_subtype_of(VariantTy::new("ao").unwrap()) {
        v.iter().filter_map(|x| x.str().map(str::to_string)).collect()
    } else {
        Vec::new()
    }
}

/// Assinatura que se desfaz sozinha quando sai de cena.
pub type Watch = gio::SignalSubscription;

/// Avisa quando propriedades de um objeto mudam. `path` vazio vale para o serviço inteiro.
pub fn watch(c: &gio::DBusConnection, bus: &str, path: Option<&str>, iface: Option<&str>, f: impl Fn() + 'static) -> Watch {
    c.subscribe_to_signal(
        Some(bus),
        Some("org.freedesktop.DBus.Properties"),
        Some("PropertiesChanged"),
        path,
        iface,
        gio::DBusSignalFlags::NONE,
        move |_| f(),
    )
}

/// Texto curto de um erro vindo de outro serviço.
pub fn explain(e: &glib::Error) -> String {
    let mut e = e.clone();
    gio::DBusError::strip_remote_error(&mut e);
    let line = e.message().lines().next().unwrap_or_default();
    line.chars().take(140).collect()
}
