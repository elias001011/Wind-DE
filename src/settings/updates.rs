//! Página Atualizações: a lista encontrada, procurar, instalar e a chave de procurar sozinho.

use super::{App, Card, head, page, row, switch};
use crate::i18n::tr;
use crate::icon::Icon;
use crate::ui::{self, px};
use crate::updates::{self, Item, Known, Progress};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

struct Page {
    app: Rc<App>,
    title: gtk::Label,
    note: gtk::Label,
    bar: gtk::ProgressBar,
    check: gtk::Button,
    install: gtk::Button,
    lists: gtk::Box,
    /// Mostra todas as peças do sistema, e não só o total.
    open: Cell<bool>,
    known: RefCell<Known>,
    busy: Cell<bool>,
}

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let card = Card::new();
    let line = gtk::Box::builder().spacing(px(16)).css_classes(["set-row", "set-status"]).build();
    let mark = gtk::Box::builder().css_classes(["set-round"]).valign(gtk::Align::Center).build();
    let i = Icon::new("restart", px(21));
    i.set_hexpand(true);
    mark.append(&i);
    mark.set_hexpand(false);
    line.append(&mark);
    let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
    let title = ui::label("", "set-strong");
    let note = ui::label("", "set-detail");
    note.set_wrap(true);
    note.set_max_width_chars(1);
    note.set_hexpand(true);
    note.set_ellipsize(gtk::pango::EllipsizeMode::None);
    texts.append(&title);
    texts.append(&note);
    let bar = gtk::ProgressBar::builder().css_classes(["set-progress"]).visible(false).build();
    texts.append(&bar);
    line.append(&texts);
    let button = |text: &str, class: &str| {
        let b = gtk::Button::builder().label(text).css_classes(["pill-button", class]).valign(gtk::Align::Center).build();
        line.append(&b);
        b
    };
    let check = button(tr("Verificar"), "plain");
    let install = button(tr("Atualizar tudo"), "strong");
    card.add(&line);
    root.append(&card.0);
    let lists = page();
    root.append(&lists);

    root.append(&head(tr("Verificação")));
    let auto = Card::new();
    let on = app.config.get().check_updates;
    let a = app.clone();
    auto.add(&switch(
        tr("Procurar atualizações sozinho"),
        tr("Uma vez por dia, só avisa. Desligado, a Wind só procura quando você tocar em Verificar."),
        on,
        move |on| a.save("atualizacoes", "procurar", if on { "true" } else { "false" }),
    ));
    root.append(&auto.0);

    let me = Rc::new(Page {
        app: app.clone(),
        title,
        note,
        bar,
        check,
        install,
        lists,
        open: Cell::new(false),
        known: RefCell::new(updates::known()),
        busy: Cell::new(false),
    });
    let m = me.clone();
    me.check.connect_clicked(move |_| m.look());
    let m = me.clone();
    me.install.connect_clicked(move |_| m.start());
    me.show();
    // A janela foi fechada e aberta de novo no meio de uma instalação.
    if updates::installing() {
        me.follow();
    }
    // A busca automática pode ter achado algo com esta página aberta.
    let m = Rc::downgrade(&me);
    app.window.connect_is_active_notify(move |w| {
        let Some(m) = m.upgrade().filter(|m| w.is_active() && !m.busy.get()) else { return };
        let k = updates::known();
        if k != *m.known.borrow() {
            *m.known.borrow_mut() = k;
            m.show();
        }
    });
    root.upcast()
}

impl Page {
    fn show(self: &Rc<Self>) {
        let k = self.known.borrow().clone();
        let n = k.count();
        self.app.set_badge(n);
        self.title.set_label(&match (&k.at, k.stale, n) {
            (None, ..) => tr("Ainda não verificado").into(),
            (_, true, _) => tr("Verifique de novo").into(),
            (_, _, 0) => tr("Tudo em dia").into(),
            _ => {
                let size = updates::size(k.bytes());
                let count = if n == 1 { tr("1 atualização").into() } else { tf!("{} atualizações", n) };
                if size.is_empty() { count } else { format!("{count}, {size}") }
            }
        });
        let when = k.at.map(|t| tf!("Verificado {}.", when(t)));
        self.note.set_label(&match when {
            None => tr("Toque em Verificar para procurar.").into(),
            Some(_) if k.stale => tr("Algo foi instalado depois da última verificação.").into(),
            Some(w) if k.warning.is_empty() => w,
            Some(w) => format!("{w} {}", k.warning.replace('\n', " ")),
        });
        self.install.set_visible(n > 0);
        self.check.set_visible(true);
        self.bar.set_visible(false);
        self.list(&k);
    }

    fn list(self: &Rc<Self>, k: &Known) {
        ui::clear(&self.lists);
        if k.count() > 0 {
            let card = Card::new();
            card.0.add_css_class("set-gap");
            let (parts, known): (Vec<&Item>, Vec<&Item>) = k.items.iter().partition(|i| i.part);
            for i in known {
                card.add(&item(i));
            }
            if parts.len() == 1 || self.open.get() {
                for i in &parts {
                    card.add(&item(i));
                }
            } else if !parts.is_empty() {
                let sum = Item {
                    name: if card.0.first_child().is_some() {
                        tf!("Mais {} do sistema", parts.len())
                    } else {
                        tf!("{} do sistema", parts.len())
                    },
                    detail: tr("Toque para ver").into(),
                    bytes: parts.iter().map(|i| i.bytes).sum(),
                    icon: "package".into(),
                    ..Default::default()
                };
                let b = gtk::Button::builder().child(&item(&sum)).css_classes(["set-choice"]).build();
                let me = Rc::downgrade(self);
                b.connect_clicked(move |b| {
                    if let Some(me) = me.upgrade() {
                        me.open.set(true);
                        // O botão some: sem isto o foco iria para a próxima chave e a página rolaria.
                        if let Some(w) = b.root().and_downcast::<gtk::Window>() {
                            gtk::prelude::GtkWindowExt::set_focus(&w, gtk::Widget::NONE);
                        }
                        let k = me.known.borrow().clone();
                        me.list(&k);
                    }
                });
                card.add(&b);
            }
            self.lists.append(&card.0);
        }
        if k.held > 0 && !k.stale {
            let text = if k.held == 1 { tr("1 pacote espera").into() } else { tf!("{} pacotes esperam", k.held) };
            let n =
                ui::label(&tf!("{}: para atualizar, o sistema teria que remover outros. A Wind não faz isso sozinha.", text), "set-note");
            n.set_wrap(true);
            n.set_ellipsize(gtk::pango::EllipsizeMode::None);
            self.lists.append(&n);
        }
    }

    fn working(&self, on: bool) {
        self.busy.set(on);
        self.check.set_sensitive(!on);
        self.install.set_sensitive(!on);
    }

    fn look(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        self.working(true);
        self.title.set_label(tr("Procurando…"));
        self.note.set_label(tr("Isso pode levar um minuto."));
        let me = self.clone();
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(updates::check).await.unwrap_or_else(|_| Err(tr("A busca falhou.").into()));
            me.working(false);
            me.open.set(false);
            match r {
                Ok(k) => {
                    *me.known.borrow_mut() = k;
                    me.show();
                }
                Err(e) => {
                    me.show();
                    me.title.set_label(tr("Não consegui verificar"));
                    me.note.set_label(&e);
                }
            }
        });
    }

    fn start(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        if let Err(e) = updates::install() {
            return self.note.set_label(&tf!("Não consegui começar: {}", e));
        }
        self.follow();
    }

    /// Acompanha a instalação, que roda em outro processo, até ela terminar.
    fn follow(self: &Rc<Self>) {
        self.working(true);
        self.check.set_visible(false);
        self.install.set_visible(false);
        self.bar.set_visible(true);
        self.bar.set_fraction(0.0);
        self.title.set_label(tr("Atualizando"));
        self.note.set_label(tr("Começando"));
        let me = self.clone();
        glib::spawn_future_local(async move {
            let mut quiet = 0;
            let end = loop {
                glib::timeout_future(Duration::from_millis(400)).await;
                match updates::progress() {
                    Some(Progress { end: Some(e), .. }) => break e,
                    Some(p) => {
                        me.bar.set_fraction((p.percent / 100.0).clamp(0.0, 1.0));
                        me.note.set_label(&p.text);
                    }
                    None => {}
                }
                // O processo sumiu sem dizer como terminou.
                quiet = if updates::installing() { 0 } else { quiet + 1 };
                if quiet > 5 {
                    break tr("A atualização parou no meio. Tente de novo.").into();
                }
            };
            let restart = me.known.borrow().items.iter().any(|i| i.restart);
            let wind = me.known.borrow().items.iter().any(Item::is_wind);
            me.working(false);
            *me.known.borrow_mut() = updates::known();
            me.show();
            if !end.is_empty() {
                me.note.set_label(&end);
            } else if restart {
                me.note.set_label(tr("Reinicie para usar o kernel novo."));
                me.offer_restart();
            } else if wind {
                me.note.set_label(tr("Saia e entre de novo para usar a Wind nova."));
            }
        });
    }

    fn offer_restart(&self) {
        let b = gtk::Button::builder().label(tr("Reiniciar")).css_classes(["pill-button", "strong"]).valign(gtk::Align::Center).build();
        // A pergunta é a mesma do menu iniciar.
        b.connect_clicked(|_| crate::tell("reiniciar"));
        if let Some(line) = self.install.parent().and_downcast::<gtk::Box>() {
            line.append(&b);
        }
        self.check.set_visible(false);
    }
}

fn item(i: &Item) -> gtk::Box {
    let icon = match i.icon.as_str() {
        "chip" => "chip",
        "app" => "app",
        _ => "package",
    };
    let l = row(Some(icon), &i.name, &i.detail, Some(ui::label(&updates::size(i.bytes), "set-keys").upcast_ref()));
    l.add_css_class("set-item");
    l
}

/// "hoje às 01:30", "ontem às 22:10" ou "em 20/12 às 09:00".
fn when(at: i64) -> String {
    let (Ok(at), Ok(now)) = (glib::DateTime::from_unix_local(at), glib::DateTime::now_local()) else { return String::new() };
    let day = |d: &glib::DateTime| (d.year(), d.day_of_year());
    let date = if day(&at) == day(&now) {
        tr("hoje").to_string()
    } else if now.add_days(-1).is_ok_and(|y| day(&y) == day(&at)) {
        tr("ontem").into()
    } else {
        tf!("em {}", crate::clock::day_and_month(&at))
    };
    tf!("{} às {}", date, format!("{:02}:{:02}", at.hour(), at.minute()))
}
