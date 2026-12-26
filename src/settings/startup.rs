//! Página Ao iniciar: tudo o que abre junto com a sessão, com uma chave para cada um, e o que a pessoa quiser pôr:
//! um aplicativo, um comando ou um script.

use super::{App, Card, choice, head, keys, page, switch};
use crate::autostart::{self, Program};
use crate::i18n::tr;
use crate::ui::{self, px};
use crate::{apps, dialog, phone};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    fill(app, &root);
    root.upcast()
}

fn fill(app: &Rc<App>, root: &gtk::Box) {
    ui::clear(root);
    let card = Card::new();
    card.add(&create(app, root));
    root.append(&card.0);
    // O KDE Connect tem a página dele.
    let all = autostart::all(&app.config).into_iter().filter(|p| p.id != phone::AUTOSTART);
    let (system, own): (Vec<_>, Vec<_>) = all.partition(|p| p.system);
    if own.is_empty() {
        root.append(&ui::note(tr("Nenhum aplicativo seu abre junto com a sessão.")));
    }
    for (title, note, list) in [
        (tr("Seus aplicativos"), tr("Eles mesmos pediram para abrir, ou você os colocou aqui."), own),
        (tr("Do sistema"), tr("Vieram com algum pacote. A Wind não precisa deles."), system),
    ] {
        if list.is_empty() {
            continue;
        }
        let head = head(title);
        head.set_margin_top(px(22));
        root.append(&head);
        let card = Card::new();
        list.into_iter().for_each(|p| card.add(&line(app, root, p)));
        root.append(&card.0);
        root.append(&ui::note(note));
    }
}

fn line(app: &Rc<App>, root: &gtk::Box, p: Program) -> gtk::Box {
    let detail = match &p.script {
        // Um script que passou a ser de todos não abre mais: diz por quê.
        Some(s) => autostart::check(s).map_or_else(|e| e, |_| s.display().to_string()),
        None => p.info.description().map(|d| d.to_string()).unwrap_or_default(),
    };
    let p = Rc::new(p);
    let (a, q) = (app.clone(), p.clone());
    let line = switch(&p.name, &detail, p.on, move |on| {
        autostart::set(&a.config, &q, on);
        a.reload();
    });
    line.prepend(&ui::app_image(p.info.icon().as_ref(), px(32)));
    if p.own {
        let trash = ui::icon_button("trash", px(18), &tf!("Tirar {}", p.name), "round");
        let (a, r) = (app.clone(), root.clone());
        trash.connect_clicked(move |_| {
            if let Err(e) = autostart::remove(&a.config, &p) {
                eprintln!("wind-shell: ao iniciar: {e}");
            }
            a.reload();
            fill(&a, &r);
        });
        // Antes da chave.
        trash.insert_before(&line, line.last_child().as_ref());
    }
    line
}

/// A linha que adiciona: um comando, um arquivo ou qualquer aplicativo do menu.
fn create(app: &Rc<App>, root: &gtk::Box) -> gtk::Button {
    let all: Rc<RefCell<Vec<gio::AppInfo>>> = Rc::default();
    let list = all.clone();
    let options = move || {
        let found = apps::all();
        *list.borrow_mut() = found.iter().map(|a| a.info.clone()).collect();
        let first = [tr("Um comando"), tr("Um script do computador")].map(|t| (t.to_string(), false));
        first.into_iter().chain(found.into_iter().map(|a| (a.name, false))).collect()
    };
    let (a, r) = (app.clone(), root.clone());
    choice(Some("plus"), tr("Adicionar"), "", options, move |i| {
        let info = i.checked_sub(2).and_then(|i| all.borrow().get(i).cloned());
        let (a, r) = (a.clone(), r.clone());
        glib::spawn_future_local(async move {
            let done = match info {
                Some(info) => Some(autostart::add_app(&info)),
                None if i == 0 => command().await,
                None => script(&a).await,
            };
            fill(&a, &r);
            if let Some(Err(e)) = done {
                let note = ui::note(&e);
                note.add_css_class("set-warn");
                r.insert_child_after(&note, r.first_child().as_ref());
            }
        });
    })
}

/// O aviso é o mesmo para comando e script, sempre com o que vai rodar à vista.
async fn sure(title: &str, what: &[String]) -> bool {
    let lines = [tr("Vai rodar toda vez que você entrar, com acesso a tudo que é seu. Só adicione se souber o que ele faz.").to_string()];
    dialog::ask("wind-inicio", "alert", title, &lines, what, tr("Adicionar")).await
}

async fn command() -> Option<Result<(), String>> {
    let text = keys::command("startup", tr("Comando ao iniciar"), tr("O que ele deve fazer? Escreva como no terminal.")).await?;
    sure(tr("Adicionar este comando?"), &[text.clone()]).await.then(|| autostart::add_command(&text))
}

async fn script(app: &Rc<App>) -> Option<Result<(), String>> {
    let d = gtk::FileDialog::builder().title(tr("Escolher script")).accept_label(tr("Escolher")).modal(true).build();
    let path: PathBuf = d.open_future(Some(&app.window)).await.ok()?.path()?;
    if let Err(e) = autostart::check(&path) {
        return Some(Err(e));
    }
    let mut what = autostart::preview(&path);
    if what.is_empty() {
        what.push(path.display().to_string());
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    sure(&tf!("Adicionar {}?", name), &what).await.then(|| autostart::add_script(&path))
}
