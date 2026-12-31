//! Guarda segredos no chaveiro da sessão (Secret Service, o mesmo dos navegadores). Nada vai para arquivo.
//!
//! Tudo aqui espera resposta: chame fora da linha principal.

use gtk::gio;
use gtk::glib::{self, Variant, prelude::*, variant::ObjectPath};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

const NAME: &str = "org.freedesktop.secrets";
const ROOT: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
/// Quanto esperar a pessoa abrir o chaveiro com a senha.
const PATIENCE: Duration = Duration::from_secs(90);

#[derive(Debug, PartialEq)]
pub enum Problem {
    /// Nenhum programa de chaveiro responde nesta sessão.
    Missing,
    /// Está trancado e ninguém o abriu.
    Locked,
    Other,
}

struct Ring {
    bus: gio::DBusConnection,
    session: ObjectPath,
}

fn attributes(name: &str) -> HashMap<String, String> {
    HashMap::from([("programa".into(), "wind".into()), ("segredo".into(), name.into())])
}

impl Ring {
    fn open() -> Result<Self, Problem> {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).map_err(|_| Problem::Missing)?;
        // O texto passa só pelo barramento da própria sessão, que outros usuários não leem.
        let args = Variant::tuple_from_iter(["plain".to_variant(), Variant::from_variant(&"".to_variant())]);
        let r = call(&bus, ROOT, SERVICE, "OpenSession", &args).map_err(|_| Problem::Missing)?;
        let session = r.child_value(1).get().ok_or(Problem::Other)?;
        Ok(Ring { bus, session })
    }

    fn call(&self, path: &str, iface: &str, method: &str, args: &Variant) -> Result<Variant, Problem> {
        call(&self.bus, path, iface, method, args).map_err(|e| {
            eprintln!("wind-shell: chaveiro, {method}: {}", crate::bus::explain(&e));
            Problem::Other
        })
    }

    /// Abre a janela do chaveiro que pede a senha e espera a pessoa responder.
    fn prompt(&self, prompt: &ObjectPath) -> Result<(), Problem> {
        const PROMPT: &str = "org.freedesktop.Secret.Prompt";
        if prompt.as_str() == "/" {
            return Ok(());
        }
        // O aviso de que ela respondeu chega por sinal, então esta linha de trabalho precisa do próprio laço.
        let context = glib::MainContext::new();
        let answer = context.with_thread_default(|| {
            let wait = glib::MainLoop::new(Some(&context), false);
            let dismissed = Rc::new(Cell::new(true));
            let (w, d) = (wait.clone(), dismissed.clone());
            let _watch = self.bus.subscribe_to_signal(
                Some(NAME),
                Some(PROMPT),
                Some("Completed"),
                Some(prompt.as_str()),
                None,
                gio::DBusSignalFlags::NONE,
                move |s| {
                    d.set(s.parameters.child_value(0).get().unwrap_or(true));
                    w.quit();
                },
            );
            self.call(prompt.as_str(), PROMPT, "Prompt", &("",).to_variant())?;
            let w = wait.clone();
            let limit = glib::timeout_source_new(PATIENCE, None, glib::Priority::DEFAULT, move || {
                w.quit();
                glib::ControlFlow::Break
            });
            limit.attach(Some(&context));
            wait.run();
            limit.destroy();
            Ok(dismissed.get())
        });
        match answer {
            Ok(Ok(false)) => Ok(()),
            Ok(Err(p)) => Err(p),
            _ => Err(Problem::Locked),
        }
    }

    fn locked(&self, object: &str, iface: &str) -> bool {
        let args = (iface, "Locked").to_variant();
        let r = call(&self.bus, object, "org.freedesktop.DBus.Properties", "Get", &args);
        r.ok().and_then(|v| v.child_value(0).as_variant()?.get()).unwrap_or(true)
    }

    fn unlock(&self, object: &ObjectPath, iface: &str) -> Result<(), Problem> {
        if !self.locked(object.as_str(), iface) {
            return Ok(());
        }
        let r = self.call(ROOT, SERVICE, "Unlock", &(vec![object.clone()],).to_variant())?;
        let prompt: ObjectPath = r.child_value(1).get().ok_or(Problem::Other)?;
        self.prompt(&prompt)
    }

    fn find(&self, name: &str) -> Result<(Vec<ObjectPath>, Vec<ObjectPath>), Problem> {
        self.call(ROOT, SERVICE, "SearchItems", &(attributes(name),).to_variant())?.get().ok_or(Problem::Other)
    }

    fn default(&self) -> Option<ObjectPath> {
        let r = self.call(ROOT, SERVICE, "ReadAlias", &("default",).to_variant()).ok()?;
        r.child_value(0).get::<ObjectPath>().filter(|p| p.as_str() != "/")
    }

    /// O chaveiro principal; se nunca existiu, o próprio serviço ajuda a pessoa a criar.
    fn collection(&self) -> Result<ObjectPath, Problem> {
        if let Some(c) = self.default() {
            return Ok(c);
        }
        let props = HashMap::from([("org.freedesktop.Secret.Collection.Label".to_string(), "Login".to_variant())]);
        let r = self.call(ROOT, SERVICE, "CreateCollection", &(props, "default").to_variant())?;
        let prompt: ObjectPath = r.child_value(1).get().ok_or(Problem::Other)?;
        self.prompt(&prompt)?;
        self.default().ok_or(Problem::Locked)
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        // A conexão D-Bus é compartilhada entre chamadas: perder Ring não fecha a sessão do Secret Service.
        let _ = self.bus.call_sync(
            Some(NAME), self.session.as_str(), "org.freedesktop.Secret.Session", "Close", None, None,
            gio::DBusCallFlags::NO_AUTO_START, 1000, gio::Cancellable::NONE,
        );
    }
}

fn call(bus: &gio::DBusConnection, path: &str, iface: &str, method: &str, args: &Variant) -> Result<Variant, glib::Error> {
    bus.call_sync(Some(NAME), path, iface, method, Some(args), None, gio::DBusCallFlags::NONE, 25_000, gio::Cancellable::NONE)
}

/// Lê sem perguntar nada: com o chaveiro trancado, devolve `Locked`.
pub fn read(name: &str) -> Result<Option<String>, Problem> {
    let ring = Ring::open()?;
    let (open, locked) = ring.find(name)?;
    let Some(item) = open.into_iter().next() else {
        return if locked.is_empty() { Ok(None) } else { Err(Problem::Locked) };
    };
    let r = ring.call(item.as_str(), ITEM, "GetSecret", &(ring.session.clone(),).to_variant())?;
    let bytes: Vec<u8> = r.child_value(0).child_value(2).get().ok_or(Problem::Other)?;
    Ok(String::from_utf8(bytes).ok().filter(|s| !s.is_empty()))
}

/// Guarda ou troca. Se o chaveiro estiver trancado, a janela dele pede a senha.
pub fn write(name: &str, label: &str, secret: &str) -> Result<(), Problem> {
    let ring = Ring::open()?;
    let into = ring.collection()?;
    ring.unlock(&into, COLLECTION)?;
    let props = HashMap::from([
        ("org.freedesktop.Secret.Item.Label".to_string(), label.to_variant()),
        ("org.freedesktop.Secret.Item.Attributes".to_string(), attributes(name).to_variant()),
    ]);
    let value = (ring.session.clone(), Vec::<u8>::new(), secret.as_bytes().to_vec(), "text/plain".to_string());
    let r = ring.call(into.as_str(), COLLECTION, "CreateItem", &(props, value, true).to_variant())?;
    let prompt: ObjectPath = r.child_value(1).get().ok_or(Problem::Other)?;
    ring.prompt(&prompt)?;
    // Confere: guardar e não conseguir ler depois seria pior que avisar agora.
    if read(name)?.as_deref() == Some(secret) { Ok(()) } else { Err(Problem::Other) }
}

pub fn remove(name: &str) -> Result<(), Problem> {
    let ring = Ring::open()?;
    let (open, locked) = ring.find(name)?;
    for item in locked.iter() {
        ring.unlock(item, ITEM)?;
    }
    for item in open.iter().chain(&locked) {
        let r = ring.call(item.as_str(), ITEM, "Delete", &().to_variant())?;
        let prompt: ObjectPath = r.child_value(0).get().ok_or(Problem::Other)?;
        ring.prompt(&prompt)?;
    }
    Ok(())
}
