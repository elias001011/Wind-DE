//! Bateria, modo de energia, sessão (desligar, suspender...), brilho da tela e luz do teclado.

use crate::bus::{self, Object, PropsExt};
use crate::i18n::tr;
use gtk::gio;
use gtk::gio::prelude::*;
use gtk::glib::{self, Variant};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const LOGIN: &str = "org.freedesktop.login1";

/// Carga e se está carregando. `None` em computador sem bateria.
pub async fn battery(c: &gio::DBusConnection) -> Option<(f64, bool)> {
    let p = bus::props(c, &display_device(), "org.freedesktop.UPower.Device").await?;
    if !p.flag("IsPresent") || p.uint("Type") != 2 {
        return None;
    }
    let pct = p.get("Percentage").and_then(|v| v.get::<f64>()).filter(|v| v.is_finite())?.clamp(0.0, 100.0);
    Some((pct, matches!(p.uint("State"), 1 | 4)))
}

fn display_device() -> Object {
    bus::object("org.freedesktop.UPower", "/org/freedesktop/UPower/devices/DisplayDevice")
}

pub fn watch_battery(c: &gio::DBusConnection, f: impl Fn() + 'static) -> bus::Watch {
    bus::watch(c, display_device().bus, Some(&display_device().path), None, f)
}

/// A bateria pode aparecer quando o serviço começa, antes de mandar qualquer mudança.
pub fn watch_battery_owner(c: &gio::DBusConnection, f: impl Fn() + 'static) -> bus::Watch {
    bus::watch_owner(c, display_device().bus, move |_| f())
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

/// Uma tela de entrada já aberta na mesma estação. Não abre um processo nem muda a sessão de outro usuário.
async fn seat_greeter(c: &gio::DBusConnection) -> Option<(String, String)> {
    let own = session(c).await?;
    let p = bus::props(c, &own, "org.freedesktop.login1.Session").await?;
    let seat = p.get("Seat")?;
    let name = seat.child_value(0).str()?.to_string();
    let path = seat.child_value(1).str()?.to_string();
    if name.is_empty() || p.flag("Remote") {
        return None;
    }
    let p = bus::props(c, &bus::object(LOGIN, path), "org.freedesktop.login1.Seat").await?;
    if !p.flag("CanMultiSession") {
        return None;
    }
    for item in p.get("Sessions")?.iter() {
        let id = item.child_value(0).str()?.to_string();
        let path = item.child_value(1).str()?.to_string();
        let Some(p) = bus::props(c, &bus::object(LOGIN, path), "org.freedesktop.login1.Session").await else { continue };
        // Nunca ir direto para a área de trabalho de outra conta: somente uma tela que autentica.
        if p.text("Class") == "greeter" && !p.flag("Remote")
            && matches!(p.text("Type").as_str(), "wayland" | "x11")
            && matches!(p.text("Service").as_str(), "greetd" | "gdm-launch-environment" | "lightdm-greeter" | "sddm-greeter")
        {
            return Some((id, name));
        }
    }
    None
}

pub async fn has_greeter(c: &gio::DBusConnection) -> bool {
    seat_greeter(c).await.is_some()
}

/// Confere novamente, pois a tela de entrada pode ter saído enquanto a máquina estava bloqueada.
pub async fn switch_to_greeter(c: &gio::DBusConnection) -> bool {
    let Some((id, seat)) = seat_greeter(c).await else { return false };
    let manager = bus::object(LOGIN, "/org/freedesktop/login1");
    bus::call(c, &manager, "org.freedesktop.login1.Manager", "ActivateSessionOnSeat", Some(&(id, seat).to_variant())).await.is_ok()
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

pub fn profile_icon(id: &str) -> &'static str {
    match id {
        "performance" => "energy",
        "power-saver" => "leaf",
        _ => "gauge",
    }
}

/// Só mostra uma marca de modo quando o serviço confirma que ele existe.
pub fn indicator_mode(p: &Profiles) -> Option<crate::icon::BatteryMode> {
    use crate::icon::BatteryMode;
    if !p.all.contains(&p.active) {
        return None;
    }
    match p.active.as_str() {
        "balanced" => Some(BatteryMode::Normal),
        "power-saver" => Some(BatteryMode::Economy),
        "performance" => Some(BatteryMode::Performance),
        _ => None,
    }
}

pub fn indicator_profile(mode: crate::icon::BatteryMode) -> &'static str {
    use crate::icon::BatteryMode;
    match mode {
        BatteryMode::Normal => "balanced",
        BatteryMode::Economy => "power-saver",
        BatteryMode::Performance => "performance",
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

pub fn watch_profile_owner(c: &gio::DBusConnection, f: impl Fn() + 'static) -> bus::Watch {
    bus::watch_owner(c, PPD, move |_| f())
}

/// Alterna economia e o modo escolhido na seta, com equilíbrio de fábrica.
/// Um modo que saiu da lista (p. ex. desempenho) nunca é pedido ao sistema.
pub fn toggle_profile<'a>(p: &'a Profiles, remembered: Option<&str>) -> Option<&'a str> {
    let supported = |id: &str| p.all.iter().find(|x| x.as_str() == id).map(String::as_str);
    if p.active != "power-saver" {
        supported("power-saver")
    } else {
        remembered.filter(|&id| id != "power-saver").and_then(supported)
            .or_else(|| supported("balanced"))
            .or_else(|| p.all.iter().find(|x| x.as_str() != "power-saver").map(String::as_str))
    }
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Light {
    Panel { name: String, max: u32 },
    Monitor { max: u32 },
}

fn read(p: PathBuf) -> Option<u32> {
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}

/// Pasta de aparelhos do sistema. A variável é para os testes.
fn devices(test: &str, normal: &str) -> Vec<PathBuf> {
    let root = std::env::var_os(test).map(PathBuf::from).unwrap_or(normal.into());
    let mut all: Vec<PathBuf> = std::fs::read_dir(root).into_iter().flatten().flatten().map(|d| d.path()).collect();
    all.sort();
    all
}

fn name_of(dir: &Path) -> String {
    dir.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Notebook com duas placas de vídeo tem dois controles, e só um mexe na tela: primeiro os do próprio
/// notebook, depois o da placa que está com a tela ligada.
fn panel_order(kind: &str, connector: &str) -> u8 {
    match (kind.trim(), connector.trim()) {
        ("firmware", _) => 0,
        ("platform", _) => 1,
        (_, "enabled") => 2,
        _ => 3,
    }
}

pub fn panel_light() -> Option<(Light, f64)> {
    let text = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let mut all = devices("WIND_BACKLIGHT", "/sys/class/backlight");
    all.sort_by_key(|d| panel_order(&text(d.join("type")), &text(d.join("device/enabled"))));
    all.iter().find_map(|d| {
        let max = read(d.join("max_brightness")).filter(|m| *m > 0)?;
        let now = read(d.join("brightness"))?;
        Some((Light::Panel { name: name_of(d), max }, (now.min(max)) as f64 / max as f64))
    })
}

/// Descobre como mexer no brilho e devolve o valor atual (0 a 1).
pub async fn light() -> Option<(Light, f64)> {
    if let Some(p) = panel_light() {
        return Some(p);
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

/// Teclas rápidas podem se somar antes de o logind responder, mas um valor novo do hardware tem prioridade.
pub fn brightness_base(now: f64, pending: Option<(f64, f64)>) -> f64 {
    pending.filter(|(before, _)| (*before - now).abs() < 1e-6).map_or(now, |(_, wanted)| wanted)
}

/// Um evento do próprio teclado pode chegar logo antes ou depois do atalho correspondente.
pub fn hardware_key_change(pressed: std::time::Instant, event: Option<std::time::Instant>) -> bool {
    event.is_some_and(|t| t >= pressed || pressed.duration_since(t) <= std::time::Duration::from_millis(50))
}

pub async fn set_light(l: &Light, value: f64) -> Result<(), String> {
    // Nunca chega a zero, para a tela não apagar de vez.
    let level = |max: u32| ((max as f64 * value).round() as u32).clamp((max / 100).max(1), max);
    match l {
        Light::Panel { name, max } => set_level("backlight", name, level(*max)).await,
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

/// O logind muda o brilho dos aparelhos da sessão sem pedir senha.
async fn set_level(kind: &str, name: &str, level: u32) -> Result<(), String> {
    let c = bus::system().await.ok_or("sem acesso ao sistema")?;
    let o = bus::object(LOGIN, "/org/freedesktop/login1/session/auto");
    let args: Variant = (kind, name, level).to_variant();
    bus::call(&c, &o, "org.freedesktop.login1.Session", "SetBrightness", Some(&args)).await.map(|_| ()).map_err(|e| bus::explain(&e))
}

// Luz do teclado. Só existe em alguns notebooks e teclados USB.

#[derive(Clone, PartialEq, Debug)]
pub struct Glow {
    dir: PathBuf,
    /// Muitos têm só dois ou três níveis.
    pub max: u32,
}

/// O que as teclas de luz pedem.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Turn {
    Up,
    Down,
    Toggle,
}

pub fn glow() -> Option<Glow> {
    let mut all = devices("WIND_LEDS", "/sys/class/leds");
    all.retain(|d| name_of(d).contains("kbd_backlight"));
    // O do notebook vem antes do de um teclado ligado por USB.
    all.sort_by_key(|d| d.canonicalize().is_ok_and(|p| p.to_string_lossy().contains("/usb")));
    all.into_iter().find_map(|dir| Some(Glow { max: read(dir.join("max_brightness")).filter(|m| *m > 0)?, dir }))
}

impl Glow {
    pub fn now(&self) -> Option<u32> {
        read(self.dir.join("brightness")).map(|n| n.min(self.max))
    }

    /// Identifica só a memória do último nível aceso; o valor atual fica a cargo do systemd-backlight.
    pub fn memory_key(&self) -> Option<String> {
        let name = name_of(&self.dir);
        (name.len() <= 128 && !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.')))
            .then(|| format!("luz_{name}_{}", self.max))
    }

    pub async fn set(&self, level: u32) -> Result<(), String> {
        set_level("leds", &name_of(&self.dir), level.min(self.max)).await
    }

    /// Nestes o próprio notebook às vezes muda a luz sozinho ao apertar a tecla.
    pub fn by_itself(&self) -> bool {
        self.dir.join("brightness_hw_changed").exists()
    }

    /// Avisa quando o próprio notebook muda a luz: em alguns a tecla nem chega ao sistema. A espera fica parada no
    /// kernel, que só acorda nessa hora.
    pub fn watch(&self, f: impl Fn() + 'static) {
        use std::io::{Read, Seek};
        use std::os::fd::AsRawFd;
        let Ok(mut file) = std::fs::File::open(self.dir.join("brightness_hw_changed")) else { return };
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            loop {
                // Ler de novo é o que prepara o próximo aviso. Antes da primeira mudança não há o que ler.
                let _ = file.rewind();
                let _ = file.read(&mut [0; 16]);
                let mut fd = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLPRI | libc::POLLERR, revents: 0 };
                let woke = unsafe { libc::poll(&mut fd, 1, -1) };
                // O teclado saiu, ou não é um arquivo que avisa.
                if woke < 1 || fd.revents & libc::POLLPRI == 0 || tx.send_blocking(()).is_err() {
                    return;
                }
            }
        });
        gtk::glib::spawn_future_local(async move {
            while rx.recv().await.is_ok() {
                f();
            }
        });
    }

    /// Um degrau das teclas: de um em um quando há poucos níveis.
    pub fn step(&self) -> u32 {
        (self.max / 10).max(1)
    }

    /// Nível depois da tecla. `last` é o último aceso, para onde a tecla de ligar volta.
    pub fn turn(&self, now: u32, last: u32, t: Turn) -> u32 {
        match t {
            Turn::Up => (now + self.step()).min(self.max),
            Turn::Down => now.saturating_sub(self.step()),
            Turn::Toggle if now > 0 => 0,
            Turn::Toggle if last > 0 => last.min(self.max),
            Turn::Toggle => self.max,
        }
    }
}

/// O computador sabe suspender? Sem resposta, vale o sim: quem recusa é o sistema.
pub async fn can_suspend(c: &gio::DBusConnection) -> bool {
    let o = bus::object(LOGIN, "/org/freedesktop/login1");
    let r = bus::call(c, &o, "org.freedesktop.login1.Manager", "CanSuspend", None).await;
    r.ok().is_none_or(|v| v.child_value(0).str() != Some("na"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_hardware_brightness_beats_pending_steps() {
        assert_eq!(brightness_base(0.4, Some((0.4, 0.45))), 0.45);
        assert_eq!(brightness_base(0.2, Some((0.4, 0.45))), 0.2);
        assert_eq!(brightness_base(0.4, None), 0.4);
        let now = std::time::Instant::now();
        let ms = std::time::Duration::from_millis;
        assert!(hardware_key_change(now, Some(now - ms(20))));
        assert!(hardware_key_change(now, Some(now + ms(20))));
        assert!(!hardware_key_change(now, Some(now - ms(200))));
        assert!(!hardware_key_change(now, None));
    }

    #[test]
    fn keyboard_light_steps() {
        let few = Glow { dir: "/sys/class/leds/asus::kbd_backlight".into(), max: 3 };
        assert_eq!(few.memory_key().as_deref(), Some("luz_asus::kbd_backlight_3"));
        assert_eq!(few.turn(2, 0, Turn::Up), 3);
        assert_eq!(few.turn(3, 0, Turn::Up), 3);
        assert_eq!(few.turn(0, 0, Turn::Down), 0);
        assert_eq!(few.turn(2, 2, Turn::Toggle), 0);
        assert_eq!(few.turn(0, 2, Turn::Toggle), 2);
        assert_eq!(few.turn(0, 0, Turn::Toggle), 3);
        let many = Glow { dir: "/x".into(), max: 255 };
        assert_eq!((many.turn(0, 0, Turn::Up), many.turn(250, 0, Turn::Up)), (25, 255));
    }

    #[test]
    fn screen_with_two_cards() {
        let mut all = [("raw", "disabled"), ("raw", "enabled"), ("platform", ""), ("firmware\n", "")];
        all.sort_by_key(|(k, c)| panel_order(k, c));
        assert_eq!(all, [("firmware\n", ""), ("platform", ""), ("raw", "enabled"), ("raw", "disabled")]);
    }
}

#[cfg(test)]
mod profile_toggle_tests {
    use super::*;

    #[test]
    fn toggle_remembers_available_profile_and_falls_back_to_balanced() {
        let mut p = Profiles { active: "balanced".into(), all: ["balanced", "power-saver"].map(String::from).to_vec() };
        assert_eq!(toggle_profile(&p, None), Some("power-saver"));
        p.active = "power-saver".into();
        assert_eq!(toggle_profile(&p, Some("performance")), Some("balanced"));
        p.all.push("performance".into());
        assert_eq!(toggle_profile(&p, Some("performance")), Some("performance"));
        assert_eq!(toggle_profile(&p, Some("power-saver")), Some("balanced"));
        p.active = "balanced".into();
        p.all.retain(|id| id != "power-saver");
        assert_eq!(toggle_profile(&p, None), None);
    }
}

#[cfg(test)]
mod indicator_tests {
    use super::*;
    use crate::icon::BatteryMode;

    #[test]
    fn indicator_shows_only_supported_power_profiles() {
        let p = |active: &str, all: &[&str]| Profiles { active: active.into(), all: all.iter().map(|s| s.to_string()).collect() };
        assert_eq!(indicator_mode(&p("balanced", &["balanced", "power-saver"])), Some(BatteryMode::Normal));
        assert_eq!(indicator_mode(&p("power-saver", &["balanced", "power-saver"])), Some(BatteryMode::Economy));
        assert_eq!(indicator_mode(&p("performance", &["balanced", "performance"])), Some(BatteryMode::Performance));
        assert_eq!(indicator_mode(&p("performance", &["balanced", "power-saver"])), None);
        assert_eq!(indicator_mode(&p("custom", &["custom"])), None);
    }
}
