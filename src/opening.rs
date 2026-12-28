//! A barra se abre do centro até o tamanho dela, uma vez, quando a sessão começa.
//!
//! A janela já nasce do tamanho final e nada é medido de novo: cada quadro só recorta mais do mesmo desenho.
//! Terminou, não sobra nada rodando.

use crate::ui::{self, px};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

/// Quanto dura, em microssegundos, e quanto a cápsula do começo espera parada, para a pessoa ver de onde a barra sai.
const TIME: i64 = 1_000_000;
const HOLD: i64 = 250_000;
/// Os dois juntos, em milissegundos, para quem espera a barra terminar.
pub const WHOLE: u64 = (TIME + HOLD) as u64 / 1000;

/// O arquivo que diz que a pessoa já viu a barra abrir.
fn seen() -> PathBuf {
    glib::user_data_dir().join("wind/barra-aberta")
}

/// Toca agora? Na primeira vez, ou sempre se a pessoa quiser. Nunca com as animações reduzidas.
pub fn wanted(always: bool, still: bool) -> bool {
    let first = !seen().exists();
    if first {
        let _ = std::fs::create_dir_all(seen().parent().unwrap_or(&seen())).and_then(|_| std::fs::write(seen(), ""));
    }
    let moves = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations());
    (first || always) && !still && moves
}

/// Nos testes, `WIND_LENTO=20` deixa a abertura 20 vezes mais lenta, para olhar quadro a quadro.
fn slow() -> i64 {
    std::env::var("WIND_LENTO").ok().filter(|_| cfg!(debug_assertions)).and_then(|n| n.parse().ok()).unwrap_or(1)
}

/// Quanto da barra aparece, de 0 a 1: rápido no começo e macio no fim.
fn curve(t: f64) -> f64 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Opening {
        pub child: RefCell<Option<gtk::Widget>>,
        /// `None` é o estado normal: o desenho passa direto.
        pub at: Cell<Option<f64>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Opening {
        const NAME: &'static str = "WindOpening";
        type Type = super::Opening;
        type ParentType = gtk::Widget;

        fn class_init(c: &mut Self::Class) {
            c.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for Opening {
        fn dispose(&self) {
            if let Some(c) = self.child.take() {
                c.unparent();
            }
        }
    }

    impl WidgetImpl for Opening {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let child = self.child.borrow();
            let Some(c) = &*child else { return };
            let Some(at) = self.at.get() else { return self.obj().snapshot_child(c, s) };
            if let Some(clip) = self.obj().clip(at) {
                s.push_rounded_clip(&clip);
                self.obj().snapshot_child(c, s);
                s.pop();
            }
        }
    }
}

glib::wrapper! {
    pub struct Opening(ObjectSubclass<imp::Opening>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Opening {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let o: Self = glib::Object::new();
        child.set_parent(&o);
        o.imp().child.replace(Some(child.clone().upcast()));
        o
    }

    /// O pedaço que aparece: uma cápsula no meio, que cresce até a barra toda.
    fn clip(&self, at: f64) -> Option<gsk::RoundedRect> {
        let bar = ui::look();
        // Flutuando, em volta da barra há o espaço da sombra.
        let shade = if bar.full { 0.0 } else { ui::SHADE as f32 };
        let (w, h) = (self.width() as f32 - 2.0 * shade, self.height() as f32 - 2.0 * shade);
        let (long, thick) = if bar.side.vertical() { (h, w) } else { (w, h) };
        if thick <= 0.0 || long <= 0.0 {
            return None;
        }
        let now = thick.min(long) + (long - thick).max(0.0) * at as f32;
        let off = (long - now) / 2.0;
        let rect = if bar.side.vertical() {
            graphene::Rect::new(shade, shade + off, thick, now)
        } else {
            graphene::Rect::new(shade + off, shade, now, thick)
        };
        // De ponta a ponta, a barra termina reta: os cantos somem junto com o caminho.
        let radius = if bar.full { thick / 2.0 * (1.0 - at as f32) } else { px(bar.size) as f32 / 2.0 };
        Some(gsk::RoundedRect::from_rect(rect, radius))
    }

    pub fn play(&self) {
        self.imp().at.set(Some(0.0));
        let (start, time, hold) = (Cell::new(None), TIME * slow(), HOLD * slow());
        self.add_tick_callback(move |me, _| {
            // Não usa a hora do quadro, que recomeça se a janela for refeita no meio, como quando um monitor muda.
            let now = glib::monotonic_time();
            let from = start.get().unwrap_or(now);
            start.set(Some(from));
            let t = (now - from - hold).max(0) as f64 / time as f64;
            me.imp().at.set((t < 1.0).then(|| curve(t)));
            me.queue_draw();
            if t < 1.0 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_fast_and_ends_whole() {
        assert_eq!((curve(0.0), curve(1.0), curve(2.0)), (0.0, 1.0, 1.0));
        assert!(curve(0.2) > 0.45 && curve(0.6) > 0.9);
    }
}
