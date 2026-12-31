//! Onde a dock e a ilha ficam: flutuando ou em uma barra só, em qualquer lado, e escondidas ou não.

use crate::config::Bar;
use crate::dock::Dock;
use crate::island::Island;
use crate::opening::Opening;
use crate::quick::QuickKeys;
use crate::ui::{self, Seat, px};
use crate::wl::{self, Commands};
use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// Tempo da animação de esconder (style.css, `.away`) e espera depois que o mouse sai.
const SLIDE: Duration = Duration::from_millis(100);
const LEAVE: Duration = Duration::from_millis(450);
/// A mesma espera quando quem chega é uma janela.
const REACHED: Duration = Duration::from_millis(60);
/// Espera depois que as janelas saem de perto, para uma troca de janela não fazer as barras piscarem.
const CLEAR: Duration = Duration::from_millis(120);

pub struct Bars {
    dock: Rc<Dock>,
    island: Rc<Island>,
    quick: Rc<QuickKeys>,
    /// Faixa fina na borda que traz as barras de volta. Só existe na tela com "ocultar" ligado.
    border: gtk::ApplicationWindow,
    /// O tempo da gravação em andamento, ao lado da ilha.
    record: gtk::Box,
    shown: Cell<bool>,
    screen: Commands,
    /// Onde o compositor está vigiando as janelas. Só com "ocultar" ligado.
    watched: RefCell<Option<wl::Spots>>,
    /// Uma janela está em cima das barras: diz a vigia ou, para as janelas transparentes, a lista de janelas.
    covered: Cell<bool>,
    maximized: Cell<bool>,
    /// O mouse está em cima da dock, da ilha, do botão de atalhos ou da faixa da borda.
    over: [Cell<bool>; 4],
    /// Muda a cada pedido, para uma espera antiga não valer.
    round: Cell<u32>,
}

impl Bars {
    pub fn new(
        app: &gtk::Application,
        dock: Rc<Dock>,
        island: Rc<Island>,
        quick: Rc<QuickKeys>,
        record: gtk::Box,
        screen: Commands,
    ) -> Rc<Self> {
        let border = gtk::ApplicationWindow::builder().application(app).css_classes(["wind-bar", "wind-border"]).build();
        // Sem tamanho próprio, o GTK faria uma faixa de 200 px.
        border.set_default_size(2, 2);
        border.init_layer_shell();
        border.set_namespace(Some("wind-borda"));
        border.set_layer(Layer::Top);
        border.set_keyboard_mode(KeyboardMode::None);
        border.set_exclusive_zone(-1);
        border.set_child(Some(&gtk::Box::builder().width_request(2).height_request(2).build()));

        let me = Rc::new(Bars {
            dock,
            island,
            quick,
            border,
            record,
            shown: Cell::new(true),
            screen,
            watched: RefCell::default(),
            covered: Cell::default(),
            maximized: Cell::default(),
            over: Default::default(),
            round: Cell::default(),
        });
        for (i, w) in [&me.dock.window, &me.island.window, &me.quick.window, &me.border].into_iter().enumerate() {
            w.connect_close_request(|w| {
                w.set_visible(false);
                glib::Propagation::Stop
            });
            let motion = gtk::EventControllerMotion::new();
            let weak = Rc::downgrade(&me);
            motion.connect_enter(move |_, _, _| {
                if let Some(me) = weak.upgrade() {
                    me.over[i].set(true);
                    me.show();
                }
            });
            let weak = Rc::downgrade(&me);
            motion.connect_leave(move |_| {
                if let Some(me) = weak.upgrade() {
                    me.over[i].set(false);
                    me.leave();
                }
            });
            w.add_controller(motion);
        }
        let weak = Rc::downgrade(&me);
        me.record.connect_visible_notify(move |r| {
            // O tamanho da dock muda com os aplicativos abertos: decide o lugar na hora.
            if let Some(me) = weak.upgrade().filter(|_| r.is_visible()) {
                me.place_record();
            }
        });
        // Aplicativos que abrem durante a gravação alargam a dock, e ela não pode passar por cima do tempo.
        let weak = Rc::downgrade(&me);
        me.dock.window.connect_realize(move |w| {
            let weak = weak.clone();
            let check = move |_: &gdk::Surface| {
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(me) = weak.upgrade().filter(|m| m.record.is_visible() && !m.record_fits()) {
                        me.place_record();
                    }
                });
            };
            if let Some(s) = w.surface() {
                s.connect_width_notify(check);
            }
        });
        let weak = Rc::downgrade(&me);
        ui::on_busy(move || {
            if let Some(me) = weak.upgrade() {
                if ui::busy() { me.show() } else { me.leave() }
            }
        });
        let weak = Rc::downgrade(&me);
        *me.dock.on_cover.borrow_mut() = Some(Box::new(move |on| {
            if let Some(me) = weak.upgrade() {
                me.covered.set(on);
                me.follow();
            }
        }));
        let weak = Rc::downgrade(&me);
        me.dock.on_windows(move || {
            if let Some(me) = weak.upgrade().filter(|_| ui::look().hide) {
                // Com outro aplicativo aberto a dock muda de comprimento.
                me.watch();
                let before = me.maximized.replace(me.has_maximized());
                if before != me.maximized.get() {
                    me.follow();
                }
            }
        });
        me
    }

    /// Monta tudo de novo para uma aparência.
    pub fn arrange(self: &Rc<Self>, look: Bar) {
        ui::set_look(look);
        let (dock, island) = (&self.dock, &self.island);
        let axis = ui::axis();
        for w in [&dock.window, &island.window, &self.quick.window, &self.border] {
            w.set_visible(false);
        }
        for shell in self.shells() {
            ui::clear(shell);
            shell.set_orientation(axis);
        }
        island.lay();
        let side = match look.side.vertical() {
            true => "vertical",
            false => "horizontal",
        };
        for (pill, name) in [(&dock.pill, "dock"), (&island.pill, "island"), (&self.quick.pill, "island")] {
            pill.set_css_classes(&["pill", name, side]);
            let (w, h) = if look.side.vertical() { (ui::bar_thickness(), -1) } else { (-1, ui::bar_thickness()) };
            pill.set_size_request(w, h);
        }

        dock.shell.append(&dock.pill);
        if look.full {
            let space = gtk::Box::builder().hexpand(!look.side.vertical()).vexpand(look.side.vertical()).build();
            dock.shell.append(&space);
            dock.shell.append(&self.quick.pill);
            dock.shell.append(&island.pill);
        } else {
            island.shell.append(&island.pill);
            self.quick.shell.append(&self.quick.pill);
        }
        let away = away_class(look);
        for shell in self.shells() {
            shell.set_css_classes(&[if look.full { "bar-full" } else { "bar-loose" }, away]);
            if look.floating_full { shell.add_css_class("bar-floating-full"); }
            shell.remove_css_class("away");
        }

        self.share();
        self.place_record();

        ui::place_bar(&dock.window, Seat::Middle);
        ui::place_bar(&island.window, Seat::End);
        ui::place_bar(&self.quick.window, Seat::Start);
        for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            self.border.set_anchor(e, dock.window.is_anchor(e));
        }
        let (a, b) = if look.side.vertical() { (Edge::Top, Edge::Bottom) } else { (Edge::Left, Edge::Right) };
        self.border.set_monitor(ui::main_monitor().as_ref());
        self.border.set_anchor(a, true);
        self.border.set_anchor(b, true);

        self.shown.set(true);
        self.maximized.set(look.hide && self.has_maximized());
        self.present();
        self.watch();
        self.leave();
    }

    /// Divide o comprimento da tela entre a dock, a ilha e o botão de atalhos.
    fn share(&self) {
        let (look, axis) = (ui::look(), ui::axis());
        let screen = bar_size();
        let length = if look.side.vertical() { screen.1 } else { screen.0 };
        // A bandeja pode aparecer depois: conta com ela.
        let island = self.island.pill.measure(axis, -1).1 + ui::bar_px(44);
        // Dos dois lados da dock o espaço é o mesmo: os atalhos usam o que a ilha já toma ou um sexto da tela.
        self.quick.lay(island.max(length / 6));
        let quick = if self.quick.on() { self.quick.pill.measure(axis, -1).1 } else { 0 };
        let start = ui::bar_px(20 + 54 * (i32::from(look.start) + i32::from(look.areas)));
        let taken = if look.full { island + quick + px(24) } else { 2 * (island.max(quick) + px(24)) };
        self.dock.lay(length - taken - start - if look.floating_full { 24 } else { 0 });
    }

    /// Os atalhos marcados mudaram: refaz só o que depende deles.
    pub fn refresh_quick(&self) {
        if !self.quick.on() || !self.quick.stale() {
            return;
        }
        self.share();
        self.place_record();
        for w in self.windows() {
            ui::fit_bar(&w);
        }
        self.watch();
    }

    fn shells(&self) -> [&gtk::Box; 3] {
        [&self.dock.shell, &self.island.shell, &self.quick.shell]
    }

    /// Uma janela maximizada chega às barras mesmo que seja transparente e o compositor não a conte como coberta.
    fn has_maximized(&self) -> bool {
        let home = monitor().and_then(|m| m.connector()).unwrap_or_default();
        self.dock
            .all_windows()
            .iter()
            .any(|(id, _, w)| (w.maximized || w.fullscreen) && !w.minimized && w.output == home && self.dock.places.here(*id))
    }

    /// Pede ao compositor para avisar quando uma janela chegar às barras.
    fn watch(&self) {
        let long = |w: &gtk::Box| w.measure(ui::axis(), -1).1 - 2 * ui::SHADE;
        let spots = monitor().filter(|_| ui::look().hide).map(|m| wl::Spots {
            output: m.connector().unwrap_or_default().into(),
            points: ui::reach(
                (m.geometry().width(), m.geometry().height()),
                long(&self.dock.pill),
                long(&self.island.pill),
                if self.quick.on() { long(&self.quick.pill) } else { 0 },
            ),
        });
        if *self.watched.borrow() != spots {
            self.watched.replace(spots.clone());
            self.covered.set(false);
            self.screen.send(wl::Command::Watch(spots));
        }
    }

    /// As janelas chegaram às barras ou saíram de perto delas.
    fn follow(self: &Rc<Self>) {
        if self.taken() {
            return self.leave_in(REACHED);
        }
        self.round.set(self.round.get() + 1);
        let (me, mine) = (self.clone(), self.round.get());
        glib::timeout_add_local_once(CLEAR, move || {
            if me.round.get() == mine {
                me.show();
            }
        });
    }

    /// Há uma janela no lugar das barras?
    fn taken(&self) -> bool {
        self.covered.get() || self.maximized.get()
    }

    /// O tempo da gravação cabe entre a dock e a ilha, com 8 px de cada lado?
    fn beside(&self) -> bool {
        let axis = gtk::Orientation::Horizontal;
        // Cada peça já conta as margens da sombra, de 10 px, e a ilha fica a uma delas da borda.
        let long = |w: &gtk::Box| w.measure(axis, -1).1 - 20;
        let screen = bar_size().0;
        let free = (screen - long(&self.dock.pill)) / 2 - long(&self.island.pill) - px(12);
        // Com horas de gravação o texto fica mais largo.
        free >= ui::bar_px(160) + px(16)
    }

    /// O lugar de agora ainda é o certo?
    fn record_fits(&self) -> bool {
        let look = ui::look();
        look.full || look.side.vertical() || self.beside() == self.record.has_css_class("along")
    }

    /// Põe o tempo da gravação antes da ilha ou, se ali não couber, para dentro da tela.
    fn place_record(&self) {
        let (look, axis) = (ui::look(), ui::axis());
        let shell = if look.full { &self.dock.shell } else { &self.island.shell };
        self.record.unparent();
        let vertical = look.side.vertical();
        let screen = bar_size();
        let long = |w: &gtk::Box| w.measure(axis, -1).1;
        // Em uma barra em pé ele fica deitado, ao lado dela.
        let along = look.full || (!vertical && self.beside());
        let lying = !vertical || !along;
        self.record.set_orientation(if lying { gtk::Orientation::Horizontal } else { gtk::Orientation::Vertical });
        self.record.set_css_classes(&[
            "pill",
            "record",
            if lying { "horizontal" } else { "vertical" },
            if along { "along" } else { "across" },
        ]);
        // Na barra inteira ele divide o espaço com todos: apertado, fica só o botão de parar.
        let quick = if self.quick.on() { long(&self.quick.pill) } else { 0 };
        let left = if vertical { screen.1 } else { screen.0 } - long(&self.dock.pill) - long(&self.island.pill) - quick;
        let mut child = self.record.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            c.set_visible(child.is_none() || !look.full || left >= ui::bar_px(150));
        }
        let (w, h) = if lying { (-1, ui::bar_thickness()) } else { (ui::bar_thickness(), -1) };
        self.record.set_size_request(w, h);
        shell.set_orientation(match (along, axis) {
            (true, axis) => axis,
            (false, gtk::Orientation::Horizontal) => gtk::Orientation::Vertical,
            (false, _) => gtk::Orientation::Horizontal,
        });
        // Fora da linha da ilha, ele encosta nela e não estica com a sobra da janela.
        use crate::config::Side;
        let (h, v) = match (along, look.side) {
            (true, _) => (gtk::Align::Fill, gtk::Align::Fill),
            (_, Side::Bottom) => (gtk::Align::End, gtk::Align::End),
            (_, Side::Top) => (gtk::Align::End, gtk::Align::Start),
            (_, Side::Left) => (gtk::Align::Start, gtk::Align::End),
            (_, Side::Right) => (gtk::Align::End, gtk::Align::End),
        };
        self.record.set_halign(h);
        self.record.set_valign(v);
        // A ilha fica sempre encostada na borda.
        if !along && matches!(look.side, Side::Top | Side::Left) {
            shell.append(&self.record);
        } else {
            let before = self.island.pill.prev_sibling();
            shell.insert_child_after(&self.record, before.as_ref());
        }
    }

    /// Toca a abertura das barras. Quem as usa durante ela não espera nada.
    pub fn open(&self) {
        for w in self.windows() {
            if let Some(o) = w.child().and_downcast::<Opening>() {
                o.play();
            }
        }
    }

    fn windows(&self) -> Vec<gtk::ApplicationWindow> {
        let mut out = vec![self.dock.window.clone()];
        if !ui::look().full {
            out.push(self.island.window.clone());
            if self.quick.on() {
                out.push(self.quick.window.clone());
            }
        }
        out
    }

    /// Põe as janelas na tela, também depois de um monitor sair e voltar.
    pub fn present(&self) {
        if gdk::Display::default().is_none_or(|d| d.monitors().n_items() == 0) {
            return;
        }
        for w in self.windows() {
            w.set_visible(false);
            // O tamanho muda com o lado e com o estilo: começa do zero.
            WidgetExt::unrealize(&w);
            ui::fit_bar(&w);
            if self.shown.get() {
                w.present();
            }
        }
        self.border.set_visible(false);
        if ui::look().hide {
            self.border.present();
        }
    }

    /// Um monitor saiu ou voltou: o que estava sendo vigiado pode não existir mais.
    pub fn watch_again(&self) {
        self.watched.replace(None);
        self.watch();
    }

    /// Põe as barras por cima da tela de áreas, que ocupa tudo.
    pub fn above(&self, on: bool) {
        for w in [&self.dock.window, &self.island.window, &self.quick.window, &self.border] {
            w.set_layer(if on { Layer::Overlay } else { Layer::Top });
        }
    }

    fn show(&self) {
        self.round.set(self.round.get() + 1);
        if !ui::look().hide || self.shown.replace(true) {
            return;
        }
        for shell in self.shells() {
            shell.add_css_class("away");
        }
        self.windows().iter().for_each(|w| w.present());
        if gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations()) {
            self.shells().iter().for_each(|s| s.remove_css_class("away"));
        } else {
            let shells = self.shells().map(Clone::clone);
            // No quadro seguinte, para o deslize começar de fora da tela.
            glib::timeout_add_local_once(Duration::from_millis(16), move || {
                shells.iter().for_each(|s| s.remove_css_class("away"));
            });
        }
    }

    /// O mouse saiu ou um menu fechou: esconde, se nada mais estiver usando as barras.
    fn leave(self: &Rc<Self>) {
        self.leave_in(LEAVE);
    }

    fn leave_in(self: &Rc<Self>, wait: Duration) {
        if !ui::look().hide || !self.shown.get() || !self.taken() {
            return;
        }
        self.round.set(self.round.get() + 1);
        let (me, mine) = (self.clone(), self.round.get());
        glib::timeout_add_local_once(wait, move || {
            let over = me.over.iter().any(Cell::get);
            if me.round.get() != mine || ui::busy() || over || !ui::look().hide || !me.taken() {
                return;
            }
            me.shown.set(false);
            for shell in me.shells() {
                shell.add_css_class("away");
            }
            let delay = if gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations()) { Duration::ZERO } else { SLIDE };
            glib::timeout_add_local_once(delay, move || {
                if !me.shown.get() {
                    me.windows().iter().for_each(|w| w.set_visible(false));
                }
            });
        });
    }
}

/// O monitor das barras, também quando só há um.
fn monitor() -> Option<gdk::Monitor> {
    ui::main_monitor().or_else(|| gdk::Display::default()?.monitors().item(0).and_downcast())
}

/// O espaço das barras pertence ao monitor em que elas estão. A geometria
/// usada para escalar a interface pode ser de outra tela (por exemplo, a
/// paisagem ao lado de uma tela retrato).
fn choose_bar_size(target: Option<(i32, i32)>, fallback: Option<(i32, i32)>) -> (i32, i32) {
    target.filter(|(w, h)| *w > 0 && *h > 0).or(fallback).unwrap_or((1920, 1080))
}

fn bar_size() -> (i32, i32) {
    let target = monitor().map(|m| (m.geometry().width(), m.geometry().height()));
    choose_bar_size(target, ui::screen())
}

fn away_class(look: Bar) -> &'static str {
    use crate::config::Side;
    match look.side {
        Side::Bottom => "to-bottom",
        Side::Top => "to-top",
        Side::Left => "to-left",
        Side::Right => "to-right",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_use_their_own_monitor_instead_of_the_scaling_monitor() {
        // Uma tela retrato é mais alta, mas tem menos lugar para a dock horizontal.
        assert_eq!(choose_bar_size(Some((720, 1280)), Some((1920, 1080))), (720, 1280));
        assert_eq!(choose_bar_size(Some((1920, 1080)), Some((720, 1280))), (1920, 1080));
        assert_eq!(choose_bar_size(None, Some((1366, 768))), (1366, 768));
        assert_eq!(choose_bar_size(Some((0, 0)), Some((1366, 768))), (1366, 768));
    }
}
