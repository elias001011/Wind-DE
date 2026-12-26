//! Página Impressoras: as que já funcionam, com a fila de cada uma, e a procura por outras.

use super::{App, Card, head, more, page, row, say};
use crate::i18n::tr;
use crate::printers::{self, Found, Printer, State, Way};
use crate::ui::{self, px};
use crate::{dialog, system};
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct Page {
    list: gtk::Box,
    found: gtk::Box,
    search: gtk::Button,
    line: gtk::Box,
    all: RefCell<Vec<Printer>>,
    /// Documentos na fila fazem a página olhar de novo, só enquanto ela está na tela.
    looking: Cell<bool>,
}

pub fn build(_: &Rc<App>) -> gtk::Widget {
    let root = page();
    let list = page();
    root.append(&list);
    let card = Card::new();
    let search = gtk::Button::builder().label(tr("Procurar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
    let line = row(Some("printer"), tr("Adicionar uma impressora"), " ", Some(search.upcast_ref()));
    card.add(&line);
    root.append(&card.0);
    let found = page();
    root.append(&found);
    let me = Rc::new(Page { list, found, search, line, all: RefCell::default(), looking: Cell::default() });
    me.words();

    let m = me.clone();
    me.search.connect_clicked(move |_| {
        let m = m.clone();
        glib::spawn_future_local(async move { m.look().await });
    });
    let m = Rc::downgrade(&me);
    root.connect_map(move |_| {
        if let Some(m) = m.upgrade() {
            glib::spawn_future_local(async move { m.fill().await });
        }
    });
    let hand = me.by_hand();
    root.append(&more(vec![hand.upcast()]));
    root.upcast()
}

impl Page {
    fn words(&self) {
        let (button, detail) = if printers::ready() {
            (tr("Procurar"), tr("Na rede de casa ou ligada pelo cabo."))
        } else {
            (tr("Baixar"), tr("Falta baixar os programas de impressão. Eles só ligam quando algo é impresso."))
        };
        self.search.set_label(button);
        say(&self.line, detail);
    }

    async fn look(self: &Rc<Self>) {
        self.search.set_sensitive(false);
        if !printers::ready() {
            say(&self.line, tr("Baixando o que falta. A senha é pedida uma vez."));
            let r = system::run(&["instalar", "impressora"]).await;
            self.search.set_sensitive(true);
            self.words();
            match r {
                Err(e) if !e.is_empty() => return say(&self.line, &e),
                Err(_) => return,
                Ok(()) => self.search.set_sensitive(false),
            }
        }
        say(&self.line, tr("Procurando…"));
        ui::clear(&self.found);
        self.fill().await;
        let all = printers::nearby(self.all.borrow().clone()).await;
        self.search.set_sensitive(true);
        self.words();
        if all.is_empty() {
            return say(&self.line, tr("Não achei nenhuma nova. Veja se ela está ligada e na mesma rede."));
        }
        let title = head(tr("Encontradas"));
        title.set_margin_top(px(22));
        self.found.append(&title);
        let card = Card::new();
        for f in all {
            card.add(&self.new_one(f));
        }
        self.found.append(&card.0);
    }

    fn new_one(self: &Rc<Self>, f: Found) -> gtk::Box {
        let b = gtk::Button::builder().label(tr("Adicionar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
        b.update_property(&[gtk::accessible::Property::Label(&tf!("Adicionar {}", f.name))]);
        let line = row(Some("printer"), &f.name, &f.place, Some(b.upcast_ref()));
        let (me, l) = (self.clone(), line.clone());
        b.connect_clicked(move |b| {
            let (me, l, b, f) = (me.clone(), l.clone(), b.clone(), f.clone());
            glib::spawn_future_local(async move {
                b.set_sensitive(false);
                if matches!(f.way, Way::Usb(_)) {
                    say(&l, tr("Procurando o programa dela. Pode levar uns minutos."));
                }
                match printers::add(&f).await {
                    Ok(()) => {
                        ui::clear(&me.found);
                        me.fill().await;
                    }
                    Err(e) => {
                        b.set_sensitive(true);
                        say(&l, if e.is_empty() { &f.place } else { &e });
                    }
                }
            });
        });
        line
    }

    /// Uma que a procura não acha, como a de outra parte da rede.
    fn by_hand(self: &Rc<Self>) -> gtk::Box {
        let end = gtk::Box::builder().spacing(px(8)).build();
        let entry = gtk::Entry::builder().placeholder_text("192.168.0.50").css_classes(["set-entry", "set-short"]).width_chars(16).build();
        entry.set_valign(gtk::Align::Center);
        entry.update_property(&[gtk::accessible::Property::Label(tr("Endereço da impressora"))]);
        let b =
            gtk::Button::builder().label(tr("Adicionar")).css_classes(["pill-button"]).valign(gtk::Align::Center).sensitive(false).build();
        end.append(&entry);
        end.append(&b);
        let line = row(Some("globe"), tr("Pelo endereço"), " ", Some(end.upcast_ref()));
        say(&line, "");
        let b1 = b.clone();
        entry.connect_changed(move |e| b1.set_sensitive(printers::ready() && printers::typed(&e.text()).is_some()));
        let b1 = b.clone();
        entry.connect_activate(move |_| b1.emit_clicked());
        let (me, l) = (self.clone(), line.clone());
        b.connect_clicked(move |b| {
            let Some(uri) = printers::typed(&entry.text()) else { return };
            let (me, l, b, entry) = (me.clone(), l.clone(), b.clone(), entry.clone());
            glib::spawn_future_local(async move {
                b.set_sensitive(false);
                let host = uri.split('/').nth(2).and_then(|h| h.split(':').next()).unwrap_or_default();
                let f = Found { name: tf!("Impressora em {}", host), place: String::new(), way: Way::Net(uri.clone()) };
                match printers::add(&f).await {
                    Ok(()) => {
                        entry.set_text("");
                        say(&l, "");
                        me.fill().await;
                    }
                    Err(e) => {
                        b.set_sensitive(true);
                        say(&l, &e);
                    }
                }
            });
        });
        line
    }

    async fn fill(self: &Rc<Self>) {
        if !printers::ready() {
            return;
        }
        let all = printers::all().await;
        // Com o menu de uma aberto, a lista espera.
        if *self.all.borrow() != all && !ui::menus_open() {
            self.all.replace(all.clone());
            ui::clear(&self.list);
            if !all.is_empty() {
                let card = Card::new();
                all.iter().for_each(|p| card.add(&self.one(p.clone())));
                self.list.append(&card.0);
                self.list.append(&head(tr("Outra impressora")));
            }
        }
        if all.iter().any(|p| p.waiting > 0 || p.state == State::Printing) {
            self.again();
        }
    }

    fn again(self: &Rc<Self>) {
        if !self.looking.replace(true) {
            let me = Rc::downgrade(self);
            glib::timeout_add_seconds_local_once(2, move || {
                let Some(me) = me.upgrade() else { return };
                me.looking.set(false);
                if me.list.is_mapped() {
                    glib::spawn_future_local(async move { me.fill().await });
                }
            });
        }
    }

    fn one(self: &Rc<Self>, p: Printer) -> gtk::Box {
        let b = ui::icon_button("more", px(18), &tf!("Opções de {}", p.name), "round");
        let line = row(Some("printer"), &p.name, &p.status(), Some(b.upcast_ref()));
        let (me, l) = (self.clone(), line.clone());
        b.connect_clicked(move |b| {
            let mut entries: Vec<ui::Entry> = Vec::new();
            let mut put = |name: &str, what: What| {
                let (me, l, p) = (me.clone(), l.clone(), p.clone());
                let f = move || {
                    let (me, l, p) = (me.clone(), l.clone(), p.clone());
                    glib::spawn_future_local(async move { me.act(what, &l, &p).await });
                };
                entries.push((name.into(), Box::new(f)));
            };
            if !p.default {
                put(tr("Usar como padrão"), What::Default);
            }
            put(tr("Imprimir uma página de teste"), What::Test);
            if p.waiting > 0 {
                put(tr("Cancelar o que está na fila"), What::Clear);
            }
            put(tr("Remover…"), What::Remove);
            ui::menu(b, gtk::PositionType::Bottom, entries);
        });
        line
    }

    async fn act(self: &Rc<Self>, what: What, line: &gtk::Box, p: &Printer) {
        let done = match what {
            What::Default => printers::set_default(p).await,
            What::Test => {
                self.again();
                printers::test_page(p).await
            }
            What::Clear => printers::clear(p).await,
            What::Remove => {
                let title = tf!("Remover {}?", p.name);
                if !dialog::ask("wind-impressora", "printer", &title, &[], &[], tr("Remover")).await {
                    return;
                }
                match printers::remove(p).await {
                    Err(e) if e.is_empty() => return,
                    Err(e) => return say(line, &e),
                    Ok(()) => true,
                }
            }
        };
        if !done {
            return say(line, tr("A impressora não aceitou o pedido."));
        }
        self.fill().await;
    }
}

#[derive(Clone, Copy)]
enum What {
    Default,
    Test,
    Clear,
    Remove,
}
