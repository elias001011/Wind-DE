//! Bateria, modo de energia, sessão (desligar, suspender...) e brilho da tela.

use crate::bus::{self, Object, PropsExt};
use crate::i18n::tr;
use gtk::gio;
use gtk::gio::prelude::*;
use gtk::glib::{self, Variant};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const LOGIN: &str = "org.freedesktop.login1";

/// Carga e se está carregando. `None` em computador sem bateria.
pub async fn battery(c: &gio::DBusConnection) -> Option<(f64, bool)> {
    let p = bus::props(c, &display_device(), "org.freedesktop.UPower.Device").await?;
    if !p.flag("IsPresent") || p.uint("Type") != 2 {
        return None;
    }
    let pct = p.get("Percentage").and_then(|v| v.get::<f64>())?;
    Some((pct, matches!(p.uint("State"), 1 | 4)))
}

fn display_device() -> Object {
    bus::object("org.freedesktop.UPower", "/org/freedesktop/UPower/devices/DisplayDevice")
}

pub fn watch_battery(c: &gio::DBusConnection, f: impl Fn() + 'static) -> bus::Watch {
    bus::watch(c, display_device().bus, Some(&display_device().path), None, f)
}

/// Este computador tem uma tampa que o sistema enxerga?
pub async fn has_lid(c: &gio::DBusConnection) -> bool {
    let o = bus::object("org.freedesktop.UPower", "/org/freedesktop/UPower");
    bus::props(c, &o, "org.freedesktop.UPower").await.is_some_and(|p| p.flag("LidIsPresent"))
}

/// Avisa quando o computador volta da suspensão, para acertar o relógio.
pub fn watch_wake(c: &gio::DBusConnection, f: impl Fn() + 'static) -> bus::Watch {
    c.subscribe_to_signal(
        Some(LOGIN),
        Some("org.freedesktop.login1.Manager"),
        Some("PrepareForSleep"),
        Some("/org/freedesktop/login1"),
        None,
        gio::DBusSignalFlags::NONE,
        move |s| {
            if s.parameters.child_value(0).get::<bool>() == Some(false) {
                f();
            }
        },
    )
}

/// Pede ao logind para deixar uma tecla (`handle-power-key`, `handle-lid-switch`) com a Wind.
/// O pedido vale enquanto o arquivo devolvido existir.
pub async fn inhibit(what: &str, why: &str) -> Option<OwnedFd> {
    let c = bus::system().await?;
    let args = (what, "Wind", why, "block").to_variant();
    let r = c
        .call_with_unix_fd_list_future(
            Some(LOGIN),
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "Inhibit",
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            10_000,
            None::<&gio::UnixFDList>,
        )
        .await;
    match r {
        Ok((_, fds)) => fds?.get(0).ok(),
        Err(e) => {
            eprintln!("wind-shell: {why}: {}", bus::explain(&e));
            None
        }
    }
}

/// Caminho desta sessão no logind.
pub async fn session(c: &gio::DBusConnection) -> Option<Object> {
    let id = std::env::var("XDG_SESSION_ID").unwrap_or_default();
    let (method, args) = if id.is_empty() { ("GetSessionByPID", (0u32,).to_variant()) } else { ("GetSession", (id,).to_variant()) };
    let v =
        bus::call(c, &bus::object(LOGIN, "/org/freedesktop/login1"), "org.freedesktop.login1.Manager", method, Some(&args)).await.ok()?;
    Some(bus::object(LOGIN, v.child_value(0).str()?))
}

/// `signal` é Lock ou Unlock: pedidos feitos com `loginctl lock-session` e `loginctl unlock-session`.
pub fn watch_session(c: &gio::DBusConnection, session: &Object, signal: &str, f: impl Fn() + 'static) -> bus::Watch {
    c.subscribe_to_signal(
        Some(LOGIN),
        Some("org.freedesktop.login1.Session"),
        Some(signal),
        Some(&session.path),
        None,
        gio::DBusSignalFlags::NONE,
        move |_| f(),
    )
}

// Modo de energia (power-profiles-daemon ou tuned-ppd).

const PPD: &str = "org.freedesktop.UPower.PowerProfiles";

fn ppd() -> Object {
    bus::object(PPD, "/org/freedesktop/UPower/PowerProfiles")
}

#[derive(Clone, Default, Debug)]
pub struct Profiles {
    pub active: String,
    pub all: Vec<String>,
}

pub fn profile_name(id: &str) -> &str {
    match id {
        "performance" => tr("Desempenho"),
        "balanced" => tr("Equilibrado"),
        "power-saver" => tr("Economia"),
        other => other,
    }
}

pub async fn profiles(c: &gio::DBusConnection) -> Option<Profiles> {
    let p = bus::props(c, &ppd(), PPD).await?;
    let mut all: Vec<String> = p.get("Profiles")?.iter().filter_map(|d| d.get::<bus::Props>()).map(|d| d.text("Profile")).collect();
    all.reverse();
    Some(Profiles { active: p.text("ActiveProfile"), all })
}

pub fn watch_profiles(c: &gio::DBusConnection, f: impl Fn() + 'static) -> bus::Watch {
    bus::watch(c, PPD, Some(&ppd().path), None, f)
}

pub async fn set_profile(c: &gio::DBusConnection, id: &str) -> Result<(), glib::Error> {
    bus::set(c, &ppd(), PPD, "ActiveProfile", id.to_variant()).await
}

// Sessão.

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Restart,
    PowerOff,
    Suspend,
    Lock,
    Exit,
}

pub async fn run(a: Action) -> Result<(), String> {
    let method = match a {
        Action::Restart => "Reboot",
        Action::PowerOff => "PowerOff",
        Action::Suspend => "Suspend",
        Action::Lock => return crate::lock::start().map_err(|e| e.to_string()),
        Action::Exit => {
            let ok = Command::new("labwc").arg("--exit").env_remove("GSK_RENDERER").status();
            return match ok {
                Ok(s) if s.success() => Ok(()),
                _ => Err("não consegui encerrar a sessão".into()),
            };
        }
    };
    let c = bus::system().await.ok_or("sem acesso ao sistema")?;
    let o = bus::object(LOGIN, "/org/freedesktop/login1");
    bus::call(&c, &o, "org.freedesktop.login1.Manager", method, Some(&(true,).to_variant())).await.map(|_| ()).map_err(|e| bus::explain(&e))
}

// Brilho: tela interna pelo sistema; monitor externo pelo ddcutil, se estiver instalado.

#[derive(Clone, Debug)]
pub enum Light {
    Panel { name: String, max: u32 },
    Monitor { max: u32 },
}

fn read(p: PathBuf) -> Option<u32> {
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}

/// Descobre como mexer no brilho e devolve o valor atual (0 a 1).
pub async fn light() -> Option<(Light, f64)> {
    let root = std::env::var_os("WIND_BACKLIGHT").map(PathBuf::from).unwrap_or("/sys/class/backlight".into());
    if let Some(dir) = std::fs::read_dir(root).ok().and_then(|mut d| d.next()?.ok()) {
        let max = read(dir.path().join("max_brightness")).filter(|m| *m > 0)?;
        let now = read(dir.path().join("brightness"))?;
        return Some((Light::Panel { name: dir.file_name().to_string_lossy().into_owned(), max }, now as f64 / max as f64));
    }
    // Resposta curta do ddcutil: "VCP 10 C 60 100".
    let out = gio::spawn_blocking(|| {
        Command::new("ddcutil").args(["getvcp", "10", "--brief"]).stdin(Stdio::null()).stderr(Stdio::null()).output()
    })
    .await
    .ok()?
    .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut n = text.lines().find(|l| l.starts_with("VCP 10 C"))?.split_whitespace().skip(3).filter_map(|x| x.parse::<u32>().ok());
    let (now, max) = (n.next()?, n.next().filter(|m| *m > 0)?);
    Some((Light::Monitor { max }, now as f64 / max as f64))
}

pub async fn set_light(l: &Light, value: f64) -> Result<(), String> {
    // Nunca chega a zero, para a tela não apagar de vez.
    let level = |max: u32| ((max as f64 * value).round() as u32).clamp((max / 100).max(1), max);
    match l {
        Light::Panel { name, max } => {
            let c = bus::system().await.ok_or("sem acesso ao sistema")?;
            let o = bus::object(LOGIN, "/org/freedesktop/login1/session/auto");
            let args: Variant = ("backlight", name.as_str(), level(*max)).to_variant();
            bus::call(&c, &o, "org.freedesktop.login1.Session", "SetBrightness", Some(&args))
                .await
                .map(|_| ())
                .map_err(|e| bus::explain(&e))
        }
        Light::Monitor { max } => {
            let v = level(*max).to_string();
            let ok =
                gio::spawn_blocking(move || Command::new("ddcutil").args(["setvcp", "10", &v, "--noverify"]).stdin(Stdio::null()).status())
                    .await;
            match ok {
                Ok(Ok(s)) if s.success() => Ok(()),
                _ => Err("o monitor não aceitou o brilho".into()),
            }
        }
    }
}
