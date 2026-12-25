//! Rede pelo NetworkManager.

use crate::bus::{self, Object, Props, PropsExt};
use gtk::glib::{Variant, VariantDict, prelude::*};
use gtk::prelude::NetworkMonitorExt;
use gtk::{gio, glib};
use std::collections::HashMap;

const NM: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop/NetworkManager";

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Link {
    #[default]
    Offline,
    Wired,
    Wifi,
}

#[derive(Clone, Default, Debug)]
pub struct Status {
    pub link: Link,
    pub name: String,
    pub wifi_device: bool,
    pub wifi_on: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Security {
    Open,
    Personal,
    Sae,
    Enterprise,
}

#[derive(Clone, Debug)]
pub struct Network {
    pub ssid: String,
    pub strength: u32,
    pub security: Security,
    pub active: bool,
    saved: Option<String>,
    device: String,
    point: String,
}

impl Network {
    pub fn is_saved(&self) -> bool {
        self.saved.is_some()
    }
}

fn root() -> Object {
    bus::object(NM, ROOT)
}

pub fn watch(c: &gio::DBusConnection, f: impl Fn() + 'static) -> bus::Watch {
    bus::watch(c, NM, Some(ROOT), None, f)
}

pub async fn status(c: &gio::DBusConnection) -> Status {
    let Some(p) = bus::props(c, &root(), NM).await else {
        // Sem NetworkManager ainda dá para saber se há rede.
        let up = gio::NetworkMonitor::default().is_network_available();
        return Status { link: if up { Link::Wired } else { Link::Offline }, ..Default::default() };
    };
    let kind = p.text("PrimaryConnectionType");
    let mut s = Status { wifi_on: p.flag("WirelessEnabled"), ..Default::default() };
    // 60 ou mais: conectado ao menos à rede local.
    if p.uint("State") >= 60 {
        s.link = if kind == "802-11-wireless" { Link::Wifi } else { Link::Wired };
        let active = p.text("PrimaryConnection");
        if active.len() > 1
            && let Some(a) = bus::props(c, &bus::object(NM, active), "org.freedesktop.NetworkManager.Connection.Active").await
        {
            s.name = a.text("Id");
        }
    }
    s.wifi_device = !wifi_devices(c, &p).await.is_empty();
    s
}

async fn wifi_devices(c: &gio::DBusConnection, p: &Props) -> Vec<String> {
    let mut out = Vec::new();
    for d in p.paths("Devices") {
        if let Some(x) = bus::props(c, &bus::object(NM, d.as_str()), "org.freedesktop.NetworkManager.Device").await
            && x.uint("DeviceType") == 2
        {
            out.push(d);
        }
    }
    out
}

fn bytes(v: Option<&Variant>) -> String {
    v.and_then(|v| v.get::<Vec<u8>>()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn security(p: &Props) -> Security {
    let keys = p.uint("WpaFlags") | p.uint("RsnFlags");
    if keys & 0x100 != 0 {
        Security::Personal
    } else if keys & 0x400 != 0 {
        Security::Sae
    } else if keys & (0x200 | 0x2000) != 0 {
        Security::Enterprise
    } else if keys & 0x1800 != 0 || p.uint("Flags") & 1 == 0 {
        Security::Open
    } else {
        // WEP: antigo e inseguro, não tratado aqui.
        Security::Enterprise
    }
}

/// Conexões Wi-Fi já salvas: nome da rede e caminho.
async fn saved(c: &gio::DBusConnection) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let settings = bus::object(NM, "/org/freedesktop/NetworkManager/Settings");
    let Ok(list) = bus::call(c, &settings, "org.freedesktop.NetworkManager.Settings", "ListConnections", None).await else { return out };
    for path in bus::object_paths(&list.child_value(0)) {
        let o = bus::object(NM, path.as_str());
        if let Ok(v) = bus::call(c, &o, "org.freedesktop.NetworkManager.Settings.Connection", "GetSettings", None).await
            && let Some(all) = v.child_value(0).get::<HashMap<String, Props>>()
            && let Some(w) = all.get("802-11-wireless")
        {
            out.insert(bytes(w.get("ssid")), path);
        }
    }
    out
}

pub async fn scan(c: &gio::DBusConnection) {
    let Some(p) = bus::props(c, &root(), NM).await else { return };
    for d in wifi_devices(c, &p).await {
        let args = Variant::tuple_from_iter([Props::new().to_variant()]);
        let _ = bus::call(c, &bus::object(NM, d), "org.freedesktop.NetworkManager.Device.Wireless", "RequestScan", Some(&args)).await;
    }
}

pub async fn networks(c: &gio::DBusConnection) -> Vec<Network> {
    let Some(p) = bus::props(c, &root(), NM).await else { return Vec::new() };
    let saved = saved(c).await;
    let mut out: Vec<Network> = Vec::new();
    for d in wifi_devices(c, &p).await {
        let dev = bus::object(NM, d.as_str());
        let Some(w) = bus::props(c, &dev, "org.freedesktop.NetworkManager.Device.Wireless").await else { continue };
        let current = w.text("ActiveAccessPoint");
        for point in w.paths("AccessPoints") {
            let Some(a) = bus::props(c, &bus::object(NM, point.as_str()), "org.freedesktop.NetworkManager.AccessPoint").await else {
                continue;
            };
            let ssid = bytes(a.get("Ssid"));
            if ssid.is_empty() {
                continue;
            }
            let n = Network {
                strength: a.uint("Strength"),
                security: security(&a),
                active: point == current,
                saved: saved.get(&ssid).cloned(),
                device: d.clone(),
                point,
                ssid,
            };
            // A mesma rede aparece uma vez por antena; fica a que está em uso ou a mais forte.
            match out.iter_mut().find(|o| o.ssid == n.ssid) {
                Some(o) if n.active || (!o.active && n.strength > o.strength) => *o = n,
                Some(_) => {}
                None => out.push(n),
            }
        }
    }
    out.sort_by_key(|n| (!n.active, !n.is_saved(), std::cmp::Reverse(n.strength)));
    out
}

pub async fn set_wifi(c: &gio::DBusConnection, on: bool) -> Result<(), glib::Error> {
    bus::set(c, &root(), NM, "WirelessEnabled", on.to_variant()).await
}

fn path(p: &str) -> Variant {
    glib::variant::ObjectPath::try_from(p.to_string()).map(|o| o.to_variant()).unwrap_or_else(|_| "/".to_variant())
}

/// Conecta. Redes novas com senha recebem a senha digitada; o NetworkManager guarda.
pub async fn connect(c: &gio::DBusConnection, n: &Network, password: Option<&str>) -> Result<(), glib::Error> {
    if let (Some(s), None) = (&n.saved, password) {
        let args = Variant::tuple_from_iter([path(s), path(&n.device), path(&n.point)]);
        return bus::call(c, &root(), NM, "ActivateConnection", Some(&args)).await.map(|_| ());
    }
    let mut settings: HashMap<String, Variant> = HashMap::new();
    if let Some(pw) = password {
        let d = VariantDict::new(None);
        d.insert("key-mgmt", if n.security == Security::Sae { "sae" } else { "wpa-psk" });
        d.insert("psk", pw);
        settings.insert("802-11-wireless-security".into(), d.end());
    }
    // a{sa{sv}}: o conversor de mapas embrulharia o valor, então monta à mão.
    let entries = settings.iter().map(|(k, v)| Variant::from_dict_entry(&k.to_variant(), v));
    let map = Variant::array_from_iter_with_type(glib::VariantTy::new("{sa{sv}}").unwrap(), entries);
    let args = Variant::tuple_from_iter([map, path(&n.device), path(&n.point)]);
    bus::call(c, &root(), NM, "AddAndActivateConnection", Some(&args)).await.map(|_| ())
}

pub async fn disconnect(c: &gio::DBusConnection, n: &Network) -> Result<(), glib::Error> {
    bus::call(c, &bus::object(NM, n.device.as_str()), "org.freedesktop.NetworkManager.Device", "Disconnect", None).await.map(|_| ())
}
