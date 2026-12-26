//! Rede pelo NetworkManager.

use crate::bus::{self, Object, Props, PropsExt};
use crate::i18n::tr;
use gtk::glib::{Variant, VariantDict, prelude::*};
use gtk::prelude::NetworkMonitorExt;
use gtk::{gio, glib};
use std::collections::HashMap;

pub const NM: &str = "org.freedesktop.NetworkManager";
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
    /// O NetworkManager está cuidando da rede.
    pub managed: bool,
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

    /// Ícone com mais ou menos arcos, conforme a força do sinal.
    pub fn icon(&self) -> &'static str {
        match self.strength {
            0..25 => "wifi-1",
            25..50 => "wifi-2",
            50..75 => "wifi-3",
            _ => "wifi",
        }
    }
}

impl Status {
    pub fn icon(&self) -> &'static str {
        match self.link {
            Link::Wifi => "wifi",
            Link::Wired => "wired",
            Link::Offline => "offline",
        }
    }
}

pub fn root() -> Object {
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
    let mut kind = p.text("PrimaryConnectionType");
    let mut active = p.text("PrimaryConnection");
    let mut s = Status { wifi_on: p.flag("WirelessEnabled"), managed: true, ..Default::default() };
    // Com uma VPN ligada, a principal passa a ser ela. Aqui interessa por onde a internet chega.
    if matches!(kind.as_str(), "vpn" | "wireguard" | "tun") {
        for a in p.paths("ActiveConnections") {
            let Some(x) = bus::props(c, &bus::object(NM, a.as_str()), "org.freedesktop.NetworkManager.Connection.Active").await else {
                continue;
            };
            let k = x.text("Type");
            if x.uint("State") == 2 && matches!(k.as_str(), "802-11-wireless" | "802-3-ethernet") {
                (kind, active) = (k, a);
                break;
            }
        }
    }
    // 60 ou mais: conectado ao menos à rede local.
    if p.uint("State") >= 60 {
        s.link = if kind == "802-11-wireless" { Link::Wifi } else { Link::Wired };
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

pub fn path(p: &str) -> Variant {
    glib::variant::ObjectPath::try_from(p.to_string()).map(|o| o.to_variant()).unwrap_or_else(|_| "/".to_variant())
}

/// Conecta e espera o resultado. O NetworkManager guarda a senha das redes novas.
/// O erro já vem pronto para mostrar.
pub async fn connect(c: &gio::DBusConnection, n: &Network, password: Option<&str>) -> Result<(), String> {
    let fail = |e: glib::Error| tf!("Não deu certo: {}", bus::explain(&e));
    if let (Some(s), None) = (&n.saved, password) {
        let args = Variant::tuple_from_iter([path(s), path(&n.device), path(&n.point)]);
        let v = bus::call(c, &root(), NM, "ActivateConnection", Some(&args)).await.map_err(fail)?;
        let r = settle(c, n, v.child_value(0).str().unwrap_or_default()).await;
        return r.map_err(|wrong| {
            if wrong {
                tr("A senha salva não serve mais. Esqueça a rede com o botão direito e entre de novo.")
            } else {
                tr("A rede não respondeu.")
            }
            .into()
        });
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
    let v = bus::call(c, &root(), NM, "AddAndActivateConnection", Some(&args)).await.map_err(fail)?;
    let (new, active) = (v.child_value(0), v.child_value(1));
    let r = settle(c, n, active.str().unwrap_or_default()).await;
    r.map_err(|wrong| {
        // Não deixa salva uma rede que nunca conectou.
        let (c, new) = (c.clone(), new.str().unwrap_or_default().to_string());
        glib::spawn_future_local(async move { drop(delete(&c, &new).await) });
        if wrong || password.is_some() { tr("Não conectou. Confira a senha.") } else { tr("A rede não respondeu.") }.into()
    })
}

/// Espera a conexão terminar de subir. O erro diz se o motivo foi a senha.
async fn settle(c: &gio::DBusConnection, n: &Network, active: &str) -> Result<(), bool> {
    const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
    for _ in 0..90 {
        match bus::props(c, &bus::object(NM, active), ACTIVE).await.map(|p| p.uint("State")) {
            Some(2) => return Ok(()),
            Some(0 | 1) => {}
            // Desativando, desativada ou já removida.
            _ => {
                let dev = bus::props(c, &bus::object(NM, n.device.as_str()), "org.freedesktop.NetworkManager.Device").await;
                let reason = dev.and_then(|d| d.get("StateReason")?.get::<(u32, u32)>()).map_or(0, |r| r.1);
                // 7: faltou a senha certa; 8 a 11: a autenticação caiu ou demorou demais.
                return Err((7..=11).contains(&reason));
            }
        }
        glib::timeout_future(std::time::Duration::from_millis(400)).await;
    }
    Err(false)
}

pub async fn delete(c: &gio::DBusConnection, connection: &str) -> Result<(), glib::Error> {
    bus::call(c, &bus::object(NM, connection), "org.freedesktop.NetworkManager.Settings.Connection", "Delete", None).await.map(|_| ())
}

/// Apaga a rede salva, com a senha.
pub async fn forget(c: &gio::DBusConnection, n: &Network) -> Result<(), glib::Error> {
    match &n.saved {
        Some(s) => delete(c, s).await,
        None => Ok(()),
    }
}

pub async fn disconnect(c: &gio::DBusConnection, n: &Network) -> Result<(), glib::Error> {
    bus::call(c, &bus::object(NM, n.device.as_str()), "org.freedesktop.NetworkManager.Device", "Disconnect", None).await.map(|_| ())
}
