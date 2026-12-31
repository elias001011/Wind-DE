//! O que aparece surge de leve do lado de onde vem, e sai pelo mesmo caminho.
//!
//! Nada é medido de novo durante o movimento: cada quadro só desloca e clareia o mesmo desenho. Parado, o desenho
//! passa direto e nada fica rodando. Com as animações reduzidas, aparece e some na hora.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene};
use std::cell::{Cell, RefCell};

/// Quanto dura cada lado, em microssegundos.
const IN: i64 = 120_000;
const OUT: i64 = 80_000;

/// Nos testes, `WIND_LENTO=10` deixa tudo dez vezes mais lento, para olhar quadro a quadro.
fn slow() -> i64 {
    std::env::var("WIND_LENTO").ok().filter(|_| cfg!(debug_assertions)).and_then(|n| n.parse().ok()).unwrap_or(1)
}

mod imp {
    use super::*;

    pub struct Rise {
        pub child: RefCell<Option<gtk::Widget>>,
        /// De onde vem, em pontos a partir do lugar certo.
        pub from: Cell<(f32, f32)>,
        /// Quanto já apareceu, de 0 a 1.
        pub at: Cell<f64>,
        /// Muda a cada movimento, para o anterior parar.
        pub round: Cell<u32>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
    }

    impl Default for Rise {
        fn default() -> Self {
            Rise { child: RefCell::default(), from: Cell::new((0.0, 0.0)), at: Cell::new(1.0), round: Cell::default(), tick: RefCell::default() }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Rise {
        const NAME: &'static str = "WindRise";
        type Type = super::Rise;
        type ParentType = gtk::Widget;

        fn class_init(c: &mut Self::Class) {
            c.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for Rise {
        fn dispose(&self) {
            if let Some(t) = self.tick.take() {
                t.remove();
            }
            if let Some(c) = self.child.take() {
                c.unparent();
            }
        }
    }

    impl WidgetImpl for Rise {
        fn unmap(&self) {
            self.obj().settle();
            self.parent_unmap();
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            let child = self.child.borrow();
            let Some(c) = &*child else { return };
            let at = self.at.get();
            if at >= 1.0 {
                return self.obj().snapshot_child(c, s);
            }
            if at <= 0.0 {
                return;
            }
            let ((x, y), left) = (self.from.get(), 1.0 - at as f32);
            s.push_opacity(at);
            s.translate(&graphene::Point::new(x * left, y * left));
            self.obj().snapshot_child(c, s);
            s.pop();
        }
    }
}

glib::wrapper! {
    pub struct Rise(ObjectSubclass<imp::Rise>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Rise {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let r: Self = glib::Object::new();
        child.set_parent(&r);
        r.imp().child.replace(Some(child.clone().upcast()));
        r
    }

    /// De onde vem: `(0, 24)` é de baixo, 24 pontos antes do lugar.
    pub fn come_from(&self, x: i32, y: i32) {
        self.imp().from.set((x as f32, y as f32));
    }

    /// Aparece.
    pub fn show_up(&self) {
        self.imp().at.set(0.0);
        self.play(true, || {});
    }

    /// Some e, no fim, chama `f` fora do evento. Com animações reduzidas, não há movimento.
    pub fn go_away(&self, f: impl FnOnce() + 'static) {
        self.play(false, f);
    }

    /// Para onde estiver, já no lugar.
    pub fn settle(&self) {
        let i = self.imp();
        i.round.set(i.round.get().wrapping_add(1));
        if let Some(t) = i.tick.take() {
            t.remove();
        }
        i.at.set(1.0);
        self.queue_draw();
    }

    fn play(&self, up: bool, f: impl FnOnce() + 'static) {
        let i = self.imp();
        let mine = i.round.get().wrapping_add(1);
        i.round.set(mine);
        if let Some(t) = i.tick.take() {
            t.remove();
        }
        let moves = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations());
        if !moves || !self.is_mapped() && !up {
            i.at.set(f64::from(u8::from(up)));
            self.queue_draw();
            let me = self.downgrade();
            glib::idle_add_local_once(move || {
                if me.upgrade().is_some_and(|me| me.imp().round.get() == mine) {
                    f();
                }
            });
            return;
        }
        let whole = if up { IN } else { OUT } * slow();
        let (start, began, f) = (i.at.get(), glib::monotonic_time(), Cell::new(Some(f)));
        let tick = self.add_tick_callback(move |me, _| {
            let i = me.imp();
            if i.round.get() != mine {
                return glib::ControlFlow::Break;
            }
            // Um quadro atrasado salta para o tempo certo, em vez de esticar a animação.
            let moves = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations());
            let t = if moves { curve((glib::monotonic_time() - began) as f64 / whole.max(1) as f64) } else { 1.0 };
            i.at.set(if up { start + (1.0 - start) * t } else { start * (1.0 - t) });
            me.queue_draw();
            if t < 1.0 {
                return glib::ControlFlow::Continue;
            }
            i.tick.take();
            if let Some(f) = f.take() {
                // Fora do quadro, e só se não começou outra animação enquanto esperava.
                let me = me.downgrade();
                glib::idle_add_local_once(move || {
                    if me.upgrade().is_some_and(|me| me.imp().round.get() == mine) {
                        f();
                    }
                });
            }
            glib::ControlFlow::Break
        });
        i.tick.replace(Some(tick));
    }
}

/// Rápido no começo e macio no fim.
fn curve(t: f64) -> f64 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}
