//! O indicador que aparece por um instante ao mudar o volume, o brilho ou a luz do teclado pelas teclas, e ao trocar de
//! área de trabalho.
//!
//! Fica embaixo, no meio, por cima até de um jogo em tela cheia, e não recebe cliques. Fora da tela não existe janela
//! nem nada rodando.

use crate::config::Side;
use crate::icon::Icon;
use crate::ui::{self, Rise, px};
use gtk::prelude::*;
use gtk::{cairo, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::time::Duration;

/// Quanto fica na tela depois da última tecla.
const STAY: Duration = Duration::from_millis(1500);
/// Distância da dock, ou da borda da tela sem ela.
const AIR: i32 = 26;
const EDGE: i32 = 64;

struct Parts {
    window: gtk::ApplicationWindow,
    rise: Rise,
    icon: Icon,
    bar: gtk::ProgressBar,
    /// Um ponto para cada área de trabalho.
    dots: gtk::Box,
    text: gtk::Label,
}

pub struct Level {
    app: gtk::Application,
    /// Nasce na primeira tecla.
    parts: OnceCell<Parts>,
    /// Muda a cada tecla, para a contagem recomeçar.
    round: Cell<u32>,
    leaving: Cell<bool>,
}

impl Level {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        Rc::new(Level { app: app.clone(), parts: OnceCell::new(), round: Cell::default(), leaving: Cell::default() })
    }

    /// Mostra um nível de 0 a 1.
    pub fn show(self: &Rc<Self>, icon: &str, value: f64) {
        let value = value.clamp(0.0, 1.0);
        self.present(icon, Some(value), 0, &format!("{}%", (value * 100.0).round()));
    }

    /// Mostra só um recado, como o do microfone.
    pub fn say(self: &Rc<Self>, icon: &str, text: &str) {
        self.present(icon, None, 0, text);
    }

    /// Mostra em qual das áreas de trabalho se está. A primeira é a 1.
    pub fn area(self: &Rc<Self>, now: usize, all: usize) {
        if let Some(p) = self.parts.get() {
            ui::clear(&p.dots);
        }
        self.present("layers", None, all.max(now), &tf!("Área {}", now));
        let Some(p) = self.parts.get() else { return };
        for i in 1..=all.max(now) {
            let dot = gtk::Box::builder().css_classes(["level-dot"]).valign(gtk::Align::Center).build();
            if i == now {
                dot.add_css_class("on");
            }
            p.dots.append(&dot);
        }
    }

    fn present(self: &Rc<Self>, icon: &str, value: Option<f64>, dots: usize, text: &str) {
        let p = self.parts.get_or_init(|| self.build());
        p.icon.set(icon);
        p.bar.set_visible(value.is_some());
        p.dots.set_visible(dots > 0);
        p.bar.set_fraction(value.unwrap_or_default());
        p.text.set_label(text);
        // Com a barra o número guarda o lugar de "100%", para nada andar a cada tecla.
        p.text.set_width_chars(if value.is_some() { 4 } else { -1 });
        p.text.set_xalign(if value.is_some() { 1.0 } else { 0.0 });
        self.round.set(self.round.get() + 1);
        if !p.window.is_visible() {
            place(&p.window);
            p.rise.show_up();
            p.window.present();
            // Os cliques passam para o que está embaixo.
            if let Some(s) = p.window.surface() {
                s.set_input_region(Some(&cairo::Region::create()));
            }
        } else if self.leaving.replace(false) {
            p.rise.settle();
        }
        p.window.set_default_size(-1, -1);
        let (me, mine) = (self.clone(), self.round.get());
        glib::timeout_add_local_once(STAY, move || {
            if me.round.get() == mine {
                me.leave();
            }
        });
    }

    fn leave(self: &Rc<Self>) {
        let Some(p) = self.parts.get() else { return };
        self.leaving.set(true);
        let me = self.clone();
        p.rise.go_away(move || {
            if let (true, Some(p)) = (me.leaving.replace(false), me.parts.get()) {
                p.window.set_visible(false);
                WidgetExt::unrealize(&p.window);
            }
        });
    }

    fn build(&self) -> Parts {
        let window = gtk::ApplicationWindow::builder().application(&self.app).css_classes(["wind-popup"]).resizable(false).build();
        window.init_layer_shell();
        window.set_namespace(Some("wind-nivel"));
        window.set_layer(Layer::Overlay);
        window.set_exclusive_zone(0);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_anchor(Edge::Bottom, true);
        let icon = Icon::new("volume", px(22));
        let bar = gtk::ProgressBar::builder().css_classes(["set-progress", "level-bar"]).valign(gtk::Align::Center).build();
        bar.set_size_request(px(168), -1);
        let dots = gtk::Box::builder().spacing(px(7)).build();
        let text = ui::label("", "level-text");
        let row = gtk::Box::builder().spacing(px(14)).css_classes(["level"]).build();
        row.append(&icon);
        row.append(&bar);
        row.append(&dots);
        row.append(&text);
        let frame = gtk::Box::builder().css_classes(["halo"]).build();
        frame.append(&row);
        let rise = Rise::new(&frame);
        rise.come_from(0, px(20));
        window.set_child(Some(&rise));
        Parts { window, rise, icon, bar, dots, text }
    }
}

/// Acima da dock. Com ela de lado, em cima ou escondida, um pouco acima da borda da tela.
fn place(w: &gtk::ApplicationWindow) {
    let bar = ui::look();
    w.set_monitor(ui::main_monitor().as_ref());
    // A moldura da sombra já afasta um pouco.
    let shade = px(12);
    let under = bar.side == Side::Bottom;
    w.set_margin(
        Edge::Bottom,
        match (under, bar.hide) {
            (true, false) => px(AIR) - shade,
            // Escondida, a dock não guarda lugar, mas pode voltar a qualquer momento.
            (true, true) => ui::bar_thickness() + px(AIR) - shade,
            (false, _) => px(EDGE) - shade,
        },
    );
}
