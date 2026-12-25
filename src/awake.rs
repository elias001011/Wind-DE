//! Pedidos para manter a tela acesa (org.freedesktop.ScreenSaver), usados por navegadores e pela Steam.
//! Os aplicativos Wayland que usam o pedido do próprio compositor não passam por aqui.

use crate::bus;
use gtk::gio;
use gtk::glib::{self, prelude::*};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

const NAME: &str = "org.freedesktop.ScreenSaver";
const XML: &str = r#"<node><interface name="org.freedesktop.ScreenSaver">
<method name="Inhibit"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="u" direction="out"/></method>
<method name="UnInhibit"><arg type="u" direction="in"/></method>
<method name="GetActive"><arg type="b" direction="out"/></method>
<method name="SimulateUserActivity"/>
</interface></node>"#;

#[derive(Default)]
struct Requests {
    /// Número do pedido, quem pediu e o vigia que percebe se o programa fechou sem avisar.
    all: RefCell<HashMap<u32, (String, Option<bus::Watch>)>>,
    count: Arc<AtomicU32>,
}

impl Requests {
    fn update(&self) {
        self.count.store(self.all.borrow().len() as u32, Ordering::Relaxed);
    }

    fn add(&self, sender: &str, watch: Option<bus::Watch>) -> Option<u32> {
        let mut all = self.all.borrow_mut();
        if all.len() >= 1000 {
            return None;
        }
        let id = (1..).find(|i| !all.contains_key(i))?;
        all.insert(id, (sender.into(), watch));
        drop(all);
        self.update();
        Some(id)
    }

    fn remove(&self, id: u32, sender: &str) {
        self.all.borrow_mut().retain(|i, (s, _)| !(*i == id && s == sender));
        self.update();
    }

    fn gone(&self, sender: &str) {
        self.all.borrow_mut().retain(|_, (s, _)| s != sender);
        self.update();
    }
}

/// `count` fica acima de zero enquanto algum aplicativo pedir a tela acesa.
pub fn serve(count: Arc<AtomicU32>) {
    let r = Rc::new(Requests { count, ..Default::default() });
    glib::spawn_future_local(async move {
        let Some(c) = bus::session().await else { return };
        let info = bus::interface(XML);
        for path in ["/org/freedesktop/ScreenSaver", "/ScreenSaver"] {
            let r = r.clone();
            let done = c
                .register_object(path, &info)
                .method_call(move |c, sender, _, _, method, args, call| {
                    let sender = sender.unwrap_or_default().to_string();
                    match method {
                        "Inhibit" => {
                            let (r2, s) = (Rc::downgrade(&r), sender.clone());
                            let watch = bus::watch_gone(&c, &sender, move || {
                                let (r, s) = (r2.clone(), s.clone());
                                // Fora do aviso, porque isto solta o próprio vigia.
                                glib::idle_add_local_once(move || {
                                    if let Some(r) = r.upgrade() {
                                        r.gone(&s);
                                    }
                                });
                            });
                            match r.add(&sender, Some(watch)) {
                                Some(id) => call.return_value(Some(&(id,).to_variant())),
                                None => bus::refuse(call, "org.freedesktop.DBus.Error.LimitsExceeded", "pedidos demais"),
                            }
                        }
                        "UnInhibit" => {
                            r.remove(args.child_value(0).get().unwrap_or(0), &sender);
                            call.return_value(None);
                        }
                        "GetActive" => call.return_value(Some(&(false,).to_variant())),
                        _ => call.return_value(None),
                    }
                })
                .build();
            if let Err(e) = done {
                return eprintln!("wind-shell: tela acesa: {e}");
            }
        }
        let _ = gio::bus_own_name_on_connection(&c, NAME, gio::BusNameOwnerFlags::NONE, |_, _| {}, |_, _| {});
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conta_e_esquece_pedidos() {
        let r = Requests::default();
        let (a, b) = (r.add(":1.1", None).unwrap(), r.add(":1.2", None).unwrap());
        assert_ne!(a, b);
        r.remove(a, ":1.2"); // só quem pediu pode desfazer
        assert_eq!(r.count.load(Ordering::Relaxed), 2);
        r.remove(a, ":1.1");
        r.gone(":1.2");
        assert_eq!(r.count.load(Ordering::Relaxed), 0);
    }
}
