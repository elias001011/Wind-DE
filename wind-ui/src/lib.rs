//! Peças visuais da Wind: cores, letra, ícones, linhas, blocos, chaves, perguntas e tradução.
//!
//! `examples/pecas.rs` mostra as peças em uso. Um programa à parte fica com a cara da Wind assim:
//!
//! ```no_run
//! use gtk::prelude::*;
//! use wind_ui::{i18n::tr, pieces, style::px, window};
//!
//! wind_ui::start(""); // ou include_str!("../idiomas/en.po")
//! let app = gtk::Application::builder().application_id("io.github.exemplo.App").build();
//! wind_ui::follow(&app);
//! app.connect_activate(|app| {
//!     let page = pieces::page();
//!     page.append(&pieces::head(tr("Fechar")));
//!     let card = pieces::Card::new();
//!     card.add(&pieces::switch("Uma chave", "O que ela faz.", true, |on| println!("{on}")));
//!     page.append(&card.0);
//!     let w = window::new(app, "Exemplo", (px(640), px(480)));
//!     w.set_child(Some(&window::page(&w, "Exemplo", &page)));
//!     w.present();
//! });
//! app.run();
//! ```

pub mod clamp;
pub mod colors;
pub mod config;
pub mod dialog;
#[macro_use]
pub mod i18n;
pub mod icon;
pub mod icons;
pub mod pieces;
pub mod rise;
pub mod style;
pub mod window;

use gtk::gio;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static CHANGED: RefCell<Vec<Rc<dyn Fn()>>> = const { RefCell::new(Vec::new()) };
}

/// Primeira linha do programa, antes de abrir o GTK. `english` é a tradução dele, no formato de `idiomas/en.po`.
pub fn start(english: &'static str) {
    i18n::load(english);
    style::own_env();
}

/// Aplica a aparência que a pessoa escolheu nas Configurações e acompanha se ela mudar com o programa aberto.
/// A interface e as configurações não usam: elas mesmas sabem quando algo muda.
pub fn follow(app: &gtk::Application) {
    app.connect_startup(|_| {
        let Some(display) = gtk::gdk::Display::default() else { return };
        style::style(&display, &config::look(None));
        let settings = icons::follow(|| config::look(None));
        let file = gio::File::for_path(config::path());
        let watch = file.monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE);
        if let Ok(w) = &watch {
            w.connect_changed(move |_, _, _, event| {
                if event == gio::FileMonitorEvent::Changed {
                    // Uma gravação chega em vários avisos; o que vale é o do fim.
                    return;
                }
                let look = config::look(None);
                style::recolor(&look);
                if let Some(s) = &settings {
                    icons::apply(s, &look);
                }
                let all = CHANGED.with_borrow(|all| all.clone());
                all.iter().for_each(|f| f());
            });
        }
        // Vale enquanto o programa estiver aberto.
        std::mem::forget(watch);
    });
}

/// Chama `f` quando a pessoa muda algo nas Configurações.
pub fn on_change(f: impl Fn() + 'static) {
    CHANGED.with_borrow_mut(|all| all.push(Rc::new(f)));
}
