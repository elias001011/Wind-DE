//! Página Aparência: tema, cor de destaque e plano de fundo.

use super::{App, Card, head, page, switch};
use crate::colors::{ACCENTS, Theme};
use crate::config;
use crate::i18n::tr;
use crate::icon::Icon;
use crate::images;
use crate::ui::px;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::path::{Path, PathBuf};
use std::rc::Rc;

const COLUMNS: i32 = 4;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let look = app.config.get().look.clone();

    root.append(&head(tr("Tema")));
    let themes = gtk::Box::builder().spacing(px(14)).homogeneous(true).build();
    let (light, light_picture) = theme(tr("Claro"), "light");
    let (dark, dark_picture) = theme(tr("Escuro"), "dark");
    dark.set_group(Some(&light));
    themes.append(&light);
    themes.append(&dark);
    root.append(&themes);

    let black = Card::new();
    let a = app.clone();
    let is_black = look.theme != Theme::Dark { black: false };
    black.add(&switch(
        tr("Usar fundo preto absoluto onde suportado"),
        tr("Vale para a Wind. Cada app continua com o tema dele."),
        is_black,
        move |on| a.save("aparencia", "preto_absoluto", if on { "true" } else { "false" }),
    ));
    black.0.add_css_class("set-gap");
    black.0.set_visible(look.theme.is_dark());
    root.append(&black.0);

    if look.theme.is_dark() {
        dark.set_active(true)
    } else {
        light.set_active(true)
    }
    let (a, b) = (app.clone(), black.0.clone());
    light.connect_toggled(move |l| {
        let on = l.is_active();
        b.set_visible(!on);
        // Grava a escolha do preto antes: ela só vale no escuro e não pode se perder no claro.
        let black = !matches!(a.config.get().look.theme, Theme::Dark { black: false });
        a.edit_local("aparencia", |file| {
            if on {
                file.set_string("aparencia", "preto_absoluto", if black { "true" } else { "false" });
            }
            file.set_string("aparencia", "tema", if on { "claro" } else { "escuro" });
        });
    });

    let accents = gtk::Box::builder().spacing(px(5)).valign(gtk::Align::Center).build();
    let mut first: Option<gtk::ToggleButton> = None;
    for c in ACCENTS {
        let dot = gtk::Box::builder().css_classes(["set-dot", c.id]).build();
        let b = gtk::ToggleButton::builder().child(&dot).css_classes(["set-accent"]).tooltip_text(tr(c.name)).build();
        b.update_property(&[gtk::accessible::Property::Label(c.name)]);
        match &first {
            Some(f) => b.set_group(Some(f)),
            None => first = Some(b.clone()),
        }
        b.set_active(c == look.accent);
        let a = app.clone();
        b.connect_clicked(move |_| a.save("aparencia", "destaque", c.id));
        accents.append(&b);
    }
    let card = Card::new();
    card.add(&super::row(None, tr("Cor de destaque"), "", Some(accents.upcast_ref())));
    card.0.add_css_class("set-gap");
    root.append(&card.0);

    // Só letras de texto corrido: as de largura fixa ficam para o terminal.
    let families = gtk::prelude::WidgetExt::pango_context(&root).list_families();
    let mut fonts: Vec<String> = families.iter().filter(|f| !f.is_monospace()).map(|f| f.name().to_string()).collect();
    fonts.retain(|f| !f.contains("Emoji") && !f.contains("Symbol") && *f != config::FONT && !f.starts_with('.'));
    fonts.sort_by_key(|f| crate::apps::fold(f));
    fonts.dedup();
    fonts.insert(0, String::new());
    let shown = |f: &str| if f.is_empty() { tf!("{} (da Wind)", config::FONT) } else { f.to_string() };
    let now = Rc::new(std::cell::RefCell::new(look.font.clone()));
    let (list, n) = (fonts.clone(), now.clone());
    let options = move || list.iter().map(|f| (shown(f), *f == *n.borrow())).collect();
    let a = app.clone();
    let card = Card::new();
    card.add(&super::choice(Some("font"), tr("Fonte"), &shown(&look.font), options, move |i| {
        *now.borrow_mut() = fonts[i].clone();
        a.save("aparencia", "fonte", &fonts[i]);
    }));
    card.add(&super::pick(app, "text", tr("Tamanho do texto"), &config::TEXT, look.text, "aparencia", "texto"));
    root.append(&head(tr("Texto")));
    root.append(&card.0);

    root.append(&head(tr("Plano de fundo")));
    let grid = gtk::Grid::builder().column_homogeneous(true).row_spacing(px(12)).column_spacing(px(12)).build();
    root.append(&grid);
    wallpapers(app, &grid, vec![light_picture, dark_picture]);

    root.append(&head(tr("Tela de bloqueio")));
    let card = Card::new();
    let lock_grid = gtk::Grid::builder().column_homogeneous(true).row_spacing(px(12)).column_spacing(px(12)).build();
    let reset = gtk::Button::builder().label(tr("Usar fundo da área de trabalho")).css_classes(["pill-button"]).build();
    reset.set_sensitive(look.lock_wallpaper.is_some());
    let (a, g, r) = (app.clone(), lock_grid.clone(), reset.downgrade());
    reset.connect_clicked(move |_| {
        a.save("fundo", "bloqueio", "");
        lock_wallpapers(&a, &g, &r);
    });
    card.add(&super::row(None, tr("Plano de fundo"), "", Some(reset.upcast_ref())));
    root.append(&card.0);
    root.append(&lock_grid);
    lock_wallpapers(app, &lock_grid, &reset.downgrade());
    root.upcast()
}

/// Miniatura da tela no tema, sobre o plano de fundo em uso.
fn theme(name: &str, class: &str) -> (gtk::ToggleButton, gtk::Picture) {
    let picture = picture(76);
    let mock = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["set-mock", class])
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let panel = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["mock-panel"]).spacing(px(6)).build();
    panel.append(&gtk::Box::builder().css_classes(["mock-bar"]).build());
    let pair = gtk::Box::builder().spacing(px(8)).homogeneous(true).build();
    for _ in 0..2 {
        pair.append(&gtk::Box::builder().css_classes(["mock-tile"]).hexpand(true).build());
    }
    panel.append(&pair);
    mock.append(&panel);
    mock.append(&gtk::Box::builder().css_classes(["mock-dock"]).halign(gtk::Align::Center).build());
    (super::card_choice(name, &picture, &mock), picture)
}

/// Miniatura do plano de fundo em uso, para os cartões das outras páginas.
pub fn wallpaper(app: &App, width: i32, height: i32) -> gtk::Picture {
    let p = picture(height);
    let (path, weak) = (app.config.get().look.wallpaper.clone(), p.downgrade());
    let k = p.scale_factor().max(1);
    let (w, h) = (px(width) * k, px(height) * k);
    glib::spawn_future_local(async move {
        let image = gio::spawn_blocking(move || images::thumbnail(&path, w, h)).await;
        if let (Ok(Some(t)), Some(p)) = (image, weak.upgrade()) {
            p.set_paintable(Some(&t));
        }
    });
    p
}

fn picture(height: i32) -> gtk::Picture {
    gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).height_request(px(height)).hexpand(true).build()
}

/// Imagens que vêm com a Wind e, se estiver instalado, o pacote do Linux Mint 22.
fn shipped() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in [config::data_file("wallpapers"), "/usr/share/backgrounds/linuxmint-wilma".into()] {
        let mut some: Vec<PathBuf> =
            std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| usable(p)).collect();
        some.sort();
        out.append(&mut some);
    }
    out
}

/// Formatos que o GTK abre sozinho, sem ajudante.
fn usable(p: &Path) -> bool {
    p.extension().is_some_and(|e| ["png", "jpg", "jpeg", "tif", "tiff"].iter().any(|k| e.eq_ignore_ascii_case(k)))
}

fn wallpapers(app: &Rc<App>, grid: &gtk::Grid, previews: Vec<gtk::Picture>) {
    wallpaper_grid(app, grid, previews, "imagem", None);
}

fn lock_wallpapers(app: &Rc<App>, grid: &gtk::Grid, reset: &glib::WeakRef<gtk::Button>) {
    wallpaper_grid(app, grid, vec![], "bloqueio", Some(reset.clone()));
}

fn wallpaper_grid(
    app: &Rc<App>,
    grid: &gtk::Grid,
    previews: Vec<gtk::Picture>,
    key: &'static str,
    reset: Option<glib::WeakRef<gtk::Button>>,
) {
    while let Some(c) = grid.first_child() {
        grid.remove(&c);
    }
    let look = app.config.get().look.clone();
    let now = if key == "imagem" { Some(look.wallpaper.clone()) } else { look.lock_wallpaper.clone() };
    if let Some(b) = reset.as_ref().and_then(glib::WeakRef::upgrade) {
        b.set_sensitive(now.is_some());
    }
    let mut all = shipped();
    if let Some(f) = now.as_ref().filter(|f| !all.contains(f) && f.is_file()) {
        all.push(f.clone());
    }
    let place = |w: &gtk::Widget, i: usize| grid.attach(w, i as i32 % COLUMNS, i as i32 / COLUMNS, 1, 1);
    let mut first: Option<gtk::ToggleButton> = None;
    let mut jobs = Vec::new();
    for (i, file) in all.iter().enumerate() {
        let pic = picture(94);
        let b = gtk::ToggleButton::builder().child(&pic).css_classes(["set-wall"]).overflow(gtk::Overflow::Hidden).build();
        let name = file.file_stem().unwrap_or_default().to_string_lossy().replace(['_', '-'], " ");
        b.set_tooltip_text(Some(&name));
        b.update_property(&[gtk::accessible::Property::Label(&name)]);
        match &first {
            Some(f) => b.set_group(Some(f)),
            None => first = Some(b.clone()),
        }
        b.set_active(Some(file) == now.as_ref());
        let (a, f, p, views, r) = (app.clone(), file.clone(), pic.clone(), previews.clone(), reset.clone());
        b.connect_clicked(move |_| {
            a.save("fundo", key, &f.to_string_lossy());
            if let Some(b) = r.as_ref().and_then(glib::WeakRef::upgrade) {
                b.set_sensitive(true);
            }
            views.iter().for_each(|v| v.set_paintable(p.paintable().as_ref()));
        });
        place(b.upcast_ref(), i);
        let targets = if Some(file) == now.as_ref() { [vec![pic], previews.clone()].concat() } else { vec![pic] };
        jobs.push((file.clone(), targets));
    }

    let plus = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(9)).valign(gtk::Align::Center).build();
    plus.append(&Icon::new("plus", px(23)));
    plus.append(&gtk::Label::builder().label(tr("Escolher imagem")).wrap(true).justify(gtk::Justification::Center).build());
    let b = gtk::Button::builder().child(&plus).css_classes(["set-plus"]).height_request(px(94)).build();
    let (a, g) = (app.clone(), grid.clone());
    b.connect_clicked(move |_| {
        let (a, g, views, reset) = (a.clone(), g.clone(), previews.clone(), reset.clone());
        glib::spawn_future_local(async move {
            if let Some(f) = ask_file(&a.window).await {
                a.save("fundo", key, &f.to_string_lossy());
                wallpaper_grid(&a, &g, views, key, reset);
            }
        });
    });
    place(b.upcast_ref(), all.len());
    // Com poucas imagens, as colunas continuam do mesmo tamanho.
    for i in 0..COLUMNS {
        grid.attach(&gtk::Box::builder().hexpand(true).build(), i, 1000, 1, 1);
    }

    // As fotos grandes demoram a abrir: uma de cada vez, fora da interface.
    let (w, h, k) = (px(290), px(94), app.window.scale_factor());
    glib::spawn_future_local(async move {
        for (file, targets) in jobs {
            let made = gio::spawn_blocking(move || images::thumbnail(&file, w * k, h * k)).await.ok().flatten();
            let Some(t) = made else { continue };
            targets.iter().for_each(|p| p.set_paintable(Some(&t)));
        }
    });
}

async fn ask_file(parent: &gtk::ApplicationWindow) -> Option<PathBuf> {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(tr("Imagens")));
    for t in ["image/png", "image/jpeg", "image/tiff"] {
        filter.add_mime_type(t);
    }
    let list = gio::ListStore::new::<gtk::FileFilter>();
    list.append(&filter);
    let d = gtk::FileDialog::builder().title(tr("Escolher imagem")).accept_label(tr("Usar")).filters(&list).modal(true).build();
    if let Some(p) = glib::user_special_dir(glib::UserDirectory::Pictures) {
        d.set_initial_folder(Some(&gio::File::for_path(p)));
    }
    let path = d.open_future(Some(parent)).await.ok()?.path()?;
    let check = path.clone();
    gio::spawn_blocking(move || images::wallpaper_texture(&check).is_some()).await.ok()?.then_some(path)
}
