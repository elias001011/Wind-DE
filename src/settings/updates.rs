//! Página Atualizações: a lista encontrada, procurar, instalar e a chave de procurar sozinho.

use super::{App, Card, head, page, row, switch};
use crate::dialog;
use crate::i18n::tr;
use crate::icon::Icon;
use crate::ui::{self, px};
use crate::updates::{self, Group, Item, Known, Progress};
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
    /// Grupos que mostram todas as peças do sistema, e não só o total.
    open: RefCell<Vec<Group>>,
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
    texts.add_css_class("set-texts");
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
        open: RefCell::default(),
        known: RefCell::new(updates::known()),
        busy: Cell::new(false),
    });
    let m = me.clone();
    me.check.connect_clicked(move |_| m.look());
    let m = me.clone();
    me.install.connect_clicked(move |_| m.start(None));
    me.show();
    // A janela foi fechada e aberta de novo no meio de uma instalação.
    if updates::installing() {
        me.follow(None);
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
        self.title.set_label(&status_title(&k));
        let when = k.at.map(|t| tf!("Verificado {}.", when(t)));
        self.note.set_label(&match when {
            None => tr("Toque em Verificar para procurar.").into(),
            Some(_) if k.stale => tr("Algo foi instalado depois da última verificação.").into(),
            Some(w) if k.warning.is_empty() => w,
            Some(w) => format!("{w} {}", k.warning.replace('\n', " ")),
        });
        self.install.set_visible(k.count() > 0 && k.items.iter().any(|i| i.group != Group::Firmware));
        self.check.set_visible(true);
        self.bar.set_visible(false);
        self.list(&k);
    }

    fn list(self: &Rc<Self>, k: &Known) {
        ui::clear(&self.lists);
        let groups = if k.stale { Vec::new() } else { k.groups() };
        // O firmware vai sempre à parte e não entra no "Atualizar tudo".
        let many = groups.iter().filter(|g| **g != Group::Firmware).count() > 1;
        for g in &groups {
            let part = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["set-part"]).build();
            let title = gtk::Box::builder().build();
            let name = head(g.title());
            name.set_hexpand(true);
            title.append(&name);
            if *g == Group::Firmware {
                let b = gtk::Button::builder().label(tr("Atualizar o firmware")).css_classes(["set-link"]).valign(gtk::Align::End).build();
                b.set_sensitive(!self.busy.get());
                let me = Rc::downgrade(self);
                b.connect_clicked(move |_| me.upgrade().iter().for_each(|me| me.firmware()));
                title.append(&b);
            }
            // Com um grupo só, "Atualizar tudo" já é ele.
            let along = k.along.get(g).copied();
            if *g != Group::Firmware && many && (along.is_some() || k.items.iter().all(|i| i.group != *g || !i.is_apt())) {
                let b = gtk::Button::builder().label(tr("Atualizar só este")).css_classes(["set-link"]).valign(gtk::Align::End).build();
                b.update_property(&[gtk::accessible::Property::Label(&tf!("Atualizar só {}", g.title()))]);
                b.set_sensitive(!self.busy.get());
                let (me, g) = (Rc::downgrade(self), *g);
                b.connect_clicked(move |_| {
                    if let Some(me) = me.upgrade() {
                        me.start(Some(g));
                    }
                });
                title.append(&b);
            }
            part.append(&title);
            if self.lists.first_child().is_none() {
                part.set_margin_top(px(22));
            }
            part.append(&self.group(k, *g).0);
            if *g == Group::Firmware {
                part.append(&ui::note(tr("O programa gravado nas peças do computador. Vai à parte, só na tomada e quando você mandar.")));
            }
            if let Some(n) = along.filter(|n| *n > 0 && many) {
                let text = if n == 1 {
                    tr("Sozinho, traz junto 1 pacote de que precisa.").into()
                } else {
                    tf!("Sozinho, traz junto {} pacotes de que precisa.", n)
                };
                part.append(&ui::note(&text));
            } else if many && along.is_none() && k.items.iter().any(|i| i.group == *g && i.is_apt()) {
                part.append(&ui::note(tr("Não vai sozinho: precisa do resto da lista.")));
            }
            self.lists.append(&part);
        }
        if k.held > 0 && !k.stale {
            if k.wind_held {
                self.lists
                    .append(&ui::note(tr("Há uma Wind nova, mas ela espera o sistema: para entrar agora, removeria outros pacotes.")));
            }
            let text = if k.held == 1 { tr("1 pacote espera").into() } else { tf!("{} pacotes esperam", k.held) };
            self.lists
                .append(&ui::note(&tf!("{}: para atualizar, o sistema teria que remover outros. A Wind não faz isso sozinha.", text)));
        }
    }

    /// O bloco de um grupo: os programas conhecidos e, no fim, as peças do sistema.
    fn group(self: &Rc<Self>, k: &Known, g: Group) -> Card {
        let card = Card::new();
        let (parts, known): (Vec<&Item>, Vec<&Item>) = k.items.iter().filter(|i| i.group == g).partition(|i| i.part);
        for i in known {
            card.add(&item(i));
        }
        if parts.len() == 1 || self.open.borrow().contains(&g) {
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
                    me.open.borrow_mut().push(g);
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
        card
    }

    fn working(&self, on: bool) {
        self.busy.set(on);
        self.check.set_sensitive(!on);
        self.install.set_sensitive(!on);
        // Os botões de cada grupo ficam na lista.
        self.lists.set_sensitive(!on);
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
            me.open.borrow_mut().clear();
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

    /// Pergunta antes: se faltar energia no meio, a peça pode parar de funcionar.
    fn firmware(self: &Rc<Self>) {
        if !updates::plugged() {
            return self.note.set_label(tr("Ligue o computador na tomada para atualizar o firmware."));
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            let list = |i: &&Item| i.group == Group::Firmware;
            let names: Vec<String> = me.known.borrow().items.iter().filter(list).map(|i| format!("{}, {}", i.name, i.detail)).collect();
            let lines = [tr("Não desligue nem tire da tomada até terminar. Algumas peças só terminam depois de reiniciar.").to_string()];
            if dialog::ask("wind-firmware", "chip", tr("Atualizar o firmware?"), &lines, &names, tr("Atualizar")).await {
                me.start(Some(Group::Firmware));
            }
        });
    }

    fn start(self: &Rc<Self>, only: Option<Group>) {
        if self.busy.get() {
            return;
        }
        if let Err(e) = updates::install(only) {
            return self.note.set_label(&tf!("Não consegui começar: {}", e));
        }
        self.follow(only);
    }

    /// Acompanha a instalação, que roda em outro processo, até ela terminar.
    fn follow(self: &Rc<Self>, only: Option<Group>) {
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
            let done = |i: &&Item| only.map_or(i.group != Group::Firmware, |g| i.group == g);
            let restart = me.known.borrow().items.iter().filter(done).any(|i| i.restart);
            let wind = me.known.borrow().items.iter().filter(done).any(Item::is_wind);
            me.working(false);
            *me.known.borrow_mut() = updates::known();
            me.show();
            if !end.is_empty() {
                me.note.set_label(&end);
            } else if restart {
                me.note.set_label(match only {
                    Some(Group::Firmware) => tr("Reinicie para o firmware novo entrar."),
                    _ => tr("Reinicie para usar o kernel novo."),
                });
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

/// Uma lista vazia não quer dizer que todas as fontes responderam ou que nada ficou aguardando.
fn status_title(k: &Known) -> String {
    let n = k.count();
    match (&k.at, k.stale, n) {
        (None, ..) => tr("Ainda não verificado").into(),
        (_, true, _) => tr("Verifique de novo").into(),
        (_, _, 0) if !k.warning.is_empty() => tr("Verificação incompleta").into(),
        (_, _, 0) if k.held > 0 => tr("Há pacotes aguardando").into(),
        (_, _, 0) => tr("Tudo em dia").into(),
        _ => {
            let size = updates::size(k.bytes());
            let count = if n == 1 { tr("1 atualização").into() } else { tf!("{} atualizações", n) };
            if size.is_empty() { count } else { format!("{count}, {size}") }
        }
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


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_list_is_not_up_to_date_when_the_check_was_incomplete() {
        let mut k = Known { at: Some(1), ..Default::default() };
        assert_eq!(status_title(&k), tr("Tudo em dia"));
        k.held = 2;
        assert_eq!(status_title(&k), tr("Há pacotes aguardando"));
        k.warning = "source unavailable".into();
        assert_eq!(status_title(&k), tr("Verificação incompleta"));
        k.stale = true;
        assert_eq!(status_title(&k), tr("Verifique de novo"));
    }
}
