//! Celular pelo KDE Connect. Só existe se o pacote dele estiver instalado, e só roda se a pessoa ligar:
//! ele vem desligado, e desligar encerra o serviço na hora.

use crate::autostart::{self, Program};
use crate::bus::{self, Props, PropsExt, Watch};
use crate::config::Config;
use crate::{apps, system};
use gtk::prelude::*;
use gtk::{gio, glib, glib::Variant};
use std::time::Duration;

const NAME: &str = "org.kde.kdeconnect";
const ROOT: &str = "/modules/kdeconnect";
const DAEMON: &str = "org.kde.kdeconnect.daemon";
const DEVICE: &str = "org.kde.kdeconnect.device";
pub const AUTOSTART: &str = "org.kde.kdeconnect.daemon.desktop";
/// O aplicativo com todos os ajustes de cada celular.
pub const APP: &str = "org.kde.kdeconnect.app.desktop";

/// Mensagens e ícone da bandeja, que sozinhos chamariam o serviço.
pub const EXTRAS: [&str; 2] = ["org.kde.kdeconnect.sms.desktop", "org.kde.kdeconnect.nonplasma.desktop"];

/// A chave está ligada no arquivo de preferências?
pub fn wanted() -> bool {
    wind_ui::config::text("inicio", "ligados").is_some_and(|l| l.split(';').any(|i| i == AUTOSTART))
}

pub fn installed() -> bool {
    system::has("kdeconnectd")
}

#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    pub id: String,
    pub name: String,
    kind: String,
    pub here: bool,
    pub paired: bool,
    /// O outro lado pediu para parear, ou fomos nós.
    pub asked: bool,
    pub asking: bool,
    /// Os dois aparelhos mostram o mesmo código enquanto pareiam.
    pub code: String,
    pub battery: Option<(i32, bool)>,
}

impl Device {
    pub fn icon(&self) -> &'static str {
        match self.kind.as_str() {
            "desktop" => "monitor",
            "laptop" => "laptop",
            "tv" => "monitor",
            _ => "phone",
        }
    }
}

fn program(config: &Config) -> Option<Program> {
    autostart::all(config).into_iter().find(|p| p.id == AUTOSTART)
}

pub fn on(config: &Config) -> bool {
    program(config).is_some_and(|p| p.on)
}

/// Liga agora e nas próximas entradas, ou encerra tudo.
pub async fn set(config: &Config, on: bool) {
    if let Some(p) = program(config) {
        autostart::set(config, &p, on);
        if on {
            return apps::launch(&p.info);
        }
    }
    let Some(c) = bus::session().await else { return };
    // O serviço, o ícone da bandeja e a janela dele. Se um sobrasse, chamaria o serviço de volta.
    for _ in 0..3 {
        let running = pids(&c).await;
        if running.is_empty() {
            break;
        }
        for pid in running {
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
        glib::timeout_future(Duration::from_millis(700)).await;
    }
}

async fn pids(c: &gio::DBusConnection) -> Vec<u32> {
    let bus = bus::object("org.freedesktop.DBus", "/org/freedesktop/DBus");
    let Ok(v) = bus::call(c, &bus, bus.bus, "ListNames", None).await else { return Vec::new() };
    let mut out = Vec::new();
    for name in v.child_value(0).get::<Vec<String>>().unwrap_or_default().iter().filter(|n| n.starts_with(NAME)) {
        if let Ok(v) = bus::call(c, &bus, bus.bus, "GetConnectionUnixProcessID", Some(&(name,).to_variant())).await
            && let Some(pid) = v.child_value(0).get::<u32>()
            && !out.contains(&pid)
        {
            out.push(pid);
        }
    }
    out
}

/// `None` enquanto o serviço não responde.
pub async fn devices(c: &gio::DBusConnection) -> Option<Vec<Device>> {
    let v = bus::call(c, &bus::object(NAME, ROOT), DAEMON, "devices", Some(&(false, false).to_variant())).await.ok()?;
    let mut out = Vec::new();
    for id in v.child_value(0).get::<Vec<String>>()? {
        let o = object(&id);
        let Some(p) = bus::props(c, &o, DEVICE).await else { continue };
        let d = read(id, &p);
        if !d.paired && !d.here {
            continue;
        }
        let battery = bus::object(NAME, format!("{}/battery", o.path));
        let charge = if d.paired && d.here { bus::props(c, &battery, "org.kde.kdeconnect.device.battery").await } else { None };
        out.push(Device { battery: charge.and_then(|b| level(&b)), ..d });
    }
    out.sort_by_key(|d| (!d.paired, !d.here, apps::fold(&d.name)));
    Some(out)
}

fn read(id: String, p: &Props) -> Device {
    Device {
        id,
        // O nome vem do outro aparelho.
        name: crate::markup::cut(&p.text("name"), 60).replace('\n', " "),
        kind: p.text("type"),
        here: p.flag("isReachable"),
        paired: p.flag("isPaired"),
        asked: p.flag("isPairRequestedByPeer"),
        asking: p.flag("isPairRequested"),
        code: p.text("verificationKey").chars().filter(char::is_ascii_hexdigit).collect(),
        battery: None,
    }
}

fn level(b: &Props) -> Option<(i32, bool)> {
    let charge = b.get("charge")?.get::<i32>().filter(|c| (0..=100).contains(c))?;
    Some((charge, b.flag("isCharging")))
}

fn object(id: &str) -> bus::Object {
    bus::object(NAME, format!("{ROOT}/devices/{id}"))
}

pub async fn ask(c: &gio::DBusConnection, id: &str, method: &str) -> Result<(), String> {
    bus::call(c, &object(id), DEVICE, method, None).await.map(|_| ()).map_err(|e| bus::explain(&e))
}

pub async fn send(c: &gio::DBusConnection, id: &str, files: &[gio::File]) -> Result<(), String> {
    let o = bus::object(NAME, format!("{}/share", object(id).path));
    let uris: Vec<String> = files.iter().map(|f| f.uri().to_string()).collect();
    bus::call(c, &o, "org.kde.kdeconnect.device.share", "shareUrls", Some(&(uris,).to_variant()))
        .await
        .map(|_| ())
        .map_err(|e| bus::explain(&e))
}

/// O celular toca até alguém achar.
pub async fn ring(c: &gio::DBusConnection, id: &str) -> Result<(), String> {
    let o = bus::object(NAME, format!("{}/findmyphone", object(id).path));
    bus::call(c, &o, "org.kde.kdeconnect.device.findmyphone", "ring", None).await.map(|_| ()).map_err(|e| bus::explain(&e))
}

/// Pede aos aparelhos da rede que se apresentem de novo.
pub async fn look(c: &gio::DBusConnection) {
    let _ = bus::call(c, &bus::object(NAME, ROOT), DAEMON, "forceOnNetworkChange", None::<&Variant>).await;
}

/// Qualquer mudança no serviço, e a entrada ou a saída dele.
pub fn watch(c: &gio::DBusConnection, f: impl Fn() + Clone + 'static) -> [Watch; 2] {
    let g = f.clone();
    [
        c.subscribe_to_signal(Some(NAME), None, None, None, None, gio::DBusSignalFlags::NONE, move |_| g()),
        bus::watch_owner(c, NAME, move |_| f()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_device() {
        let p: Props = [
            ("name", "Moto\ng84".to_variant()),
            ("type", "phone".to_variant()),
            ("isReachable", true.to_variant()),
            ("verificationKey", "9EF0 <b>DB6C".to_variant()),
        ]
        .map(|(k, v)| (k.to_string(), v))
        .into();
        let d = read("x".into(), &p);
        assert_eq!((d.name.as_str(), d.icon(), d.here, d.paired, d.code.as_str()), ("Moto g84", "phone", true, false, "9EF0bDB6C"));
        let charge = |n: i32| level(&Props::from([("charge".to_string(), n.to_variant())]));
        assert_eq!((charge(80), charge(-1)), (Some((80, false)), None));
    }
}
