//! Pendrives, cartões e discos externos, pelo UDisks2. Nada é aberto sozinho: a Wind avisa e espera.

use crate::bus::{self, Props, PropsExt, Watch};
use crate::i18n::tr;
use crate::notices::Notices;
use crate::{apps, space};
use gtk::glib::{self, Variant};
use gtk::prelude::*;
use gtk::{gio, glib::variant::ObjectPath};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

const UDISKS: &str = "org.freedesktop.UDisks2";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";

type Objects = HashMap<String, HashMap<String, Props>>;

#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    path: String,
    pub name: String,
    pub size: u64,
    /// Pasta onde está aberto.
    pub at: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Drive {
    path: String,
    /// "Pendrive", "Cartão de memória", "Disco externo" ou "CD ou DVD".
    pub kind: &'static str,
    pub parts: Vec<Part>,
    can_eject: bool,
    can_power_off: bool,
    /// O último pedido para ejetar falhou porque alguém ainda usa os arquivos.
    pub stuck: bool,
}

fn bytes(v: Option<&Variant>) -> String {
    let b = v.and_then(|v| v.get::<Vec<u8>>()).unwrap_or_default();
    String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or_default()).into_owned()
}

fn wide(p: &Props, k: &str) -> u64 {
    p.get(k).and_then(|v| v.get()).unwrap_or(0)
}

fn kind(drive: &Props) -> &'static str {
    let media = drive.text("Media");
    let spins = drive.get("RotationRate").and_then(|v| v.get::<i32>()).unwrap_or(0) > 0;
    match () {
        _ if drive.flag("Optical") || media.starts_with("optical") => "CD ou DVD",
        _ if media.starts_with("flash") => tr("Cartão de memória"),
        _ if drive.flag("Removable") && !spins => tr("Pendrive"),
        _ => tr("Disco externo"),
    }
}

/// Junta as partições por aparelho e deixa de fora os discos do sistema.
fn read(objects: &Objects) -> Vec<Drive> {
    let mut found: Vec<Drive> = Vec::new();
    let mut paths: Vec<&String> = objects.keys().collect();
    paths.sort();
    for path in paths {
        let ifaces = &objects[path];
        let (Some(fs), Some(block)) = (ifaces.get(FILESYSTEM), ifaces.get(BLOCK)) else { continue };
        if block.flag("HintSystem") || block.flag("HintIgnore") {
            continue;
        }
        let id = block.text("Drive");
        let Some(drive) = objects.get(&id).and_then(|o| o.get(DRIVE)) else { continue };
        let outside = drive.flag("Removable") || drive.flag("MediaRemovable") || drive.text("ConnectionBus") == "usb";
        if !outside {
            continue;
        }
        let model = format!("{} {}", drive.text("Vendor").trim(), drive.text("Model").trim());
        let name = [block.text("HintName"), block.text("IdLabel"), model.trim().to_string(), kind(drive).to_string()];
        let points = fs.get("MountPoints").map(|v| v.iter().map(|p| bytes(Some(&p))).collect::<Vec<_>>()).unwrap_or_default();
        let part = Part {
            path: path.clone(),
            name: name.into_iter().find(|n| !n.is_empty()).unwrap_or_default(),
            size: wide(block, "Size"),
            at: points.into_iter().find(|p| !p.is_empty()),
        };
        match found.iter_mut().find(|d| d.path == id) {
            Some(d) => d.parts.push(part),
            None => found.push(Drive {
                path: id,
                kind: kind(drive),
                parts: vec![part],
                can_eject: drive.flag("Ejectable"),
                can_power_off: drive.flag("CanPowerOff"),
                stuck: false,
            }),
        }
    }
    found
}

async fn call(c: &gio::DBusConnection, path: &str, iface: &str, method: &str) -> Result<Variant, glib::Error> {
    let args = (HashMap::<String, Variant>::new(),).to_variant();
    // Tirar um pendrive cheio de gravações pendentes pode levar minutos.
    c.call_future(Some(UDISKS), path, iface, method, Some(&args), None, gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION, 600_000).await
}

async fn objects(c: &gio::DBusConnection) -> Option<Objects> {
    let o = bus::object(UDISKS, "/org/freedesktop/UDisks2");
    let v = bus::call(c, &o, "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None).await.ok()?;
    let all = v.child_value(0);
    Some(
        all.iter()
            .filter_map(|e| {
                Some((e.child_value(0).get::<ObjectPath>()?.as_str().to_string(), e.child_value(1).get::<HashMap<String, Props>>()?))
            })
            .collect(),
    )
}

type OnChange = Box<dyn Fn(&[Drive])>;

pub struct Drives {
    notices: Rc<Notices>,
    bus: RefCell<Option<gio::DBusConnection>>,
    list: RefCell<Vec<Drive>>,
    on_change: RefCell<Option<OnChange>>,
    waiting: Cell<bool>,
    /// Aparelhos sendo retirados agora, para não pedir duas vezes.
    leaving: RefCell<Vec<String>>,
    watches: RefCell<Vec<Watch>>,
    /// Aviso atual de cada aparelho: o novo toma o lugar do velho.
    told: RefCell<HashMap<String, u32>>,
}

impl Drives {
    pub fn new(notices: Rc<Notices>) -> Rc<Self> {
        let me = Rc::new(Drives {
            notices,
            bus: RefCell::default(),
            list: RefCell::default(),
            on_change: RefCell::default(),
            waiting: Cell::default(),
            leaving: RefCell::default(),
            watches: RefCell::default(),
            told: RefCell::default(),
        });
        let start = me.clone();
        glib::spawn_future_local(async move { start.watch().await });
        me
    }

    pub fn on_change(&self, f: impl Fn(&[Drive]) + 'static) {
        f(&self.list.borrow());
        *self.on_change.borrow_mut() = Some(Box::new(f));
    }

    async fn watch(self: Rc<Self>) {
        let Some(c) = bus::system().await else { return };
        *self.bus.borrow_mut() = Some(c.clone());
        let subscribe = |iface: &str, signal: &str, arg0: Option<&str>, path: Option<&str>| {
            let weak = Rc::downgrade(&self);
            c.subscribe_to_signal(Some(UDISKS), Some(iface), Some(signal), path, arg0, gio::DBusSignalFlags::NONE, move |_| {
                if let Some(me) = weak.upgrade() {
                    me.changed();
                }
            })
        };
        let (manager, root) = ("org.freedesktop.DBus.ObjectManager", Some("/org/freedesktop/UDisks2"));
        *self.watches.borrow_mut() = vec![
            subscribe(manager, "InterfacesAdded", None, root),
            subscribe(manager, "InterfacesRemoved", None, root),
            // Alguém abriu ou fechou o pendrive por outro aplicativo.
            subscribe("org.freedesktop.DBus.Properties", "PropertiesChanged", Some(FILESYSTEM), None),
        ];
        // O que já estava ligado antes de entrar não é novidade.
        self.refresh(false).await;
    }

    /// Um pendrive aparece aos poucos (aparelho, partições, arquivos): espera assentar.
    fn changed(self: &Rc<Self>) {
        if self.waiting.replace(true) {
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(500)).await;
            me.waiting.set(false);
            me.refresh(true).await;
        });
    }

    async fn refresh(self: &Rc<Self>, tell: bool) {
        let Some(c) = self.bus.borrow().clone() else { return };
        let now = objects(&c).await.map(|o| read(&o)).unwrap_or_default();
        let before = self.list.replace(now.clone());
        if before == now {
            return;
        }
        for gone in before.iter().filter(|b| !now.iter().any(|d| d.path == b.path)) {
            // Quem saiu pelo botão deixa na lista só o "pode ser retirado".
            let id = self.told.borrow_mut().remove(&gone.path);
            id.into_iter().for_each(|id| self.notices.withdraw(id));
        }
        if tell {
            for d in now.iter().filter(|d| !before.iter().any(|b| b.path == d.path)) {
                self.arrived(d);
            }
        }
        self.show();
    }

    fn show(&self) {
        if let Some(f) = &*self.on_change.borrow() {
            f(&self.list.borrow());
        }
    }

    fn tell(self: &Rc<Self>, drive: &str, title: &str, body: &str, actions: &[(&str, &str)], f: impl Fn(&str) + 'static) {
        let id = self.notices.ask("usb", title, body, actions, f);
        let old = self.told.borrow_mut().insert(drive.into(), id);
        old.into_iter().for_each(|id| self.notices.withdraw(id));
    }

    fn arrived(self: &Rc<Self>, d: &Drive) {
        let Some(main) = d.parts.iter().max_by_key(|p| p.size) else { return };
        let title = if main.name == d.kind { tf!("{} conectado", d.kind) } else { tf!("{} conectado: {}", d.kind, main.name) };
        let (weak, drive, part) = (Rc::downgrade(self), d.path.clone(), main.path.clone());
        self.tell(&d.path, &title, &space::size(main.size), &[("abrir", tr("Abrir")), ("ejetar", tr("Ejetar"))], move |key| {
            let Some(me) = weak.upgrade() else { return };
            if key == "ejetar" { me.eject(&drive) } else { me.open(&part) }
        });
    }

    /// Abre a pasta do pendrive, montando antes se for preciso.
    pub fn open(self: &Rc<Self>, part: &str) {
        let known = self.list.borrow().iter().flat_map(|d| &d.parts).find(|p| p.path == part).cloned();
        let (Some(p), Some(c)) = (known, self.bus.borrow().clone()) else { return };
        let me = self.clone();
        glib::spawn_future_local(async move {
            let at = match p.at {
                Some(at) => Ok(at),
                None => call(&c, &p.path, FILESYSTEM, "Mount").await.map(|v| v.child_value(0).str().unwrap_or_default().to_string()),
            };
            match at {
                Ok(at) if gio::AppInfo::default_for_type("inode/directory", false).is_none() => {
                    me.notices.say("folder", tr("Sem aplicativo de arquivos"), &tf!("O conteúdo está em {}", at), None);
                }
                Ok(at) => apps::open_uri(&gio::File::for_path(at).uri()),
                Err(e) if canceled(&e) => {}
                Err(e) => {
                    eprintln!("wind-shell: montar {}: {}", p.name, bus::explain(&e));
                    me.notices.say(
                        "usb",
                        &tf!("Não consegui abrir {}", p.name),
                        tr("O formato pode não ser reconhecido ou estar com defeito."),
                        None,
                    );
                }
            }
        });
    }

    /// Fecha todas as partições e libera o aparelho para ser tirado.
    pub fn eject(self: &Rc<Self>, drive: &str) {
        let known = self.list.borrow().iter().find(|d| d.path == drive).cloned();
        let (Some(d), Some(c)) = (known, self.bus.borrow().clone()) else { return };
        if self.leaving.borrow().contains(&d.path) {
            return;
        }
        self.leaving.borrow_mut().push(d.path.clone());
        let me = self.clone();
        glib::spawn_future_local(async move {
            let name = d.parts.first().map(|p| p.name.clone()).unwrap_or_default();
            let r = async {
                for p in d.parts.iter().filter(|p| p.at.is_some()) {
                    call(&c, &p.path, FILESYSTEM, "Unmount").await?;
                }
                // Já sem nada aberto: se o aparelho não souber desligar, pode ser tirado assim mesmo.
                let gone = d.can_eject && call(&c, &d.path, DRIVE, "Eject").await.is_ok();
                if d.can_power_off && !(gone && d.kind == "CD ou DVD") {
                    let _ = call(&c, &d.path, DRIVE, "PowerOff").await;
                }
                Ok::<_, glib::Error>(())
            }
            .await;
            me.leaving.borrow_mut().retain(|p| *p != d.path);
            match r {
                Ok(()) => {
                    me.tell(&d.path, &tf!("{} pode ser retirado", name), "", &[], |_| {});
                    me.told.borrow_mut().remove(&d.path);
                }
                Err(e) if canceled(&e) => me.show(),
                Err(e) => {
                    eprintln!("wind-shell: ejetar {name}: {}", bus::explain(&e));
                    me.tell(
                        &d.path,
                        &tf!("{} ainda está em uso", name),
                        tr("Feche os arquivos abertos dele e tente de novo."),
                        &[],
                        |_| {},
                    );
                    me.list.borrow_mut().iter_mut().filter(|x| x.path == d.path).for_each(|x| x.stuck = true);
                    me.show();
                }
            }
        });
    }
}

impl Drive {
    pub fn id(&self) -> &str {
        &self.path
    }
}

impl Part {
    pub fn id(&self) -> &str {
        &self.path
    }
}

/// A pessoa desistiu na janela da senha.
fn canceled(e: &glib::Error) -> bool {
    gio::DBusError::remote_error(e).is_some_and(|n| n.contains("NotAuthorized"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(list: &[(&str, Variant)]) -> Props {
        list.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    #[test]
    fn groups_partitions_and_skips_system_disks() {
        let fs = |at: &str| {
            let points: Vec<Vec<u8>> = if at.is_empty() { vec![] } else { vec![[at.as_bytes(), &[0]].concat()] };
            props(&[("MountPoints", points.to_variant())])
        };
        let block = |drive: &str, label: &str, system: bool| {
            props(&[
                ("Drive", ObjectPath::try_from(drive.to_string()).unwrap().to_variant()),
                ("IdLabel", label.to_variant()),
                ("HintSystem", system.to_variant()),
                ("Size", 8_000_000_000u64.to_variant()),
            ])
        };
        let drive = |removable: bool| {
            props(&[("Removable", removable.to_variant()), ("Model", "Data ".to_variant()), ("ConnectionBus", "".to_variant())])
        };
        let mut o = Objects::new();
        o.insert("/d/usb".into(), HashMap::from([(DRIVE.to_string(), drive(true))]));
        o.insert("/d/ssd".into(), HashMap::from([(DRIVE.to_string(), drive(false))]));
        for (path, d, label, system, at) in
            [("/b/1", "/d/usb", "FOTOS", false, "/media/FOTOS"), ("/b/2", "/d/usb", "", false, ""), ("/b/3", "/d/ssd", "raiz", true, "/")]
        {
            o.insert(path.into(), HashMap::from([(FILESYSTEM.to_string(), fs(at)), (BLOCK.to_string(), block(d, label, system))]));
        }
        let l = read(&o);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].kind, "Pendrive");
        assert_eq!(
            l[0].parts.iter().map(|p| (p.name.as_str(), p.at.as_deref())).collect::<Vec<_>>(),
            [("FOTOS", Some("/media/FOTOS")), ("Data", None)]
        );
    }
}
