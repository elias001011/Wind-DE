//! Página Contas: o nome e a senha de quem usa o computador, e as contas na internet. O programa que cuida delas só é baixado na primeira.

use super::{App, Card, head, me, page, row, say, toggle};
use crate::accounts::{self, Account};
use crate::bus::Watch;
use crate::i18n::tr;
use crate::ui::{self, px};
use crate::{dialog, system};
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::process::{Command, Stdio};
use std::rc::Rc;

struct Page {
    app: Rc<App>,
    list: gtk::Box,
    watches: RefCell<Vec<Watch>>,
    waiting: Cell<bool>,
}

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    me::fill(&root);
    root.append(&head(tr("Na internet")));
    let card = Card::new();
    let b = gtk::Button::builder().label(tr("Adicionar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
    let normal = tr("Nextcloud, Google, Microsoft e outras.");
    let line = row(Some("cloud"), tr("Conta na internet"), normal, Some(b.upcast_ref()));
    card.add(&line);
    root.append(&card.0);
    root.append(&ui::note(
        tr("Os arquivos do Nextcloud aparecem no aplicativo de arquivos e só baixam quando você abre. O Google Drive ainda não funciona por aqui."),
    ));
    let list = page();
    list.set_margin_top(px(22));
    root.append(&list);
    let me = Rc::new(Page { app: app.clone(), list, watches: RefCell::default(), waiting: Cell::default() });
    let (m, l) = (me.clone(), line);
    b.connect_clicked(move |b| {
        let (m, l, b) = (m.clone(), l.clone(), b.clone());
        glib::spawn_future_local(async move {
            if !system::has(accounts::PROGRAM) {
                b.set_sensitive(false);
                say(&l, tr("Baixando o que falta. A senha é pedida uma vez."));
                let r = system::run(&["instalar", "contas"]).await;
                b.set_sensitive(true);
                if let Err(e) = r {
                    return say(&l, if e.is_empty() { normal } else { &e });
                }
                say(&l, normal);
                m.start().await;
            }
            if let Err(e) = Command::new(accounts::PROGRAM).stdin(Stdio::null()).stdout(Stdio::null()).spawn() {
                eprintln!("wind-shell: contas: {e}");
            }
        });
    });
    let m = me.clone();
    root.connect_map(move |_| {
        let m = m.clone();
        glib::spawn_future_local(async move { m.start().await });
    });
    root.connect_unmap(move |_| me.watches.borrow_mut().clear());
    root.upcast()
}

impl Page {
    /// Sem o programa instalado não há serviço para perguntar.
    async fn start(self: &Rc<Self>) {
        if !system::has(accounts::PROGRAM) {
            return;
        }
        let weak = Rc::downgrade(self);
        let w = accounts::watch(move || {
            if let Some(me) = weak.upgrade() {
                me.changed();
            }
        })
        .await;
        *self.watches.borrow_mut() = w;
        self.fill().await;
    }

    fn changed(self: &Rc<Self>) {
        if self.waiting.replace(true) {
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(std::time::Duration::from_millis(200)).await;
            me.waiting.set(false);
            me.fill().await;
        });
    }

    async fn fill(self: &Rc<Self>) {
        let all = accounts::all().await;
        ui::clear(&self.list);
        if all.is_empty() {
            return;
        }
        self.list.append(&head(tr("Contas adicionadas")));
        let card = Card::new();
        for a in &all {
            card.add(&self.line(a.clone()));
        }
        self.list.append(&card.0);
        if all.iter().any(Account::is_nextcloud) {
            self.list.append(&head(tr("Pesquisa")));
            let card = Card::new();
            let on = self.app.config.get().menu.find_cloud;
            let detail = tr("O menu iniciar pergunta ao seu servidor enquanto você digita.");
            card.add(&toggle(&self.app, "search", tr("Procurar no Nextcloud"), detail, on, "busca", "nuvem"));
            self.list.append(&card.0);
        }
    }

    fn line(self: &Rc<Self>, a: Account) -> gtk::Box {
        let end = gtk::Box::builder().spacing(px(8)).build();
        let trash = ui::icon_button("trash", px(18), &tf!("Remover a conta {}", a.name), "round");
        end.append(&trash);
        let detail = if a.attention { tf!("{}: entre de novo pelo botão Adicionar", a.name) } else { a.name.clone() };
        let line = row(Some("cloud"), &a.provider, &detail, Some(end.upcast_ref()));
        let (me, l) = (self.clone(), line.clone());
        trash.connect_clicked(move |_| {
            let (me, l, a) = (me.clone(), l.clone(), a.clone());
            glib::spawn_future_local(async move {
                let lines = [tf!("{}. Os arquivos continuam no servidor.", a.name)];
                if !dialog::ask("wind-contas", "trash", &tf!("Remover a conta do {}?", a.provider), &lines, &[], tr("Remover")).await {
                    return;
                }
                match accounts::remove(&a).await {
                    Ok(()) => me.changed(),
                    Err(e) => say(&l, &e),
                }
            });
        });
        line
    }
}
