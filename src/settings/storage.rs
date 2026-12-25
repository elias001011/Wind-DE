//! Página Armazenamento: quanto sobra em cada disco, o que ocupa e o que dá para limpar.
//! Nada é apagado sem mostrar a lista antes.

use super::{App, Card, head, page, row, say};
use crate::i18n::tr;
use crate::programs::Installed;
use crate::ui::{self, px};
use crate::{apps, dialog, space, system};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub fn build(_: &Rc<App>) -> gtk::Widget {
    let root = page();
    let stop: Arc<AtomicBool> = Arc::default();
    let body = page();
    root.append(&body);
    let (s, b) = (stop.clone(), body.clone());
    // Refaz a conta cada vez que a página aparece e para no meio se ela sair.
    root.connect_map(move |_| {
        s.store(false, Ordering::Relaxed);
        fill(&b, &s);
    });
    root.connect_unmap(move |_| stop.store(true, Ordering::Relaxed));
    root.upcast()
}

fn fill(root: &gtk::Box, stop: &Arc<AtomicBool>) {
    ui::clear(root);
    let disks = Card::new();
    for d in space::disks() {
        let line = row(Some("disk"), &d.name(), " ", None);
        say(&line, &tf!("{} livres de {}", space::size(d.free), space::size(d.total)));
        let bar = gtk::ProgressBar::builder().fraction(d.used()).css_classes(["set-progress"]).build();
        if d.used() > 0.9 {
            bar.add_css_class("full");
        }
        // A barra fica embaixo do texto da linha.
        if let Some(texts) = line.last_child().and_downcast::<gtk::Box>() {
            texts.append(&bar);
        }
        line.add_css_class("set-item");
        disks.add(&line);
    }
    root.append(&disks.0);

    root.append(&head(tr("O que ocupa")));
    let card = Card::new();
    let line = |icon: &str, title: &str, detail: &str| {
        let value = ui::label(tr("Somando…"), "set-fact");
        card.add(&row(Some(icon), title, detail, Some(value.upcast_ref())));
        value
    };
    let values = [
        line("app", tr("Aplicativos"), tr("Pacotes do sistema e Flatpak")),
        line("gamepad", tr("Jogos"), tr("Steam e a pasta Games")),
        line("folder", tr("Seus arquivos"), tr("O que está à vista na pasta pessoal")),
        line("settings", tr("Dados de aplicativos"), tr("Pastas ocultas: preferências, contas e temporários")),
    ];
    root.append(&card.0);
    let (tx, rx) = async_channel::unbounded();
    let s = stop.clone();
    std::thread::spawn(move || {
        for (i, n) in sums(&s) {
            let _ = tx.send_blocking((i, n));
        }
    });
    glib::spawn_future_local(async move {
        while let Ok((i, n)) = rx.recv().await {
            let v: &gtk::Label = &values[i];
            v.set_label(&if n == 0 { tr("Nada").into() } else { space::size(n) });
        }
    });

    root.append(&head(tr("Limpeza")));
    let clean = page();
    clean.append(&ui::note(tr("Procurando…")));
    root.append(&clean);
    let (root, stop) = (root.downgrade(), stop.clone());
    glib::spawn_future_local(async move {
        let s = stop.clone();
        let Ok(found) = gio::spawn_blocking(move || find(&s)).await else { return };
        ui::clear(&clean);
        if found.is_empty() {
            return clean.append(&ui::note(tr("Nada para limpar agora.")));
        }
        let card = Card::new();
        let note = ui::note("");
        note.set_visible(false);
        for f in found {
            card.add(&clean_row(f, &note, &root, &stop));
        }
        clean.append(&card.0);
        clean.append(&note);
    });
}

/// As quatro somas, uma por vez. Termina antes se a página fechar.
fn sums(stop: &AtomicBool) -> impl Iterator<Item = (usize, u64)> + '_ {
    let home = glib::home_dir();
    let mut sum = space::Sum::new(stop);
    let games = space::games();
    sum.skip(&[glib::user_data_dir().join("Trash"), glib::user_data_dir().join("flatpak")]);
    (0..4).map_while(move |i| {
        let n = match i {
            0 => {
                Installed::read().apt_total()
                    + sum.of("/var/lib/flatpak".as_ref())?
                    + space::Sum::new(stop).of(&glib::user_data_dir().join("flatpak"))?
            }
            1 => {
                let mut n = 0;
                for g in &games {
                    n += sum.of(g)?;
                }
                sum.skip(&games);
                n
            }
            _ => {
                let mut n = 0;
                for f in std::fs::read_dir(&home).into_iter().flatten().flatten() {
                    if f.file_name().to_string_lossy().starts_with('.') == (i == 3) {
                        n += sum.of(&f.path())?;
                    }
                }
                n
            }
        };
        Some((i, n))
    })
}

#[derive(Clone)]
enum What {
    Trash(Vec<PathBuf>),
    Cache,
    Leftovers,
    Flatpak,
}

struct Found {
    what: What,
    icon: &'static str,
    title: &'static str,
    detail: String,
    question: &'static str,
    warning: &'static str,
    list: Vec<String>,
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

fn with_size(text: String, bytes: u64) -> String {
    let s = space::size(bytes);
    if s.is_empty() { text } else { format!("{s}, {text}") }
}

fn find(stop: &AtomicBool) -> Vec<Found> {
    let mut out = Vec::new();
    let trash = space::trash();
    if !trash.is_empty() {
        let mut sum = space::Sum::new(stop);
        let bytes = trash.iter().map_while(|t| sum.of(&t.1)).sum();
        out.push(Found {
            detail: with_size(count(trash.len(), "item", "itens"), bytes),
            list: trash.iter().map(|t| t.0.clone()).collect(),
            what: What::Trash(trash.into_iter().map(|t| t.1).collect()),
            icon: "trash",
            title: tr("Lixeira"),
            question: tr("Esvaziar a lixeira?"),
            warning: tr("Isto apaga de vez e não dá para desfazer."),
        });
    }
    let cache = space::package_cache();
    if !cache.is_empty() {
        out.push(Found {
            what: What::Cache,
            icon: "package",
            title: tr("Pacotes já instalados"),
            detail: with_size(count(cache.len(), tr("arquivo guardado"), tr("arquivos guardados")), cache.iter().map(|c| c.1).sum()),
            question: tr("Apagar os pacotes guardados?"),
            warning: tr("Os programas continuam instalados. O sistema baixa de novo se precisar."),
            list: cache.into_iter().map(|c| c.0).collect(),
        });
    }
    let left = space::leftovers();
    if !left.is_empty() {
        let bytes = Installed::read().apt_sum(&left);
        out.push(Found {
            what: What::Leftovers,
            icon: "layers",
            title: tr("Pacotes sem uso"),
            detail: with_size(count(left.len(), tr("pacote que nada mais usa"), tr("pacotes que nada mais usa")), bytes),
            question: tr("Remover os pacotes sem uso?"),
            warning: tr("Vieram junto com programas que já saíram ou mudaram."),
            list: left,
        });
    }
    let flat = space::unused_flatpaks();
    if !flat.is_empty() {
        out.push(Found {
            what: What::Flatpak,
            icon: "layers",
            title: tr("Peças do Flatpak sem uso"),
            detail: count(flat.len(), tr("peça que nenhum aplicativo usa"), tr("peças que nenhum aplicativo usa")),
            question: tr("Remover as peças sem uso?"),
            warning: tr("Nenhum aplicativo instalado depende delas."),
            list: flat,
        });
    }
    out
}

fn clean_row(f: Found, note: &gtk::Label, root: &glib::WeakRef<gtk::Box>, stop: &Arc<AtomicBool>) -> gtk::Box {
    let b = gtk::Button::builder().label(tr("Limpar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
    b.update_property(&[gtk::accessible::Property::Label(&tf!("Limpar: {}", f.title))]);
    let end = gtk::Box::builder().spacing(px(8)).build();
    if matches!(f.what, What::Trash(_)) && gio::AppInfo::default_for_type("inode/directory", false).is_some() {
        let open = ui::icon_button("folder", px(18), tr("Abrir a lixeira"), "round");
        open.connect_clicked(|_| apps::open_uri("trash:///"));
        end.append(&open);
    }
    end.append(&b);
    let line = row(Some(f.icon), f.title, &f.detail, Some(end.upcast_ref()));
    let f = Rc::new(f);
    let (l, note, root, stop) = (line.clone(), note.clone(), root.clone(), stop.clone());
    b.connect_clicked(move |b| {
        let (f, l, note, root, stop, b) = (f.clone(), l.clone(), note.clone(), root.clone(), stop.clone(), b.clone());
        glib::spawn_future_local(async move {
            b.set_sensitive(false);
            let yes = dialog::ask("wind-limpar", f.icon, f.question, &[f.warning.into()], &f.list, tr("Limpar")).await;
            if yes {
                say(&l, tr("Limpando…"));
                let done = match f.what.clone() {
                    What::Trash(items) => blocking(move || space::empty_trash(&items)).await,
                    What::Cache => system::run(&["limpar", "cache"]).await,
                    What::Leftovers => system::run(&["limpar", "sobras"]).await,
                    What::Flatpak => blocking(space::remove_unused_flatpaks).await,
                };
                match (done, root.upgrade()) {
                    (Ok(()), Some(r)) => fill(&r, &stop),
                    (Err(e), _) => {
                        say(&l, &f.detail);
                        note.set_label(&e);
                        note.set_visible(!e.is_empty());
                    }
                    _ => {}
                }
            }
            b.set_sensitive(true);
        });
    });
    line
}

async fn blocking(f: impl FnOnce() -> Result<(), String> + Send + 'static) -> Result<(), String> {
    gio::spawn_blocking(f).await.unwrap_or_else(|_| Err(tr("Não deu certo.").into()))
}
