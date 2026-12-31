//! Bluetooth pelo BlueZ.

use crate::bus::{self, Props, PropsExt};
use crate::i18n::tr;
use gtk::gio;
use gtk::glib::{self, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::rc::Rc;

const BLUEZ: &str = "org.bluez";

#[derive(Clone, Default, Debug)]
pub struct Status {
    pub adapter: Option<String>,
    pub on: bool,
    pub devices: Vec<Device>,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub connected: bool,
    pub battery: Option<u32>,
    pub paired: bool,
    kind: String,
    /// Força do sinal, só para os que estão por perto.
    signal: i16,
}

impl Device {
    pub fn icon(&self) -> &'static str {
        match self.kind.as_str() {
            "audio-card" => "volume",
            k if k.starts_with("audio") => "headset",
            "input-gaming" => "gamepad",
            "input-keyboard" => "keyboard",
            "input-mouse" | "input-tablet" => "mouse",
            "phone" => "phone",
            _ => "bluetooth",
        }
    }
}

pub async fn status(c: &gio::DBusConnection) -> Status {
    let mut s = Status::default();
    let Ok(v) = bus::call(c, &bus::object(BLUEZ, "/"), "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None).await else {
        return s;
    };
    for entry in v.child_value(0).iter() {
        let path = entry.child_value(0).str().unwrap_or_default().to_string();
        let Some(ifaces) = entry.child_value(1).get::<HashMap<String, Props>>() else { continue };
        if let Some(a) = ifaces.get("org.bluez.Adapter1")
            && s.adapter.is_none()
        {
            s.on = a.flag("Powered");
            s.adapter = Some(path.clone());
        }
        if let Some(d) = ifaces.get("org.bluez.Device1")
            // Quem não diz o nome é quase sempre um sensor ou um rastreador do vizinho.
            && (d.flag("Paired") || !d.text("Name").is_empty())
        {
            s.devices.push(Device {
                name: Some(d.text("Alias")).filter(|n| !n.is_empty()).unwrap_or_else(|| d.text("Name")),
                paired: d.flag("Paired"),
                kind: d.text("Icon"),
                signal: d.get("RSSI").and_then(|v| v.get()).unwrap_or(-128),
                connected: d.flag("Connected"),
                battery: ifaces.get("org.bluez.Battery1").map(|b| b.uint("Percentage")),
                path,
            });
        }
    }
    s.devices.sort_by_key(|d| (!d.paired, !d.connected, if d.paired { 0 } else { -d.signal / 10 }, d.name.to_lowercase()));
    s
}

/// Mudanças em aparelhos já conhecidos e aparelhos novos por perto.
pub fn watch(c: &gio::DBusConnection, f: impl Fn() + Clone + 'static) -> [bus::Watch; 4] {
    let objects = |signal: &str, f: Box<dyn Fn()>| {
        let iface = Some("org.freedesktop.DBus.ObjectManager");
        c.subscribe_to_signal(Some(BLUEZ), iface, Some(signal), None, None, gio::DBusSignalFlags::NONE, move |_| f())
    };
    [
        bus::watch(c, BLUEZ, None, None, f.clone()),
        objects("InterfacesAdded", Box::new(f.clone())),
        objects("InterfacesRemoved", Box::new(f.clone())),
        // Com o primeiro adaptador ligado, o serviço de Bluetooth começa só agora.
        bus::watch_owner(c, BLUEZ, move |_| f()),
    ]
}

// O Powered do BlueZ é volátil: cai para false quando o serviço reinicia ou o adaptador sai.
// O rfkill do kernel é outro estado: nunca o desbloqueamos por conta própria.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Radio {
    path: String,
    id: String,
    on: bool,
    blocked: bool,
    changing: bool,
}

fn address(name: &str) -> Option<String> {
    let parts: Vec<_> = name.split(':').collect();
    (parts.len() == 6 && parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit())))
        .then(|| parts.join("-").to_ascii_uppercase())
        .filter(|s| s != "00-00-00-00-00-00")
}

fn rfkill_blocked(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    if !name.starts_with("hci") {
        return true;
    }
    // O próprio BlueZ correlaciona os mesmos nomes (hci0, hci1...) no rfkill.
    let all = std::fs::read_dir("/sys/class/rfkill").into_iter().flatten().flatten();
    for d in all {
        let d = d.path();
        let read = |k: &str| std::fs::read_to_string(d.join(k)).ok().map(|s| s.trim().to_string());
        if read("type").as_deref() == Some("bluetooth") && read("name").as_deref() == Some(name) {
            if read("hard").as_deref() != Some("0") || read("soft").as_deref() != Some("0") {
                return true;
            }
        }
    }
    false
}

fn radio(path: String, a: &Props) -> Option<Radio> {
    let id = address(&a.text("Address"))?;
    let on = a.get("Powered")?.get::<bool>()?;
    let state = a.text("PowerState");
    let blocked = state == "off-blocked" || rfkill_blocked(&path);
    let changing = matches!(state.as_str(), "off-enabling" | "on-disabling");
    Some(Radio { path, id, on, blocked, changing })
}

async fn radios(c: &gio::DBusConnection) -> Option<Vec<Radio>> {
    let v = bus::call(c, &bus::object(BLUEZ, "/"), "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None).await.ok()?;
    Some(v.child_value(0).iter().filter_map(|entry| {
        let path = entry.child_value(0).str()?.to_string();
        let ifaces = entry.child_value(1).get::<HashMap<String, Props>>()?;
        radio(path, ifaces.get("org.bluez.Adapter1")?)
    }).collect())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    boot: String,
    on: bool,
}

fn boot_id() -> Option<String> {
    let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?.trim().to_string();
    (id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')).then_some(id)
}

impl Choice {
    fn read(text: &str) -> Option<Self> {
        let (boot, on) = text.trim().split_once(' ')?;
        if boot.len() != 36 || !boot.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return None;
        }
        Some(Choice { boot: boot.into(), on: on.parse().ok()? })
    }
}

fn state_dir() -> PathBuf {
    glib::user_data_dir().join("wind/bluetooth")
}

fn previous(id: &str) -> Option<Choice> {
    Choice::read(&std::fs::read_to_string(state_dir().join(id)).ok()?)
}

fn remember(id: &str, boot: &str, on: bool) {
    let choice = Choice { boot: boot.into(), on };
    if previous(id).as_ref() == Some(&choice) {
        return;
    }
    let dir = state_dir();
    let temporary = dir.join(format!(".{}", glib::uuid_string_random()));
    let write = || -> std::io::Result<()> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
        writeln!(f, "{} {}", choice.boot, choice.on)?;
        std::fs::rename(&temporary, dir.join(id))
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&temporary);
        eprintln!("wind-shell: memória do Bluetooth: {e}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum First {
    Keep,
    Save(bool),
    Restore,
}

/// No primeiro encontro respeita o que já está ligado ou bloqueado e a escolha mais nova da máquina.
/// Só a escolha registrada de ligar pode ser restaurada, uma vez por partida ou novo aparecimento físico.
fn first(r: &Radio, saved: Option<&Choice>, boot: &str, replugged: bool, newer: bool) -> First {
    if r.changing {
        return First::Keep;
    }
    let Some(saved) = saved else { return First::Keep };
    if r.on || r.blocked || newer {
        return First::Save(r.on && !r.blocked);
    }
    if saved.on && (saved.boot != boot || replugged) {
        First::Restore
    } else {
        First::Save(false)
    }
}

struct Remember {
    boot: String,
    current: RefCell<HashMap<String, Radio>>,
    encountered: RefCell<HashSet<String>>,
    newer_paths: RefCell<HashSet<String>>,
    revisions: RefCell<HashMap<String, u32>>,
    owner_round: Cell<u32>,
    round: Cell<u32>,
}

impl Remember {
    fn refresh(self: &Rc<Self>, c: &gio::DBusConnection) {
        let round = self.round.get().wrapping_add(1);
        self.round.set(round);
        let (me, c) = (self.clone(), c.clone());
        glib::spawn_future_local(async move {
            let Some(all) = radios(&c).await else { return };
            if me.round.get() != round {
                return;
            }
            let now: HashMap<_, _> = all.into_iter().map(|r| (r.id.clone(), r)).collect();
            let old = me.current.replace(now.clone());
            let mut restore = Vec::new();
            for (id, r) in now {
                let newer = me.newer_paths.borrow_mut().remove(&r.path);
                let old = old.get(&id).filter(|o| o.path == r.path);
                if old.is_some() {
                    // Um aviso real de mudança, inclusive feito por outro aplicativo ou pelo rádio físico.
                    if !r.changing && (newer || old.is_some_and(|o| o.on != r.on || o.blocked != r.blocked || o.changing)) {
                        remember(&id, &me.boot, r.on && !r.blocked);
                    }
                    continue;
                }
                let replugged = !me.encountered.borrow_mut().insert(id.clone());
                match first(&r, previous(&id).as_ref(), &me.boot, replugged, newer) {
                    First::Keep => {
                        if newer && !r.changing {
                            remember(&id, &me.boot, r.on && !r.blocked);
                        }
                    }
                    First::Save(on) => remember(&id, &me.boot, on),
                    First::Restore => {
                        // Marca a tentativa antes de pedir, para uma interface reiniciada não repeti-la.
                        remember(&id, &me.boot, true);
                        let revision = me.revisions.borrow().get(&r.path).copied().unwrap_or(0);
                        restore.push((r, revision));
                    }
                }
            }
            if restore.is_empty() {
                return;
            }
            // Não toca o rádio de outra sessão. A chamada continua sem privilégios e sem ligar o BlueZ.
            let owner = me.owner_round.get();
            let Some(session) = crate::power::session(&c).await else { return };
            let Some(props) = bus::props(&c, &session, "org.freedesktop.login1.Session").await else { return };
            if !props.flag("Active") || props.flag("Remote") || me.owner_round.get() != owner {
                return;
            }
            for (r, revision) in restore {
                let o = bus::object(BLUEZ, &r.path);
                let Some(p) = bus::props(&c, &o, "org.bluez.Adapter1").await else { continue };
                // Um aviso de hardware ou outra pessoa mexendo no rádio torna a resposta velha.
                if me.owner_round.get() != owner {
                    return;
                }
                if me.revisions.borrow().get(&r.path).copied().unwrap_or(0) != revision {
                    continue;
                }
                let Some(actual) = radio(r.path.clone(), &p).filter(|a| a.id == r.id) else { continue };
                if actual.on || actual.blocked || actual.changing {
                    if !actual.changing {
                        remember(&r.id, &me.boot, actual.on && !actual.blocked);
                    }
                    continue;
                }
                if let Err(e) = set_power(&c, &r.path, true).await {
                    eprintln!("wind-shell: Bluetooth: {}", explain(&e));
                }
            }
        });
    }
}

/// Quatro assinaturas de eventos do adaptador, sem procurar aparelhos ou acordar o serviço.
pub fn remember_power(c: &gio::DBusConnection) -> Vec<bus::Watch> {
    if std::env::var_os("WIND_NESTED").is_some() {
        return Vec::new(); // uma prévia não controla o computador onde ela está rodando
    }
    let Some(boot) = boot_id() else { return Vec::new() };
    let me = Rc::new(Remember {
        boot, current: RefCell::default(), encountered: RefCell::default(), newer_paths: RefCell::default(),
        revisions: RefCell::default(), owner_round: Cell::default(), round: Cell::default(),
    });
    let (m, bus) = (me.clone(), c.clone());
    let properties = c.subscribe_to_signal(
        Some(BLUEZ), Some("org.freedesktop.DBus.Properties"), Some("PropertiesChanged"), None, Some("org.bluez.Adapter1"),
        gio::DBusSignalFlags::NONE, move |s| {
            let changed = s.parameters.child_value(1).get::<Props>().unwrap_or_default();
            if let Some(on) = changed.get("Powered").and_then(|v| v.get::<bool>()) {
                m.newer_paths.borrow_mut().insert(s.object_path.to_string());
                // O aviso de Powered é a confirmação real do BlueZ. Guarde já: o cabo pode sair
                // antes de a próxima resposta a GetManagedObjects chegar.
                let id = m.current.borrow().values().find(|r| r.path == s.object_path).map(|r| r.id.clone());
                if let Some(id) = id {
                    remember(&id, &m.boot, on && !rfkill_blocked(s.object_path));
                }
            }
            if changed.contains_key("Powered") || changed.contains_key("PowerState") {
                {
                    let mut all = m.revisions.borrow_mut();
                    let revision = all.entry(s.object_path.to_string()).or_default();
                    *revision = revision.wrapping_add(1);
                }
                m.refresh(&bus);
            }
        },
    );
    let (m, bus) = (me.clone(), c.clone());
    let added = c.subscribe_to_signal(
        Some(BLUEZ), Some("org.freedesktop.DBus.ObjectManager"), Some("InterfacesAdded"), None, None,
        gio::DBusSignalFlags::NONE, move |s| {
            if s.parameters.child_value(1).get::<HashMap<String, Props>>().is_some_and(|i| i.contains_key("org.bluez.Adapter1")) {
                m.refresh(&bus);
            }
        },
    );
    let (m, bus) = (me.clone(), c.clone());
    let removed = c.subscribe_to_signal(
        Some(BLUEZ), Some("org.freedesktop.DBus.ObjectManager"), Some("InterfacesRemoved"), None, None,
        gio::DBusSignalFlags::NONE, move |s| {
            if s.parameters.child_value(1).get::<Vec<String>>().is_some_and(|i| i.iter().any(|i| i == "org.bluez.Adapter1")) {
                let path = s.parameters.child_value(0);
                if let Some(p) = path.str() {
                    let mut all = m.revisions.borrow_mut();
                    let revision = all.entry(p.into()).or_default();
                    *revision = revision.wrapping_add(1);
                    m.newer_paths.borrow_mut().remove(p);
                }
                m.current.borrow_mut().retain(|_, r| Some(r.path.as_str()) != path.str());
                m.refresh(&bus);
            }
        },
    );
    let (m, bus) = (me.clone(), c.clone());
    let owner = bus::watch_owner(c, BLUEZ, move |here| {
        m.round.set(m.round.get().wrapping_add(1));
        m.owner_round.set(m.owner_round.get().wrapping_add(1));
        m.current.borrow_mut().clear();
        m.revisions.borrow_mut().clear();
        m.newer_paths.borrow_mut().clear();
        if here {
            m.refresh(&bus);
        }
    });
    me.refresh(c);
    vec![properties, added, removed, owner]
}

pub async fn set_power(c: &gio::DBusConnection, adapter: &str, on: bool) -> Result<(), glib::Error> {
    bus::set(c, &bus::object(BLUEZ, adapter), "org.bluez.Adapter1", "Powered", on.to_variant()).await
}

pub async fn toggle_device(c: &gio::DBusConnection, d: &Device) -> Result<(), glib::Error> {
    let method = if d.connected { "Disconnect" } else { "Connect" };
    bus::call(c, &bus::object(BLUEZ, d.path.as_str()), "org.bluez.Device1", method, None).await.map(|_| ())
}

/// Procura aparelhos novos. Só roda com a página de Bluetooth aberta.
pub async fn discover(c: &gio::DBusConnection, adapter: &str, on: bool) {
    let method = if on { "StartDiscovery" } else { "StopDiscovery" };
    let _ = bus::call(c, &bus::object(BLUEZ, adapter), "org.bluez.Adapter1", method, None).await;
}

/// Pareia, confia (para reconectar sozinho) e conecta.
pub async fn pair(c: &gio::DBusConnection, d: &Device) -> Result<(), glib::Error> {
    let o = bus::object(BLUEZ, d.path.as_str());
    bus::call_slow(c, &o, "org.bluez.Device1", "Pair").await?;
    bus::set(c, &o, "org.bluez.Device1", "Trusted", true.to_variant()).await?;
    bus::call_slow(c, &o, "org.bluez.Device1", "Connect").await
}

pub fn cancel_pair(c: &gio::DBusConnection, d: &Device) {
    let (c, o) = (c.clone(), bus::object(BLUEZ, d.path.as_str()));
    glib::spawn_future_local(async move { drop(bus::call(&c, &o, "org.bluez.Device1", "CancelPairing", None).await) });
}

/// Desfaz o pareamento.
pub async fn forget(c: &gio::DBusConnection, adapter: &str, d: &Device) -> Result<(), glib::Error> {
    let args =
        (glib::variant::ObjectPath::try_from(d.path.clone()).map_err(|e| glib::Error::new(gio::IOErrorEnum::Failed, &e.to_string()))?,);
    bus::call(c, &bus::object(BLUEZ, adapter), "org.bluez.Adapter1", "RemoveDevice", Some(&args.to_variant())).await.map(|_| ())
}

pub fn explain(e: &glib::Error) -> String {
    let name = gio::DBusError::remote_error(e).map(|n| n.to_string()).unwrap_or_default();
    match name.rsplit('.').next().unwrap_or_default() {
        "AuthenticationFailed" | "AuthenticationRejected" => tr("O código não foi aceito.").into(),
        "AuthenticationCanceled" => tr("O pareamento foi cancelado.").into(),
        "AuthenticationTimeout" => tr("O aparelho demorou para responder. Coloque-o no modo de parear e tente de novo.").into(),
        "ConnectionAttemptFailed" | "Failed" | "NotAvailable" => tr("O aparelho não respondeu. Veja se está ligado e por perto.").into(),
        _ => tf!("Não deu certo: {}", bus::explain(e)),
    }
}

// Perguntas durante o pareamento (código para conferir ou digitar).

const AGENT: &str = "/io/github/elias001011/Wind/Bluetooth";
const REJECTED: &str = "org.bluez.Error.Rejected";
const XML: &str = r#"<node><interface name="org.bluez.Agent1">
<method name="Release"/><method name="Cancel"/>
<method name="RequestPinCode"><arg type="o" direction="in"/><arg type="s" direction="out"/></method>
<method name="DisplayPinCode"><arg type="o" direction="in"/><arg type="s" direction="in"/></method>
<method name="RequestPasskey"><arg type="o" direction="in"/><arg type="u" direction="out"/></method>
<method name="DisplayPasskey"><arg type="o" direction="in"/><arg type="u" direction="in"/><arg type="q" direction="in"/></method>
<method name="RequestConfirmation"><arg type="o" direction="in"/><arg type="u" direction="in"/></method>
<method name="RequestAuthorization"><arg type="o" direction="in"/></method>
<method name="AuthorizeService"><arg type="o" direction="in"/><arg type="s" direction="in"/></method>
</interface></node>"#;

pub enum Question {
    /// O código é igual ao que aparece no aparelho?
    Same(String),
    /// Digite este código no aparelho.
    Type(String),
    /// Digite aqui o código do aparelho.
    Code { digits: bool },
    /// O aparelho desistiu ou já terminou.
    Over,
}

pub type Target = Rc<RefCell<Option<String>>>;

/// Resposta da pessoa. `None` recusa.
pub type Reply = Box<dyn FnOnce(Option<String>)>;

/// Fica à disposição do BlueZ enquanto o valor devolvido existir.
pub struct Agent {
    conn: gio::DBusConnection,
    id: Option<gio::RegistrationId>,
}

impl Drop for Agent {
    fn drop(&mut self) {
        let args = (glib::variant::ObjectPath::try_from(AGENT.to_string()).unwrap(),).to_variant();
        let flags = gio::DBusCallFlags::NO_AUTO_START;
        let iface = "org.bluez.AgentManager1";
        self.conn.call(Some(BLUEZ), "/org/bluez", iface, "UnregisterAgent", Some(&args), None, flags, 3000, gio::Cancellable::NONE, |_| {});
        if let Some(id) = self.id.take() {
            let _ = self.conn.unregister_object(id);
        }
    }
}

/// `target` é o aparelho que a pessoa mandou parear; pedidos de qualquer outro são recusados.
pub async fn agent(c: &gio::DBusConnection, target: Target, ask: impl Fn(Question, Reply) + 'static) -> Option<Agent> {
    let owner = {
        let bus = bus::object("org.freedesktop.DBus", "/org/freedesktop/DBus");
        let v = bus::call(c, &bus, "org.freedesktop.DBus", "GetNameOwner", Some(&(BLUEZ,).to_variant())).await.ok()?;
        v.child_value(0).get::<String>()?
    };
    let id = c
        .register_object(AGENT, &bus::interface(XML))
        .method_call(move |_, sender, _, _, method, args, call| {
            if sender != Some(owner.as_str()) {
                return bus::refuse(call, REJECTED, "só o BlueZ pode perguntar");
            }
            if !matches!(method, "Release" | "Cancel") && target.borrow().as_deref() != args.child_value(0).str() {
                return bus::refuse(call, REJECTED, "aparelho não esperado");
            }
            let number = || format!("{:06}", args.child_value(1).get::<u32>().unwrap_or(0));
            match method {
                "RequestConfirmation" => ask(
                    Question::Same(number()),
                    Box::new(move |r| match r {
                        Some(_) => call.return_value(None),
                        None => bus::refuse(call, REJECTED, "recusado"),
                    }),
                ),
                "DisplayPasskey" | "DisplayPinCode" => {
                    let text = args.child_value(1).str().map(str::to_string).unwrap_or_else(number);
                    ask(Question::Type(text), Box::new(|_| {}));
                    call.return_value(None);
                }
                "RequestPinCode" => ask(
                    Question::Code { digits: false },
                    Box::new(move |r| match r.filter(|t| (1..=16).contains(&t.len())) {
                        Some(t) => call.return_value(Some(&(t,).to_variant())),
                        None => bus::refuse(call, REJECTED, "recusado"),
                    }),
                ),
                "RequestPasskey" => ask(
                    Question::Code { digits: true },
                    Box::new(move |r| match r.and_then(|t| t.trim().parse::<u32>().ok()).filter(|n| *n < 1_000_000) {
                        Some(n) => call.return_value(Some(&(n,).to_variant())),
                        None => bus::refuse(call, REJECTED, "recusado"),
                    }),
                ),
                // O próprio aparelho escolhido, sem código para conferir ou pedindo para usar um serviço.
                "RequestAuthorization" | "AuthorizeService" => call.return_value(None),
                _ => {
                    ask(Question::Over, Box::new(|_| {}));
                    call.return_value(None);
                }
            }
        })
        .build()
        .ok()?;
    let me = Agent { conn: c.clone(), id: Some(id) };
    let manager = bus::object(BLUEZ, "/org/bluez");
    let path = glib::variant::ObjectPath::try_from(AGENT.to_string()).ok()?;
    let args = (path.clone(), "KeyboardDisplay").to_variant();
    bus::call(c, &manager, "org.bluez.AgentManager1", "RegisterAgent", Some(&args)).await.ok()?;
    let _ = bus::call(c, &manager, "org.bluez.AgentManager1", "RequestDefaultAgent", Some(&(path,).to_variant())).await;
    Some(me)
}

#[cfg(test)]
mod remember_tests {
    use super::*;
    const LAST: &str = "01234567-0123-0123-0123-0123456789ab";
    const BOOT: &str = "11234567-0123-0123-0123-0123456789ab";

    fn adapter(on: bool, blocked: bool) -> Radio {
        Radio { path: "/org/bluez/hci0".into(), id: "A1-B2-C3-D4-E5-F6".into(), on, blocked, changing: false }
    }

    #[test]
    fn only_known_previous_intent_can_restore_a_radio() {
        let on = Choice { boot: LAST.into(), on: true };
        let off = Choice { boot: LAST.into(), on: false };
        assert_eq!(first(&adapter(false, false), None, BOOT, false, false), First::Keep);
        assert_eq!(first(&adapter(false, false), Some(&on), BOOT, false, false), First::Restore);
        assert_eq!(first(&adapter(false, false), Some(&off), BOOT, false, false), First::Save(false));
        assert_eq!(first(&adapter(false, true), Some(&on), BOOT, false, false), First::Save(false));
        assert_eq!(first(&adapter(false, false), Some(&on), BOOT, false, true), First::Save(false));
        assert_eq!(first(&adapter(true, false), Some(&off), BOOT, false, false), First::Save(true));
        assert_eq!(first(&adapter(false, false), Some(&on), LAST, false, false), First::Save(false));
        assert_eq!(first(&adapter(false, false), Some(&on), LAST, true, false), First::Restore);
    }

    #[test]
    fn radio_identity_and_state_are_not_kernel_indices() {
        assert_eq!(address("a1:b2:c3:d4:e5:f6").as_deref(), Some("A1-B2-C3-D4-E5-F6"));
        assert!(address("../../hci0").is_none());
        assert!(address("00:00:00:00:00:00").is_none());
        assert_eq!(Choice::read(&format!("{LAST} true")), Some(Choice { boot: LAST.into(), on: true }));
        assert!(Choice::read("garbage true").is_none());
    }
}
