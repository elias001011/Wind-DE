//! Página Aplicativos: o que está instalado, qual abre cada coisa e o que abre junto com a sessão.

use super::{App, Card, choice, page, parts, startup};
use crate::programs::{self, Installed, Origin};
use crate::ui::{self, px};
use crate::{apps, dialog, space};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let a = app.clone();
    parts(vec![("Instalados", Box::new(installed)), ("Padrões", Box::new(defaults)), ("Ao iniciar", Box::new(move || startup::build(&a)))])
        .upcast()
}

// Qual aplicativo abre cada coisa.

/// Nome, ícone e os tipos de arquivo que mudam juntos. O primeiro tipo diz quais aplicativos servem.
const KINDS: [(&str, &str, &[&str]); 8] = [
    ("Navegador", "globe", &["x-scheme-handler/https", "x-scheme-handler/http", "text/html", "application/xhtml+xml"]),
    ("Email", "mail", &["x-scheme-handler/mailto"]),
    ("Arquivos", "folder", &["inode/directory"]),
    ("Fotos", "image", &["image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp", "image/tiff", "image/avif", "image/svg+xml"]),
    ("Vídeos", "play", &["video/mp4", "video/x-matroska", "video/webm", "video/quicktime", "video/mpeg", "video/x-msvideo", "video/ogg"]),
    (
        "Música",
        "music",
        &["audio/mpeg", "audio/flac", "audio/ogg", "audio/mp4", "audio/x-wav", "audio/x-vorbis+ogg", "audio/x-opus+ogg", "audio/aac"],
    ),
    ("PDF", "file", &["application/pdf"]),
    ("Textos", "text", &["text/plain"]),
];

fn defaults() -> gtk::Widget {
    let root = page();
    let card = Card::new();
    let mut missing = Vec::new();
    for (name, icon, types) in KINDS {
        let all: Vec<gio::AppInfo> = gio::AppInfo::all_for_type(types[0]).into_iter().filter(|a| a.should_show()).collect();
        if all.is_empty() {
            missing.push(if name == "PDF" { name.into() } else { name.to_lowercase() });
            continue;
        }
        let now = Rc::new(RefCell::new(gio::AppInfo::default_for_type(types[0], false)));
        let text = now.borrow().as_ref().map_or("Nenhum".into(), |a| a.display_name().to_string());
        let (list, at) = (all.clone(), now.clone());
        let options = move || {
            let at = at.borrow().as_ref().and_then(|a| a.id());
            list.iter().map(|a| (a.display_name().to_string(), a.id() == at)).collect()
        };
        card.add(&choice(Some(icon), name, &text, options, move |i| {
            let app = &all[i];
            let supported = app.supported_types();
            // Só os tipos que ele diz abrir: um visualizador de PNG pode não saber abrir SVG.
            for t in types.iter().filter(|t| **t == types[0] || supported.iter().any(|s| s == **t)) {
                if let Err(e) = app.set_as_default_for_type(t) {
                    eprintln!("wind-shell: {t}: {e}");
                }
            }
            *now.borrow_mut() = Some(app.clone());
        }));
    }
    if card.0.first_child().is_some() {
        root.append(&card.0);
    }
    if !missing.is_empty() {
        let (last, first) = (missing.pop().unwrap_or_default(), missing.join(", "));
        let list = if first.is_empty() { last } else { format!("{first} e {last}") };
        root.append(&ui::note(&format!("Nada instalado para: {list}.")));
    }
    root.upcast()
}

// Instalados.

struct List {
    rows: gtk::Box,
    known: RefCell<Rc<Installed>>,
    query: RefCell<String>,
    note: gtk::Label,
    busy: Cell<bool>,
}

fn installed() -> gtk::Widget {
    let root = page();
    let entry = gtk::Entry::builder().placeholder_text("Pesquisar aplicativo").css_classes(["set-entry"]).margin_bottom(px(14)).build();
    entry.update_property(&[gtk::accessible::Property::Label("Pesquisar aplicativo")]);
    root.append(&entry);
    let rows = page();
    root.append(&rows);
    let note = ui::note("");
    note.set_visible(false);
    root.append(&note);
    let me = Rc::new(List { rows, known: RefCell::default(), query: RefCell::default(), note, busy: Cell::new(false) });
    let m = me.clone();
    entry.connect_changed(move |e| {
        *m.query.borrow_mut() = e.text().into();
        m.fill();
    });
    me.fill();
    glib::spawn_future_local(async move { me.read().await });
    root.upcast()
}

impl List {
    async fn read(self: &Rc<Self>) {
        if let Ok(i) = gio::spawn_blocking(Installed::read).await {
            *self.known.borrow_mut() = Rc::new(i);
            self.fill();
        }
    }

    fn fill(self: &Rc<Self>) {
        ui::clear(&self.rows);
        let all = apps::all();
        let q = self.query.borrow().clone();
        let shown: Vec<&apps::App> = if q.trim().is_empty() { all.iter().collect() } else { apps::search(&all, &q, 200) };
        if shown.is_empty() {
            return self.rows.append(&ui::note("Nenhum aplicativo com esse nome."));
        }
        let known = self.known.borrow().clone();
        let card = Card::new();
        for a in shown {
            let origin =
                a.info.downcast_ref::<gio_unix::DesktopAppInfo>().and_then(|d| d.filename()).map_or(Origin::Fixed, |f| known.origin(&f));
            let from = match &origin {
                Origin::Apt(_) => "Pacote do sistema",
                Origin::Flatpak { .. } => "Flatpak",
                Origin::Shortcut => "Atalho",
                Origin::Fixed => "",
            };
            let size = space::size(known.bytes(&origin));
            let detail = [from, &size].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
            let end = matches!(origin, Origin::Apt(_) | Origin::Flatpak { .. }).then(|| {
                let b = ui::icon_button("trash", px(18), &format!("Desinstalar {}", a.name), "round");
                b.set_valign(gtk::Align::Center);
                let (me, name, origin) = (self.clone(), a.name.clone(), origin.clone());
                b.connect_clicked(move |_| {
                    let (me, name, origin) = (me.clone(), name.clone(), origin.clone());
                    glib::spawn_future_local(async move { me.remove(&name, origin).await });
                });
                b
            });
            let line = super::row(None, &a.name, &detail, end.as_ref().map(|b| b.upcast_ref()));
            line.add_css_class("set-item");
            line.prepend(&ui::app_image(a.info.icon().as_ref(), px(32)));
            card.add(&line);
        }
        self.rows.append(&card.0);
    }

    fn say(&self, text: &str) {
        self.note.set_label(text);
        self.note.set_visible(!text.is_empty());
    }

    async fn remove(self: &Rc<Self>, name: &str, origin: Origin) {
        if self.busy.replace(true) {
            return;
        }
        let r = self.try_remove(name, origin).await;
        self.busy.set(false);
        self.rows.set_sensitive(true);
        if let Err(e) = r {
            self.say(&e);
        }
    }

    async fn try_remove(self: &Rc<Self>, name: &str, origin: Origin) -> Result<(), String> {
        self.say("");
        let (known, o) = (Installed::clone(&self.known.borrow()), origin.clone());
        let plan = gio::spawn_blocking(move || programs::plan(&known, &o)).await.map_err(|_| "A conta falhou.".to_string());
        let title = format!("Desinstalar {name}?");
        let plan = match plan.and_then(|p| p) {
            Ok(p) => p,
            Err(e) => return Err(format!("{name}: {e}")),
        };
        let mut lines = Vec::new();
        if !plan.others.is_empty() {
            const SHOW: usize = 6;
            let mut list = plan.others.iter().take(SHOW).cloned().collect::<Vec<_>>().join(", ");
            if plan.others.len() > SHOW {
                list += &format!(" e mais {}", plan.others.len() - SHOW);
            }
            lines.push(format!("Também saem: {list}."));
        }
        let freed = space::size(plan.bytes);
        lines.push(if freed.is_empty() {
            "Suas preferências nele ficam guardadas.".into()
        } else {
            format!("Libera {freed}. Suas preferências nele ficam guardadas.")
        });
        if !dialog::ask("wind-desinstalar", "trash", &title, &lines, "Desinstalar").await {
            return Ok(());
        }
        self.rows.set_sensitive(false);
        self.say(&format!("Desinstalando {name}…"));
        match programs::remove(&origin).await {
            Ok(()) => {
                self.say(&format!("{name} foi desinstalado."));
                self.read().await;
            }
            Err(e) if e.is_empty() => self.say(""),
            Err(e) => return Err(e),
        }
        Ok(())
    }
}
