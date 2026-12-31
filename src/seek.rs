//! A barra do tempo da música: um degradê que clareia até a ponta e uma luz baixa, presa a ela, que some para trás.
//!
//! É um `Scale` do GTK por dentro (mouse, teclado e leitor de tela já prontos), com o desenho trocado. A luz é uma
//! imagem pequena feita uma vez por cor, e não um desfoque a cada quadro.

use crate::ui::{px, pxf};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use std::cell::{Cell, RefCell};

/// Metade da altura da barra, em repouso e na mão da pessoa.
const THIN: f32 = 2.75;
const THICK: f32 = 5.5;
/// Onde o clarear começa, e onde já está todo claro, contando da ponta para trás.
const FADE: f32 = 58.0;
const FULL: f32 = 7.0;
/// Quanto a luz vai para trás, para a frente e para os lados.
const BACK: f32 = 46.0;
const FRONT: f32 = 12.0;
const SIDE: f32 = 15.0;
/// A força da luz num ponto. `x` conta da ponta, negativo para trás; `y`, do meio da barra.
fn light(x: f32, y: f32) -> f32 {
    let ahead = (x + THIN).max(0.0);
    // Na frente ela acaba mais cedo do que para os lados.
    let far = ((ahead * 1.35).hypot(y) - THIN).max(0.0);
    let near = 0.58 * (-(ahead.hypot(y) - THIN).max(0.0) / 0.95).exp();
    let wide = 0.15 * (1.0 - far / (SIDE - THIN)).max(0.0).powf(1.6);
    let t = (1.0 - (-x - FULL).max(0.0) / (BACK - FULL)).clamp(0.0, 1.0);
    (near + wide) * t * t * (3.0 - 2.0 * t)
}

fn mix(a: &gdk::RGBA, b: &gdk::RGBA, t: f32) -> gdk::RGBA {
    let m = |a: f32, b: f32| a + (b - a) * t;
    gdk::RGBA::new(m(a.red(), b.red()), m(a.green(), b.green()), m(a.blue(), b.blue()), m(a.alpha(), b.alpha()))
}

/// A interação física com a barra, distinta de uma mudança de valor pelo teclado.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hand {
    Press,
    Release,
    Cancel,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Seek {
        /// De 0 a 1: engrossada e acesa. O segundo número é para onde cada uma vai.
        pub thick: Cell<(f32, f32)>,
        pub lit: Cell<(f32, f32)>,
        pub held: Cell<bool>,
        pub hand_round: Cell<u32>,
        pub hand_changed: RefCell<Option<Box<dyn Fn(Hand)>>>,
        pub over: Cell<bool>,
        pub on: Cell<bool>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
        /// A imagem da luz, com a cor e a escala em que foi feita.
        pub glow: RefCell<Option<(gdk::RGBA, f32, gdk::Texture)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Seek {
        const NAME: &'static str = "WindSeek";
        type Type = super::Seek;
        type ParentType = gtk::Scale;
    }

    impl ObjectImpl for Seek {
        fn constructed(&self) {
            self.parent_constructed();
            let w = self.obj();
            w.connect_value_changed(|w| w.queue_draw());
            let over = gtk::EventControllerMotion::new();
            let me = w.downgrade();
            over.connect_contains_pointer_notify(move |c| {
                if let Some(me) = me.upgrade() {
                    me.imp().over.set(c.contains_pointer());
                    me.aim();
                }
            });
            w.add_controller(over);
            // Só olha: quem move a barra continua sendo o GTK.
            let hand = gtk::EventControllerLegacy::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
            let me = w.downgrade();
            hand.connect_event(move |_, e| {
                use gdk::EventType as T;
                let hand = match e.event_type() {
                    T::ButtonPress | T::TouchBegin => Hand::Press,
                    T::ButtonRelease | T::TouchEnd => Hand::Release,
                    T::TouchCancel | T::GrabBroken => Hand::Cancel,
                    _ => return glib::Propagation::Proceed,
                };
                if let Some(me) = me.upgrade() {
                    me.hand(hand);
                }
                glib::Propagation::Proceed
            });
            w.add_controller(hand);
        }
    }

    impl WidgetImpl for Seek {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let w = self.obj();
            let (thick, lit) = (self.thick.get().0, self.lit.get().0);
            let half = pxf(THIN + (THICK - THIN) * thick);
            let (width, middle) = (w.width() as f32, (w.height() as f32 / 2.0).round());
            let accent = w.color();
            let ink = w.parent().map_or(accent, |p| p.color());
            let dark = ink.red() + ink.green() + ink.blue() > 1.5;
            let pill = |to: f32| gsk::RoundedRect::from_rect(graphene::Rect::new(0.0, middle - half, to, half * 2.0), half);
            let fill = |to: f32, c: &gdk::RGBA| {
                s.push_rounded_clip(&pill(to));
                s.append_color(c, &graphene::Rect::new(0.0, middle - half, to, half * 2.0));
                s.pop();
            };
            fill(width, &ink.with_alpha(0.11));
            let a = w.adjustment();
            let part = (a.value() - a.lower()) / (a.upper() - a.lower()).max(1e-9);
            let tip = half * 2.0 + (width - half * 2.0) * part.clamp(0.0, 1.0) as f32;

            let top = if dark { mix(&accent, &gdk::RGBA::WHITE, 0.8) } else { accent };
            if lit > 0.01 {
                let glow = self.glow(&if dark { mix(&accent, &gdk::RGBA::WHITE, 0.3) } else { accent });
                // Num fundo claro ela vale pela cor: sem cor, pareceria sujeira.
                let c = [accent.red(), accent.green(), accent.blue()];
                let vivid = c.iter().fold(0f32, |m, v| m.max(*v)) - c.iter().fold(1f32, |m, v| m.min(*v));
                let power = lit * if dark { 1.0 } else { 0.7 * vivid };
                s.push_opacity(power as f64);
                // No começo da música falta barra atrás da ponta: a luz encolhe para caber nela.
                let (from, top) = (tip - pxf(THIN), middle - pxf(SIDE));
                let back = pxf(BACK - THIN);
                let k = ((from + pxf(2.0)) / back).min(1.0);
                for (k, x, w) in [(k, from - back * k, back * k), (1.0, from, pxf(FRONT + THIN))] {
                    s.push_clip(&graphene::Rect::new(x, top, w, pxf(SIDE * 2.0)));
                    s.append_texture(&glow, &graphene::Rect::new(from - back * k, top, pxf(BACK + FRONT) * k, pxf(SIDE * 2.0)));
                    s.pop();
                }
                s.pop();
            }
            // Parada ou na mão, a barra é de uma cor só.
            let body = accent.with_alpha(0.64 + 0.28 * thick);
            let end = mix(&body, &top, lit);
            s.push_rounded_clip(&pill(tip));
            s.append_linear_gradient(
                &graphene::Rect::new(0.0, middle - half, tip, half * 2.0),
                &graphene::Point::new(tip - pxf(FADE), 0.0),
                &graphene::Point::new(tip - pxf(FULL), 0.0),
                &[gsk::ColorStop::new(0.0, body), gsk::ColorStop::new(1.0, end)],
            );
            s.pop();
            // O contorno do foco continua sendo o do tema.
            self.parent_snapshot(s);
        }

        fn unmap(&self) {
            self.obj().hand(Hand::Cancel);
            self.obj().still();
            self.parent_unmap();
        }

        fn map(&self) {
            self.parent_map();
            self.obj().aim();
        }
    }

    impl RangeImpl for Seek {}
    impl ScaleImpl for Seek {}

    impl Seek {
        fn glow(&self, c: &gdk::RGBA) -> gdk::Texture {
            let k = pxf(self.obj().scale_factor() as f32);
            if let Some((_, _, t)) = self.glow.borrow().as_ref().filter(|(d, l, _)| d == c && *l == k) {
                return t.clone();
            }
            let (w, h) = (((BACK + FRONT) * k).ceil() as usize, (SIDE * 2.0 * k).ceil() as usize);
            let mut data = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                for x in 0..w {
                    let a = light((x as f32 + 0.5) / k - BACK, (y as f32 + 0.5) / k - SIDE).min(1.0);
                    data.extend([c.red() * a, c.green() * a, c.blue() * a, a].map(|v| (v * 255.0).round() as u8));
                }
            }
            let f = gdk::MemoryFormat::R8g8b8a8Premultiplied;
            let t = gdk::MemoryTexture::new(w as i32, h as i32, f, &glib::Bytes::from_owned(data), w * 4).upcast::<gdk::Texture>();
            self.glow.replace(Some((*c, k, t.clone())));
            t
        }
    }
}

glib::wrapper! {
    pub struct Seek(ObjectSubclass<imp::Seek>)
        @extends gtk::Scale, gtk::Range, gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleRange, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Seek {
    pub fn new() -> Self {
        let o: Self = glib::Object::builder()
            .property("adjustment", gtk::Adjustment::new(0.0, 0.0, 1.0, 5.0, 30.0, 0.0))
            .property("draw-value", false)
            .property("hexpand", true)
            .property("valign", gtk::Align::Center)
            .build();
        o.set_height_request(px(30));
        o
    }

    pub fn on_hand(&self, f: impl Fn(Hand) + 'static) {
        self.imp().hand_changed.replace(Some(Box::new(f)));
    }

    fn hand(&self, hand: Hand) {
        let i = self.imp();
        let held = hand == Hand::Press;
        if hand != Hand::Cancel && i.held.replace(held) == held {
            return;
        }
        i.held.set(held);
        let mine = i.hand_round.get().wrapping_add(1);
        i.hand_round.set(mine);
        self.aim();
        if hand == Hand::Release {
            // Na captura, o GTK ainda vai receber a soltura e pode acertar o último valor.
            // Só pede o ponto depois que a entrega desse evento acabar.
            let w = self.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(w) = w.upgrade().filter(|w| w.imp().hand_round.get() == mine) {
                    if let Some(f) = &*w.imp().hand_changed.borrow() {
                        f(Hand::Release);
                    }
                }
            });
        } else if let Some(f) = &*i.hand_changed.borrow() {
            f(hand);
        }
    }

    /// Acende enquanto toca, e apaga aos poucos quando para.
    pub fn set_on(&self, on: bool) {
        if self.imp().on.replace(on) != on {
            self.aim();
        }
    }

    /// Para onde a grossura e a luz vão, e o que precisa se mexer para chegar lá.
    fn aim(&self) {
        let i = self.imp();
        let (held, usable) = (i.held.get(), self.can_target());
        let thick = if held && usable {
            1.0
        } else if i.over.get() && usable {
            0.3
        } else {
            0.0
        };
        let lit = f32::from(u8::from(i.on.get() && !(held && usable)));
        i.thick.set((i.thick.get().0, thick));
        i.lit.set((i.lit.get().0, lit));
        let moves = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations());
        if !(moves && self.is_mapped()) {
            self.still();
            i.thick.set((thick, thick));
            i.lit.set((lit, lit));
            return self.queue_draw();
        }
        if i.tick.borrow().is_some() {
            return;
        }
        let last = Cell::new(None);
        let id = self.add_tick_callback(move |w, clock| {
            let i = w.imp();
            let now = clock.frame_time();
            let gone = (now - last.replace(Some(now)).unwrap_or(now)) as f32 / 1e6;
            let step = |c: &Cell<(f32, f32)>, slow: f32| {
                let (at, to) = c.get();
                let at = at + (to - at) * (1.0 - (-gone / slow).exp());
                let at = if (to - at).abs() < 0.01 { to } else { at };
                c.set((at, to));
                at == to
            };
            let slow = if i.lit.get().1 > 0.0 {
                0.12
            } else if i.held.get() {
                0.05
            } else {
                0.18
            };
            let done = [step(&i.thick, 0.055), step(&i.lit, slow)];
            w.queue_draw();
            if done == [true, true] {
                i.tick.take();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        i.tick.replace(Some(id));
    }

    /// Nada mais se mexe sozinho.
    fn still(&self) {
        if let Some(t) = self.imp().tick.take() {
            t.remove();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_sticks_to_the_tip_and_fades_back() {
        let beside = THIN + 0.5;
        assert!(light(-THIN, beside) > light(-20.0, beside) && light(-20.0, beside) > light(-40.0, beside));
        // Baixa: a dois pontos da barra já é um quinto do branco.
        assert!(light(-THIN, THIN + 2.0) < 0.2);
        // Acaba antes da borda da imagem, sem corte à vista.
        for (x, y) in [(-BACK, 0.0), (FRONT, 0.0), (-THIN, SIDE)] {
            assert!(light(x, y) < 0.004, "{x} {y}: {}", light(x, y));
        }
    }
}
