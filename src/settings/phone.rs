//! Página Celular: liga o KDE Connect e pareia. Só aparece com ele instalado.

use super::{App, Card, find, head, page, row, say, switch_with};
use crate::bus::{self, Watch};
use crate::i18n::tr;
use crate::phone::{self, Device};
use crate::ui::{self, px};
use crate::{apps, dialog};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use wind_ui::pieces;

struct Page {
    app: Rc<App>,
    switch: gtk::Box,
    list: gtk::Box,
    shown: RefCell<Option<Vec<Device>>>,
    watches: RefCell<Vec<Watch>>,
    waiting: Cell<bool>,
    /// Não repete o que a própria página acabou de mudar na chave.
    quiet: Cell<bool>,
    changing: Cell<bool>,
}

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let me = Rc::new_cyclic(|weak: &std::rc::Weak<Page>| {
        let weak = weak.clone();
        let detail = tr("Avisos, arquivos, música e copiar e colar entre os dois, pelo KDE Connect.");
        let switch = switch_with(Some("phone"), tr("Conectar o celular"), detail, phone::on(&app.config), move |on| {
            if let Some(me) = weak.upgrade().filter(|m| !m.quiet.get() && !m.changing.replace(true)) {
                me.switch.set_sensitive(false);
                glib::spawn_future_local(async move {
                    phone::set(&me.app.config, on).await;
                    me.app.reload();
                    me.fill().await;
                    me.changing.set(false);
                    me.switch.set_sensitive(true);
                });
            }
        });
        Page {
            app: app.clone(),
            switch,
            list: page(),
            shown: RefCell::default(),
            watches: RefCell::default(),
            waiting: Cell::default(),
            quiet: Cell::default(),
            changing: Cell::default(),
        }
    });
    let card = Card::new();
    card.add(&me.switch);
    root.append(&card.0);
    root.append(&ui::note(tr("Desligado, nada fica rodando. No celular, instale o KDE Connect e use a mesma rede do computador.")));
    me.list.set_margin_top(px(22));
    root.append(&me.list);
    let m = me.clone();
    root.connect_map(move |_| {
        let m = m.clone();
        glib::spawn_future_local(async move {
            let Some(c) = bus::session().await else { return };
            let weak = Rc::downgrade(&m);
            let changed = move || weak.upgrade().iter().for_each(|me| me.changed());
            *m.watches.borrow_mut() = phone::watch(&c, changed).into();
            m.fill().await;
            phone::look(&c).await;
        });
    });
    root.connect_unmap(move |_| me.watches.borrow_mut().clear());
    root.upcast()
}

impl Page {
    /// Os avisos chegam em pedaços.
    fn changed(self: &Rc<Self>) {
        if self.changing.get() || self.waiting.replace(true) {
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(250)).await;
            me.waiting.set(false);
            if !me.changing.get() && me.list.is_mapped() {
                me.fill().await;
            }
        });
    }

    async fn fill(self: &Rc<Self>) {
        let Some(c) = bus::session().await else { return };
        let all = phone::devices(&c).await;
        // Se outro programa abriu o serviço, a chave mostra que ele está rodando.
        if let Some(s) = find::<gtk::Switch>(self.switch.upcast_ref()) {
            self.quiet.set(true);
            s.set_active(all.is_some() || phone::on(&self.app.config));
            self.quiet.set(false);
        }
        if self.list.first_child().is_some() && *self.shown.borrow() == all {
            return;
        }
        *self.shown.borrow_mut() = all.clone();
        ui::clear(&self.list);
        let Some(all) = all else { return };
        let (yours, near): (Vec<_>, Vec<_>) = all.into_iter().partition(|d| d.paired);
        if yours.is_empty() && near.is_empty() {
            self.list.append(&head(tr("Por perto")));
            let card = Card::new();
            card.add(&row(Some("phone"), tr("Procurando"), tr("Abra o KDE Connect no celular."), None));
            self.list.append(&card.0);
        }
        for (title, list) in [(tr("Seus aparelhos"), yours), (tr("Por perto"), near)] {
            if list.is_empty() {
                continue;
            }
            self.list.append(&head(title));
            let card = Card::new();
            for d in list {
                card.add(&self.line(&c, d));
            }
            self.list.append(&card.0);
        }
        if let Some(app) = gio_unix::DesktopAppInfo::new(phone::APP) {
            let card = Card::new();
            card.0.set_margin_top(px(22));
            let title = tr("Mais ajustes");
            let line = row(
                Some("settings"),
                title,
                tr("Escolha o que cada aparelho pode fazer, no KDE Connect."),
                Some(pieces::dim_icon("next").upcast_ref()),
            );
            card.add(&pieces::action(&line, title, move || apps::launch(app.upcast_ref())));
            self.list.append(&card.0);
        }
    }

    fn line(self: &Rc<Self>, c: &gio::DBusConnection, d: Device) -> gtk::Box {
        let detail = match (&d, d.battery) {
            (Device { paired: true, here: false, .. }, _) => tr("Fora de alcance").into(),
            (Device { paired: true, .. }, Some((n, true))) => tf!("Conectado, bateria em {}%, carregando", n),
            (Device { paired: true, .. }, Some((n, false))) => tf!("Conectado, bateria em {}%", n),
            (Device { paired: true, .. }, None) => tr("Conectado").into(),
            (Device { asked: true, .. }, _) => tf!("Quer parear. O código dele deve ser {}.", d.code),
            (Device { asking: true, .. }, _) => tf!("Aceite no aparelho. O código é {}.", d.code),
            _ => tr("Não pareado").into(),
        };
        let end = gtk::Box::builder().spacing(px(8)).valign(gtk::Align::Center).build();
        let line = row(Some(d.icon()), &d.name, &detail, Some(end.upcast_ref()));
        let call = |method: &'static str| {
            let (c, l, id) = (c.clone(), line.downgrade(), d.id.clone());
            move || {
                let (c, l, id) = (c.clone(), l.clone(), id.clone());
                glib::spawn_future_local(async move {
                    let done = if method == "ring" { phone::ring(&c, &id).await } else { phone::ask(&c, &id, method).await };
                    if let (Err(e), Some(l)) = (done, l.upgrade()) {
                        say(&l, &e);
                    }
                });
            }
        };
        let pill = |text: &str, strong: bool, f: Box<dyn Fn()>| {
            let b = gtk::Button::builder().label(text).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
            if strong {
                b.add_css_class("strong");
            }
            b.connect_clicked(move |_| f());
            end.append(&b);
        };
        if !d.paired {
            if d.asked {
                pill(tr("Recusar"), false, Box::new(call("cancelPairing")));
                pill(tr("Aceitar"), true, Box::new(call("acceptPairing")));
            } else if d.asking {
                pill(tr("Cancelar"), false, Box::new(call("cancelPairing")));
            } else {
                pill(tr("Parear"), false, Box::new(call("requestPairing")));
            }
            return line;
        }
        let button = |icon: &str, tip: &str, f: Box<dyn Fn()>| {
            let b = ui::icon_button(icon, px(18), tip, "round");
            b.connect_clicked(move |_| f());
            end.append(&b);
        };
        if d.here {
            let (c, id, l) = (c.clone(), d.id.clone(), line.downgrade());
            button("upload", &tf!("Enviar arquivos para {}", d.name), Box::new(move || send(&c, &id, &l)));
            if d.icon() == "phone" {
                button("bell", &tf!("Fazer {} tocar", d.name), Box::new(call("ring")));
            }
        }
        let forget = call("unpair");
        let name = d.name.clone();
        button(
            "trash",
            &tf!("Esquecer {}", d.name),
            Box::new(move || {
                let (forget, name) = (forget.clone(), name.clone());
                glib::spawn_future_local(async move {
                    let lines = [tr("Para usar de novo, é só parear outra vez.").to_string()];
                    if dialog::ask("wind-celular", "trash", &tf!("Esquecer {}?", name), &lines, &[], tr("Esquecer")).await {
                        forget();
                    }
                });
            }),
        );
        line
    }
}

fn send(c: &gio::DBusConnection, id: &str, line: &glib::WeakRef<gtk::Box>) {
    let (c, id, line) = (c.clone(), id.to_string(), line.clone());
    glib::spawn_future_local(async move {
        let window = line.upgrade().and_then(|l| l.root()).and_downcast::<gtk::Window>();
        let d = gtk::FileDialog::builder().title(tr("Enviar para o aparelho")).accept_label(tr("Enviar")).modal(true).build();
        let Ok(files) = d.open_multiple_future(window.as_ref()).await else { return };
        let files: Vec<gio::File> = files.iter::<gio::File>().filter_map(Result::ok).collect();
        let done = phone::send(&c, &id, &files).await;
        if let Some(l) = line.upgrade() {
            say(&l, &done.map_or_else(|e| e, |()| tr("Enviando. O aparelho avisa quando chegar.").into()));
        }
    });
}
