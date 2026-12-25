//! Wind: dock, menu iniciar, ilha do sistema e papel de parede em um processo só.

mod apps;
mod audio;
mod bt;
mod bus;
mod clock;
mod config;
mod dock;
mod files;
mod icon;
mod island;
mod menu;
mod net;
mod power;
mod ui;
mod wl;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

const ID: &str = "io.github.elias001011.Wind";
const HELP: &str = "Uso: wind-shell [comando]

Sem comando, inicia a interface. Com a interface aberta:
  menu           abre ou fecha o menu iniciar
  painel         abre ou fecha o painel do sistema
  captura        salva uma imagem da tela inteira
  captura-area   salva uma imagem da área escolhida";

fn main() -> glib::ExitCode {
    let arg = std::env::args().nth(1);
    let command = match arg.as_deref() {
        None => None,
        Some(c @ ("menu" | "painel" | "captura" | "captura-area")) => Some(c),
        Some("--version") => {
            println!("wind-shell {}", env!("CARGO_PKG_VERSION"));
            return glib::ExitCode::SUCCESS;
        }
        Some(o) => {
            println!("{HELP}");
            return if o == "--help" || o == "-h" { glib::ExitCode::SUCCESS } else { glib::ExitCode::FAILURE };
        }
    };
    if let Some(c) = command {
        return send(c);
    }

    // Blocos grandes de memória (imagens) voltam ao sistema assim que são soltos.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 256 * 1024);
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }

    // Desenho pelo processador: a interface é pequena e assim a placa de vídeo fica livre para os jogos.
    // Sem portais: a interface não precisa deles, e assim eles só sobem se um aplicativo pedir.
    for (key, value) in apps::OWN_ENV {
        if std::env::var_os(key).is_none() {
            // Seguro: ainda não existe nenhuma outra thread.
            unsafe { std::env::set_var(key, value) };
        }
    }
    glib::set_prgname(Some("wind-shell"));

    let app = gtk::Application::builder().application_id(ID).build();
    app.connect_startup(start);
    app.connect_activate(|_| {});
    app.run_with_args::<&str>(&[])
}

/// Entrega o comando para a interface que já está rodando, sem abrir o GTK de novo.
fn send(command: &str) -> glib::ExitCode {
    let path = format!("/{}", ID.replace('.', "/"));
    let call = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).and_then(|c| {
        let args = (command, Vec::<glib::Variant>::new(), std::collections::HashMap::<String, glib::Variant>::new()).to_variant();
        c.call_sync(
            Some(ID),
            &path,
            "org.gtk.Actions",
            "Activate",
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            2000,
            gio::Cancellable::NONE,
        )
    });
    match call {
        Ok(_) => glib::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wind-shell: a interface não está aberta ({e})");
            glib::ExitCode::FAILURE
        }
    }
}

/// Usa o tema de ícones escolhido pela pessoa e acompanha se ele mudar.
fn follow_icon_theme() -> Option<gio::Settings> {
    const SCHEMA: &str = "org.gnome.desktop.interface";
    gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    let settings = gio::Settings::new(SCHEMA);
    let apply = |s: &gio::Settings| {
        if let Some(g) = gtk::Settings::default() {
            g.set_gtk_icon_theme_name(Some(&s.string("icon-theme")));
            g.set_gtk_enable_animations(s.boolean("enable-animations"));
        }
    };
    apply(&settings);
    settings.connect_changed(None, move |s, _| apply(s));
    Some(settings)
}

fn start(app: &gtk::Application) {
    let Some(display) = gdk::Display::default() else {
        eprintln!("wind-shell: nenhuma tela Wayland encontrada");
        std::process::exit(1);
    };
    if !gtk4_layer_shell::is_supported() {
        eprintln!("wind-shell: este compositor não aceita barras (layer-shell); use dentro do labwc");
        std::process::exit(1);
    }
    let css = gtk::CssProvider::new();
    let config = config::Config::load();
    css.load_from_string(&format!("{}{}", config.get().theme.colors(), include_str!("../data/style.css")));
    gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

    // Sem "hinting": em letra pequena ele apagava o pingo do i e o topo do f.
    if let Some(s) = gtk::Settings::default() {
        s.set_property("gtk-font-rendering", gtk::FontRendering::Manual);
        s.set_gtk_xft_antialias(1);
        s.set_gtk_xft_hinting(0);
        s.set_gtk_xft_hintstyle(Some("hintnone"));
    }
    let icons = follow_icon_theme();

    let clock = clock::Clock::default();
    let windows = wl::start(config.get().wallpaper.clone());
    let dock = dock::Dock::new(app, config.clone());
    dock.listen(windows);
    let apps_watch = dock::watch_apps(&dock);
    let island = island::Island::new(app, &clock);
    clock.sync();

    // O menu nasce no primeiro uso, para a sessão começar mais leve.
    let menu: Rc<RefCell<Option<Rc<menu::Menu>>>> = Rc::default();
    let toggle_menu = {
        let (menu, app, dock, island) = (menu.clone(), app.clone(), dock.clone(), island.clone());
        Rc::new(move || {
            let existing = menu.borrow().clone();
            let m = existing.unwrap_or_else(|| {
                let m = menu::Menu::new(&app, config.clone(), dock.clone(), &clock);
                let start = dock.start.clone();
                m.popup.on_change(move |open| start.set_active(open));
                *menu.borrow_mut() = Some(m.clone());
                m
            });
            island.popup.close();
            m.popup.toggle();
        })
    };
    let toggle_panel = {
        let (menu, island) = (menu.clone(), island.clone());
        Rc::new(move || {
            if let Some(m) = menu.borrow().clone() {
                m.popup.close();
            }
            island.popup.toggle();
        })
    };

    let t = toggle_menu.clone();
    dock.start.connect_clicked(move |b| {
        b.set_active(false);
        t();
    });
    let t = toggle_panel.clone();
    island.button.connect_clicked(move |b| {
        b.set_active(false);
        t();
    });
    let b = island.button.clone();
    island.popup.on_change(move |open| b.set_active(open));

    let i = island.clone();
    let shot = move |area: bool| {
        let i = i.clone();
        move || i.capture(area)
    };
    for (name, f) in [
        ("menu", Box::new(move || toggle_menu()) as Box<dyn Fn()>),
        ("painel", Box::new(move || toggle_panel())),
        ("captura", Box::new(shot(false))),
        ("captura-area", Box::new(shot(true))),
    ] {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        app.add_action(&a);
    }

    // Se o monitor desliga e volta, as barras são recolocadas.
    let bars = [dock.window.clone(), island.window.clone()];
    for w in &bars {
        w.connect_close_request(|w| {
            w.set_visible(false);
            glib::Propagation::Stop
        });
        w.present();
    }
    display.monitors().connect_items_changed(move |m, _, _, _| {
        if m.n_items() > 0 {
            for w in &bars {
                w.set_visible(false);
                w.present();
            }
        }
    });

    // Vive enquanto a sessão existir, mesmo sem nenhuma janela visível.
    std::mem::forget(app.hold());
    std::mem::forget((dock, island, apps_watch, icons));
}
