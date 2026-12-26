//! Pedidos para manter a tela acesa (org.freedesktop.ScreenSaver), usados por navegadores e pela Steam.
//! Os aplicativos Wayland que usam o pedido do próprio compositor não passam por aqui.
//!
//! Também é daqui que o resto do sistema fica sabendo que há um jogo ou um vídeo: a Wind segura o pedido "idle" do
//! logind, que é o jeito comum de dizer isso. A limpeza automática espera por ele.

use crate::i18n::tr;
use crate::{bus, power};
use gtk::gio;
use gtk::glib::{self, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::fd::OwnedFd;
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
    busy: Rc<Busy>,
}

/// O pedido ao logind, que existe enquanto houver tela cheia ou alguém pedindo a tela acesa.
#[derive(Default)]
pub struct Busy {
    held: RefCell<Option<OwnedFd>>,
    /// Um pedido por vez: a resposta demora um pouco, e a vontade pode mudar no meio.
    asking: Cell<bool>,
    full: Cell<bool>,
    asked: Cell<bool>,
}

impl Busy {
    pub fn fullscreen(self: &Rc<Self>, on: bool) {
        if self.full.replace(on) != on {
            self.check();
        }
    }

    fn requests(self: &Rc<Self>, any: bool) {
        if self.asked.replace(any) != any {
            self.check();
        }
    }

    fn check(self: &Rc<Self>) {
        if self.asking.replace(true) {
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            loop {
                let want = me.full.get() || me.asked.get();
                if want == me.held.borrow().is_some() {
                    break;
                }
                let new = if want { power::inhibit("idle", tr("Jogo ou vídeo aberto")).await } else { None };
                let failed = want && new.is_none();
                *me.held.borrow_mut() = new;
                if failed {
                    break;
                }
            }
            me.asking.set(false);
        });
    }
}

impl Requests {
    fn update(&self) {
        let n = self.all.borrow().len() as u32;
        self.count.store(n, Ordering::Relaxed);
        self.busy.requests(n > 0);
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
pub fn serve(count: Arc<AtomicU32>) -> Rc<Busy> {
    let busy = Rc::new(Busy::default());
    let r = Rc::new(Requests { count, busy: busy.clone(), ..Default::default() });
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
    busy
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
