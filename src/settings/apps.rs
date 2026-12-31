//! Página Aplicativos: o que está instalado, qual abre cada coisa e o que abre junto com a sessão.

use super::{App, Card, choice, flatpaks, page, parts, startup};
use crate::i18n::tr;
use crate::programs::{Installed, Origin};
use crate::ui::{self, px};
use crate::{apps, space, uninstall};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    // O programa que abre os de Windows tira os atalhos de quem já foi apagado. Sem ele instalado, nada acontece.
    glib::spawn_future_local(async {
        if let Some(p) = glib::find_program_in_path("windos-windows")
            && let Ok(p) = gio::Subprocess::newv(&[p.as_os_str(), std::ffi::OsStr::new("arrumar")], gio::SubprocessFlags::NONE)
        {
            let _ = p.wait_future().await;
        }
    });
    let a = app.clone();
    let mut tabs: Vec<(&'static str, Box<dyn Fn() -> gtk::Widget>)> = vec![
        (tr("Instalados"), Box::new(installed)),
        (tr("Padrões"), Box::new(defaults)),
        (tr("Ao iniciar"), Box::new(move || startup::build(&a))),
    ];
    if glib::find_program_in_path("flatpak").is_some() {
        tabs.push((tr("Permissões"), Box::new(flatpaks::build)));
    }
    parts(tabs).upcast()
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
            missing.push(if name == "PDF" { name.into() } else { tr(name).to_lowercase() });
            continue;
        }
        let now = Rc::new(RefCell::new(gio::AppInfo::default_for_type(types[0], false)));
        let text = now.borrow().as_ref().map_or(tr("Nenhum").into(), |a| a.display_name().to_string());
        let (list, at) = (all.clone(), now.clone());
        let options = move || {
            let at = at.borrow().as_ref().and_then(|a| a.id());
            list.iter().map(|a| (a.display_name().to_string(), a.id() == at)).collect()
        };
        card.add(&choice(Some(icon), tr(name), &text, options, move |i| {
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
        let list = if first.is_empty() { last } else { tf!("{} e {}", first, last) };
        root.append(&ui::note(&tf!("Nada instalado para: {}.", list)));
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
    let entry = gtk::Entry::builder().placeholder_text(tr("Pesquisar aplicativo")).css_classes(["set-entry"]).margin_bottom(px(14)).build();
    entry.update_property(&[gtk::accessible::Property::Label(tr("Pesquisar aplicativo"))]);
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
            return self.rows.append(&ui::note(tr("Nenhum aplicativo com esse nome.")));
        }
        let known = self.known.borrow().clone();
        let card = Card::new();
        for a in shown {
            let file = a.info.downcast_ref::<gio_unix::DesktopAppInfo>().and_then(|d| d.filename());
            let origin = file.as_ref().map_or(Origin::Fixed, |f| known.origin(f));
            let from = match &origin {
                Origin::Apt(_) => tr("Pacote do sistema"),
                Origin::Flatpak { .. } => "Flatpak",
                Origin::Local(_) => tr("Baixado"),
                Origin::Shortcut => tr("Atalho"),
                Origin::Fixed => "",
            };
            let size = space::size(known.bytes(&origin));
            let detail = [from, &size].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
            let goes = match &origin {
                Origin::Local(l) => l.remove.is_some(),
                o => matches!(o, Origin::Apt(_) | Origin::Flatpak { .. }),
            };
            let end = file.filter(|_| goes).map(|file| {
                let b = ui::icon_button("trash", px(18), &tf!("Desinstalar {}", a.name), "round");
                b.set_valign(gtk::Align::Center);
                let (me, name) = (self.clone(), a.name.clone());
                b.connect_clicked(move |_| {
                    let (me, name, file) = (me.clone(), name.clone(), file.clone());
                    glib::spawn_future_local(async move { me.remove(&name, file).await });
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

    async fn remove(self: &Rc<Self>, name: &str, file: PathBuf) {
        if self.busy.replace(true) {
            return;
        }
        self.say("");
        let known = Installed::clone(&self.known.borrow());
        let going = || {
            self.rows.set_sensitive(false);
            self.say(&tf!("Desinstalando {}…", name));
        };
        match uninstall::run(name, file, Some(known), going).await {
            Ok(true) => {
                self.say(&tf!("{} foi desinstalado.", name));
                self.read().await;
            }
            Ok(false) => {}
            Err(e) => self.say(&e),
        }
        self.busy.set(false);
        self.rows.set_sensitive(true);
    }
}
