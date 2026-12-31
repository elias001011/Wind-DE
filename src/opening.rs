//! Ao entrar, o papel de parede fica sozinho um instante. As barras vêm inteiras da borda,
//! sem a antiga abertura pelo centro e sem desenhar quadro algum durante a espera.

use crate::config::Side;
use crate::ui;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene};
use std::cell::{Cell, RefCell};
use std::time::Duration;

const HOLD: u64 = 800;
const TIME: u64 = 120;
pub const WHOLE: u64 = HOLD + TIME;

pub fn wanted(always: bool, still: bool) -> bool {
    always && !still && moves()
}

fn moves() -> bool {
    gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations())
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Opening {
        pub child: RefCell<Option<gtk::Widget>>,
        /// None é a barra parada, sem recorte nem deslocamento.
        pub at: Cell<Option<f64>>,
        pub round: Cell<u32>,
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
            if at <= 0.0 {
                return;
            }
            let w = self.obj();
            let (width, height) = (w.width() as f32, w.height() as f32);
            let left = 1.0 - at as f32;
            let (x, y) = match ui::look().side {
                Side::Bottom => (0.0, height * left),
                Side::Top => (0.0, -height * left),
                Side::Left => (-width * left, 0.0),
                Side::Right => (width * left, 0.0),
            };
            s.push_clip(&graphene::Rect::new(0.0, 0.0, width, height));
            s.save();
            s.translate(&graphene::Point::new(x, y));
            w.snapshot_child(c, s);
            s.restore();
            s.pop();
        }

        fn unmap(&self) {
            self.obj().settle();
            self.parent_unmap();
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

    fn settle(&self) {
        let i = self.imp();
        i.round.set(i.round.get().wrapping_add(1));
        i.at.set(None);
        self.set_can_target(true);
        self.queue_draw();
    }

    pub fn play(&self) {
        if !moves() {
            return self.settle();
        }
        let i = self.imp();
        let mine = i.round.get().wrapping_add(1);
        i.round.set(mine);
        i.at.set(Some(0.0));
        self.set_can_target(false);
        self.queue_draw();
        let me = self.downgrade();
        glib::timeout_add_local_once(Duration::from_millis(HOLD), move || {
            let Some(me) = me.upgrade().filter(|w| w.imp().round.get() == mine) else { return };
            if !moves() || !me.is_mapped() {
                return me.settle();
            }
            let start = glib::monotonic_time();
            me.add_tick_callback(move |w, _| {
                if w.imp().round.get() != mine {
                    return glib::ControlFlow::Break;
                }
                let t = (glib::monotonic_time() - start) as f64 / (TIME * 1000) as f64;
                if t >= 1.0 || !moves() {
                    w.settle();
                    return glib::ControlFlow::Break;
                }
                w.imp().at.set(Some(1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)));
                w.queue_draw();
                glib::ControlFlow::Continue
            });
        });
    }
}
