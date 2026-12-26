//! Página Data e hora.

use super::{Card, action, head, page, row, say, switch_with};
use crate::datetime::{self, State, Zone};
use crate::i18n::tr;
use crate::ui::{self, px};
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Quantas cidades aparecem por busca.
const MOST: usize = 7;

struct Page {
    top: gtk::Box,
    zone: gtk::Box,
    found: gtk::Box,
    entry: gtk::Entry,
    all: RefCell<Vec<Zone>>,
    state: RefCell<Option<State>>,
}

pub fn build(_: &Rc<super::App>) -> gtk::Widget {
    let root = page();
    let (top, zone, found) = (page(), page(), page());
    let hint = tr("Procurar cidade ou país");
    let entry = gtk::Entry::builder().placeholder_text(hint).css_classes(["set-entry"]).margin_top(px(12)).build();
    entry.update_property(&[gtk::accessible::Property::Label(hint)]);
    found.set_margin_top(px(12));
    root.append(&top);
    root.append(&head(tr("Fuso horário")));
    root.append(&zone);
    root.append(&entry);
    root.append(&found);
    let me = Rc::new(Page { top, zone, found, entry, all: RefCell::default(), state: RefCell::default() });
    let m = me.clone();
    me.entry.connect_changed(move |_| m.search());
    // Enter escolhe a primeira.
    let m = me.clone();
    me.entry.connect_activate(move |e| {
        let first = datetime::search(&m.all.borrow(), &e.text(), 1).first().map(|z| (*z).clone());
        if let Some(z) = first {
            m.choose(z);
        }
    });
    glib::spawn_future_local(async move {
        me.all.replace(datetime::zones());
        me.read().await;
    });
    root.upcast()
}

impl Page {
    async fn read(self: &Rc<Self>) {
        let state = datetime::state().await;
        if *self.state.borrow() != state || state.is_none() {
            self.state.replace(state);
            self.fill();
        }
    }

    fn fill(self: &Rc<Self>) {
        ui::clear(&self.top);
        ui::clear(&self.zone);
        let state = self.state.borrow().clone();
        self.entry.set_visible(state.is_some());
        let card = Card::new();
        let Some(s) = state else {
            card.add(&row(Some("clock"), tr("O serviço de data e hora não respondeu"), "", None));
            return self.top.append(&card.0);
        };
        if s.can_auto {
            let me = self.clone();
            let auto = switch_with(Some("clock"), tr("Hora automática"), tr("Acerta o relógio pela internet."), s.auto, move |on| {
                let me = me.clone();
                glib::spawn_future_local(async move {
                    let done = datetime::set_auto(on).await;
                    me.after(done, 0).await;
                });
            });
            card.add(&auto);
        }
        if !s.auto || !s.can_auto {
            card.add(&self.by_hand());
        }
        self.top.append(&card.0);

        let card = Card::new();
        let all = self.all.borrow();
        let (city, detail) = match all.iter().find(|z| z.id == s.zone) {
            Some(z) if z.country.is_empty() => (z.city.clone(), z.offset()),
            Some(z) => (z.city.clone(), format!("{}, {}", z.country, z.offset())),
            // Um nome antigo, ou o UTC, que tem vários.
            None => (s.zone.rsplit('/').next().unwrap_or_default().replace('_', " "), datetime::zone_offset(&s.zone)),
        };
        card.add(&row(Some("globe"), &city, &detail, None));
        self.zone.append(&card.0);
    }

    /// Acerto à mão, com a internet desligada para isso.
    fn by_hand(self: &Rc<Self>) -> gtk::Box {
        let (date, time) = datetime::written(&crate::clock::now());
        let field = |text: &str, name: &str, width: i32| {
            let e = gtk::Entry::builder().text(text).css_classes(["set-entry", "set-short"]).valign(gtk::Align::Center).build();
            e.set_width_request(px(width));
            e.set_max_width_chars(1);
            e.update_property(&[gtk::accessible::Property::Label(name)]);
            e
        };
        let (date, time) = (field(&date, tr("Data"), 118), field(&time, tr("Hora"), 72));
        let b = gtk::Button::builder().label(tr("Acertar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
        let end = gtk::Box::builder().spacing(px(8)).build();
        end.append(&date);
        end.append(&time);
        end.append(&b);
        let line = row(Some("settings"), tr("Acertar à mão"), " ", Some(end.upcast_ref()));
        let (me, l) = (self.clone(), line.clone());
        let go = Rc::new(move || {
            let (d, t) = (date.text(), time.text());
            let Some(at) = datetime::typed(&d, &t) else {
                return say(&l, tr("Confira a data e a hora."));
            };
            say(&l, "");
            let (me, at_row) = (me.clone(), usize::from(me.state.borrow().as_ref().is_some_and(|s| s.can_auto)));
            glib::spawn_future_local(async move {
                let done = datetime::set_time(&at).await;
                me.after(done, at_row).await;
            });
        });
        let g = go.clone();
        b.connect_clicked(move |_| g());
        super::walk(end.upcast_ref(), &mut |w| {
            if let Some(e) = w.downcast_ref::<gtk::Entry>() {
                let g = go.clone();
                e.connect_activate(move |_| g());
            }
        });
        line
    }

    /// Mostra o que ficou valendo, e o motivo na linha `at` se algo deu errado.
    async fn after(self: &Rc<Self>, done: Result<(), String>, at: usize) {
        self.state.replace(None);
        self.read().await;
        crate::tell("recarregar");
        if let Err(e) = done
            && !e.is_empty()
        {
            let mut lines = Vec::new();
            super::walk(self.top.upcast_ref(), &mut |w| {
                if w.has_css_class("set-row")
                    && let Some(b) = w.downcast_ref::<gtk::Box>()
                {
                    lines.push(b.clone());
                }
            });
            if let Some(l) = lines.get(at) {
                say(l, &e);
            }
        }
    }

    fn search(self: &Rc<Self>) {
        ui::clear(&self.found);
        let text = self.entry.text();
        if text.trim().is_empty() {
            return;
        }
        let all = self.all.borrow();
        let list = datetime::search(&all, &text, MOST);
        if list.is_empty() {
            return self.found.append(&ui::note(tr("Nenhuma cidade com esse nome. Tente uma cidade grande por perto.")));
        }
        let card = Card::new();
        for z in list {
            let end = ui::label(&z.offset(), "set-detail");
            let line = row(None, &z.city, &z.country, Some(end.upcast_ref()));
            let (me, z) = (self.clone(), z.clone());
            card.add(&action(&line, &z.city.clone(), move || me.choose(z.clone())));
        }
        self.found.append(&card.0);
    }

    fn choose(self: &Rc<Self>, z: Zone) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            match datetime::set_zone(&z.id).await {
                Ok(()) => {
                    me.entry.set_text("");
                    me.after(Ok(()), 0).await;
                }
                Err(e) if e.is_empty() => {}
                Err(e) => {
                    ui::clear(&me.found);
                    me.found.append(&ui::note(&e));
                }
            }
        });
    }
}
