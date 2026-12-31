//! Mouse pelo teclado: com a opção ligada, Super + M abre o modo em que as setas movem o ponteiro.
//! Fora do modo o teclado funciona como sempre, e nada roda.

use crate::i18n::tr;
use crate::ui::{self, px};
use crate::wl::{Command, Commands, Point};
use gtk::prelude::*;
use gtk::{cairo, gdk, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Botões como o Linux numera.
const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;
const MIDDLE: u32 = 0x112;
const FRAME: Duration = Duration::from_millis(12);

pub struct Pointer {
    app: gtk::Application,
    screen: Commands,
    window: RefCell<Option<gtk::ApplicationWindow>>,
    held: RefCell<Vec<Way>>,
    pressed: RefCell<Vec<u32>>,
    since: Cell<Option<Instant>>,
    slow: Cell<bool>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    Left,
    Right,
    Up,
    Down,
    ScrollUp,
    ScrollDown,
}

#[derive(PartialEq, Debug)]
enum Does {
    Go(&'static [Way]),
    Press(u32),
    Leave,
}

fn does(key: gdk::Key) -> Option<Does> {
    use gdk::Key as K;
    Some(match key {
        K::Left | K::KP_4 | K::KP_Left => Does::Go(&[Way::Left]),
        K::Right | K::KP_6 | K::KP_Right => Does::Go(&[Way::Right]),
        K::Up | K::KP_8 | K::KP_Up => Does::Go(&[Way::Up]),
        K::Down | K::KP_2 | K::KP_Down => Does::Go(&[Way::Down]),
        K::KP_7 | K::KP_Home => Does::Go(&[Way::Up, Way::Left]),
        K::KP_9 | K::KP_Page_Up => Does::Go(&[Way::Up, Way::Right]),
        K::KP_1 | K::KP_End => Does::Go(&[Way::Down, Way::Left]),
        K::KP_3 | K::KP_Page_Down => Does::Go(&[Way::Down, Way::Right]),
        K::Page_Up => Does::Go(&[Way::ScrollUp]),
        K::Page_Down => Does::Go(&[Way::ScrollDown]),
        K::space | K::Return | K::KP_5 | K::KP_Begin | K::KP_Enter => Does::Press(LEFT),
        K::Menu | K::d | K::D | K::KP_Add => Does::Press(RIGHT),
        K::m | K::M | K::KP_Multiply => Does::Press(MIDDLE),
        K::Escape => Does::Leave,
        _ => return None,
    })
}

/// Pontos por segundo: começa devagar, para acertar o alvo, e acelera enquanto a tecla fica apertada.
fn speed(held: Duration, slow: bool) -> f64 {
    if slow {
        return 90.0;
    }
    let t = (held.as_secs_f64() / 1.1).min(1.0);
    160.0 + 1500.0 * t * t
}

impl Pointer {
    pub fn new(app: &gtk::Application, screen: Commands) -> Rc<Self> {
        Rc::new(Pointer {
            app: app.clone(),
            screen,
            window: RefCell::default(),
            held: RefCell::default(),
            pressed: RefCell::default(),
            since: Cell::default(),
            slow: Cell::default(),
        })
    }

    pub fn toggle(self: &Rc<Self>) {
        if self.window.borrow().is_some() { self.close() } else { self.open() }
    }

    /// A tecla apertada se repete sozinha, e o botão do mouse não: só a primeira vale.
    fn press(&self, button: u32, down: bool) {
        let mut pressed = self.pressed.borrow_mut();
        if pressed.contains(&button) == down {
            return;
        }
        if down {
            pressed.push(button)
        } else {
            pressed.retain(|b| *b != button)
        }
        self.screen.send(Command::Pointer(Point::Button(button, down)));
    }

    /// Sem o teclado, ninguém avisa que a tecla foi solta.
    fn let_go(&self) {
        self.held.borrow_mut().clear();
        [LEFT, RIGHT, MIDDLE].into_iter().for_each(|b| self.press(b, false));
    }

    pub fn close(&self) {
        self.let_go();
        self.screen.send(Command::Pointer(Point::Leave));
        if let Some(w) = self.window.take() {
            w.destroy();
        }
    }

    fn open(self: &Rc<Self>) {
        ui::close_popups();
        let w = gtk::ApplicationWindow::builder().application(&self.app).css_classes(["wind-popup"]).build();
        w.init_layer_shell();
        w.set_namespace(Some("wind-mouse"));
        w.set_layer(Layer::Overlay);
        w.set_anchor(Edge::Top, true);
        w.set_margin(Edge::Top, px(16));
        w.set_keyboard_mode(KeyboardMode::Exclusive);
        let text = gtk::Label::new(Some(tr(
            "Setas movem. Espaço clica, D é o botão direito, Page Up e Page Down rolam. Shift vai devagar. Esc sai.",
        )));
        text.add_css_class("menu-text");
        let pill = gtk::Box::builder().css_classes(["panel", "mouse-help"]).build();
        pill.append(&text);
        w.set_child(Some(&pill));
        // O clique passa por esta faixa.
        w.connect_realize(|w| {
            if let Some(s) = w.surface() {
                s.set_input_region(Some(&cairo::Region::create()));
            }
        });

        let keys = gtk::EventControllerKey::new();
        let me = self.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            me.slow.set(mods.contains(gdk::ModifierType::SHIFT_MASK));
            if matches!(key, gdk::Key::Shift_L | gdk::Key::Shift_R) {
                me.slow.set(true);
            }
            match does(key) {
                Some(Does::Leave) => me.close(),
                Some(Does::Press(b)) => me.press(b, true),
                Some(Does::Go(ways)) => me.go(ways),
                None => {}
            }
            glib::Propagation::Stop
        });
        let me = self.clone();
        keys.connect_key_released(move |_, key, _, _| {
            if matches!(key, gdk::Key::Shift_L | gdk::Key::Shift_R) {
                me.slow.set(false);
            }
            match does(key) {
                Some(Does::Press(b)) => me.press(b, false),
                Some(Does::Go(ways)) => me.held.borrow_mut().retain(|w| !ways.contains(w)),
                _ => {}
            }
        });
        w.add_controller(keys);
        let me = Rc::downgrade(self);
        w.connect_is_active_notify(move |w| {
            if let Some(me) = me.upgrade().filter(|_| !w.is_active()) {
                me.let_go();
            }
        });
        w.present();
        self.window.replace(Some(w));
        // Sem um movimento antes, o compositor perde o primeiro clique deste mouse.
        self.screen.send(Command::Pointer(Point::Move(0.0, 0.0)));
    }

    /// Guarda a direção e, se nada se movia, começa a mover.
    fn go(self: &Rc<Self>, ways: &[Way]) {
        let still = {
            let mut held = self.held.borrow_mut();
            let still = held.is_empty();
            for w in ways {
                if !held.contains(w) {
                    held.push(*w);
                }
            }
            still
        };
        if !still {
            return;
        }
        let began = Instant::now();
        self.since.set(Some(began));
        self.step();
        let me = self.clone();
        // Um quadro a cada 12 ms, só enquanto houver tecla apertada.
        glib::timeout_add_local(FRAME, move || {
            if me.held.borrow().is_empty() || me.since.get() != Some(began) {
                return glib::ControlFlow::Break;
            }
            me.step();
            glib::ControlFlow::Continue
        });
    }

    fn step(&self) {
        let held = self.held.borrow();
        let on = |w: Way| held.contains(&w) as i32 as f64;
        let time = self.since.get().map(|s| s.elapsed()).unwrap_or_default();
        let d = speed(time, self.slow.get()) * FRAME.as_secs_f64();
        let (x, y) = (on(Way::Right) - on(Way::Left), on(Way::Down) - on(Way::Up));
        if (x, y) != (0.0, 0.0) {
            // Na diagonal, a mesma velocidade.
            let k = if x != 0.0 && y != 0.0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
            self.screen.send(Command::Pointer(Point::Move(x * d * k, y * d * k)));
        }
        let turn = on(Way::ScrollDown) - on(Way::ScrollUp);
        if turn != 0.0 {
            self.screen.send(Command::Pointer(Point::Scroll(turn * if self.slow.get() { 2.0 } else { 9.0 })));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_speed() {
        assert_eq!(does(gdk::Key::Left), Some(Does::Go(&[Way::Left])));
        assert_eq!(does(gdk::Key::space), Some(Does::Press(LEFT)));
        assert_eq!(does(gdk::Key::Escape), Some(Does::Leave));
        assert_eq!(does(gdk::Key::q), None);
        assert!(speed(Duration::ZERO, false) < speed(Duration::from_secs(1), false));
        assert_eq!(speed(Duration::from_secs(5), false), 1660.0);
        assert_eq!(speed(Duration::from_secs(5), true), 90.0);
    }
}
