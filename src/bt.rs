//! Bluetooth pelo BlueZ.

use crate::bus::{self, Props, PropsExt};
use crate::i18n::tr;
use gtk::gio;
use gtk::glib::{self, prelude::*};
use std::cell::RefCell;
use std::collections::HashMap;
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
