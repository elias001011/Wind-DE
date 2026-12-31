//! O cartão de um tocador: capa, botões e a barra do tempo.
//!
//! A posição não chega por aviso: é contada aqui, entre uma leitura e outra. Só com o painel aberto e a música tocando.

use crate::i18n::tr;
use crate::icon::Icon;
use crate::media::{Ask, Loop, Playing};
use crate::seek::{Hand, Seek};
use crate::ui::{self, px};
use crate::{apps, cover};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// Agrupa mudanças pelo teclado. Arrastar com mouse ou toque só pede ao soltar.
const SETTLE: Duration = Duration::from_millis(160);
/// Um navegador que carrega o vídeo aos poucos atrasa: de tempos em tempos a posição é lida de novo.
const RECHECK: Duration = Duration::from_secs(5);

/// Onde a música está, contado a partir da última leitura.
#[derive(Clone, Copy)]
pub struct Point {
    at: i64,
    rate: f64,
    since: Instant,
}

impl Point {
    pub fn new(at: i64, rate: f64) -> Self {
        Point { at, rate, since: Instant::now() }
    }

    /// Em microssegundos, sem passar do fim.
    fn now(&self, on: bool, length: i64) -> i64 {
        let run = if on { (self.since.elapsed().as_micros() as f64 * self.rate) as i64 } else { 0 };
        (self.at + run).clamp(0, length.max(0))
    }
}

/// De quanto em quanto tempo a barra anda: meio pixel por vez, e o relógio nunca pula um segundo.
fn step(length: i64, width: i32) -> Duration {
    Duration::from_micros((length.max(0) as u64) / (width.max(1) as u64 * 2)).clamp(Duration::from_millis(100), Duration::from_millis(500))
}

/// "3:07", ou "1:02:03" quando passa de uma hora.
fn clock(micros: i64) -> String {
    let s = micros.max(0) / 1_000_000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Quantas capas da internet ficam guardadas, só na memória. A mesma música não é buscada de novo.
const KEPT: usize = 8;

thread_local! {
    static WEB: RefCell<Vec<(Rc<str>, gdk::Texture)>> = const { RefCell::new(Vec::new()) };
}

fn moves() -> bool {
    gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations())
}

/// Põe uma classe que tem uma animação e a tira quando ela acaba, para poder repetir.
fn play(w: &impl IsA<gtk::Widget>, class: &'static str) {
    if !moves() || w.has_css_class(class) {
        return;
    }
    w.add_css_class(class);
    let w = w.as_ref().downgrade();
    glib::timeout_add_local_once(Duration::from_millis(300), move || {
        if let Some(w) = w.upgrade() {
            w.remove_css_class(class);
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Drag {
    #[default]
    Idle,
    Held,
    Changed,
    Cancelled,
}

pub struct Card {
    pub root: gtk::Box,
    /// O segundo tocador ao mesmo tempo fica com uma linha só.
    pub full: bool,
    ask: Ask,
    art: gtk::Stack,
    /// A capa não veio: vale tentar de novo quando o painel abrir outra vez.
    missing: Cell<bool>,
    texts: gtk::Box,
    title: gtk::Label,
    artist: gtk::Label,
    morph: Morph,
    play: gtk::Button,
    back: gtk::Button,
    next: gtk::Button,
    mix: gtk::Button,
    again: gtk::Button,
    line: gtk::Box,
    past: gtk::Label,
    total: gtk::Label,
    bar: Seek,
    pub now: RefCell<Playing>,
    point: Cell<Point>,
    checked: Cell<Instant>,
    /// Verdadeiro enquanto a barra anda sozinha, e não pela mão da pessoa.
    quiet: Cell<bool>,
    /// Enquanto estiver na mão da pessoa, a posição real não toma a barra de volta.
    drag: Cell<Drag>,
    /// Pedido agrupado de mudanças pelo teclado.
    hand: RefCell<Option<glib::SourceId>>,
    tick: RefCell<Option<glib::SourceId>>,
    me: Weak<Card>,
}

impl Card {
    pub fn new(full: bool, ask: Ask) -> Rc<Self> {
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["player"]).build();
        let top = gtk::Box::builder().spacing(px(if full { 14 } else { 12 })).build();
        let art = gtk::Stack::builder()
            .css_classes(["player-art"])
            .overflow(gtk::Overflow::Hidden)
            .valign(gtk::Align::Center)
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(240)
            .build();
        let side = px(if full { 60 } else { 42 });
        art.set_size_request(side, side);
        let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
        let (title, artist) = (ui::label("", "player-title"), ui::label("", "player-artist"));
        for l in [&title, &artist] {
            l.set_max_width_chars(1);
            l.set_hexpand(true);
            texts.append(l);
        }
        top.append(&art);
        top.append(&texts);
        root.append(&top);

        let button = |icon: &str, size, tip: &str, method: &'static str, class: &'static str| {
            let b = ui::icon_button(icon, px(size), tip, "round");
            // A dica taparia a barra do tempo, e o desenho já diz tudo.
            b.set_tooltip_text(None);
            let ask = ask.clone();
            b.connect_clicked(move |b| {
                play(b, class);
                ask.call(method);
            });
            b
        };
        let back = button("skip-back", 26, tr("Anterior"), "Previous", "to-left");
        let next = button("skip", 26, tr("Próxima"), "Next", "to-right");
        let morph = Morph::new(px(if full { 34 } else { 26 }));
        let b = gtk::Button::builder().child(&morph).css_classes(["round", "play"]).valign(gtk::Align::Center).build();
        let a = ask.clone();
        b.connect_clicked(move |_| a.call("PlayPause"));
        let mix = ui::icon_button("shuffle", px(20), tr("Aleatório"), "round");
        let again = ui::icon_button("repeat", px(20), tr("Repetir"), "round");
        for b in [&mix, &again] {
            b.add_css_class("mode");
        }

        let line = gtk::Box::builder().spacing(px(16)).css_classes(["seek"]).build();
        let (past, total) = (ui::label("", "seek-time"), ui::label("", "seek-time"));
        total.set_xalign(1.0);
        let bar = Seek::new();
        bar.update_property(&[gtk::accessible::Property::Label(tr("Posição na música"))]);
        line.append(&past);
        line.append(&bar);
        line.append(&total);
        if full {
            root.add_css_class("full");
            // Os das pontas ficam na linha da capa e do tempo, e a sobra se divide entre todos.
            let keys = gtk::Box::builder().css_classes(["player-keys"]).build();
            for (i, w) in [&mix, &back, &b, &next, &again].into_iter().enumerate() {
                if i > 0 {
                    keys.append(&gtk::Box::builder().hexpand(true).build());
                }
                keys.append(w);
            }
            root.append(&keys);
            root.append(&line);
        } else {
            top.append(&b);
        }
        let card = Rc::new_cyclic(|me| Card {
            root,
            full,
            ask,
            art,
            missing: Cell::default(),
            texts,
            title,
            artist,
            morph,
            play: b,
            back,
            next,
            mix,
            again,
            line,
            past,
            total,
            bar,
            now: RefCell::default(),
            point: Cell::new(Point::new(0, 1.0)),
            checked: Cell::new(Instant::now()),
            quiet: Cell::default(),
            drag: Cell::default(),
            hand: RefCell::default(),
            tick: RefCell::default(),
            me: me.clone(),
        });
        card.wire();
        card
    }

    fn wire(&self) {
        let me = self.me.clone();
        self.mix.connect_clicked(move |b| {
            if let Some(me) = me.upgrade() {
                play(b, "pop");
                me.ask.set("Shuffle", (!me.now.borrow().shuffle.unwrap_or(false)).to_variant());
            }
        });
        let me = self.me.clone();
        self.again.connect_clicked(move |b| {
            if let Some(me) = me.upgrade() {
                play(b, "turn");
                let to = me.now.borrow().repeat.unwrap_or(Loop::None).after();
                me.ask.set("LoopStatus", to.name().to_variant());
            }
        });
        let me = self.me.clone();
        self.bar.on_hand(move |hand| {
            let Some(me) = me.upgrade() else { return };
            match hand {
                Hand::Press => {
                    if let Some(t) = me.hand.take() {
                        t.remove();
                    }
                    me.drag.set(Drag::Held);
                }
                Hand::Release => {
                    if me.drag.replace(Drag::Idle) == Drag::Changed {
                        me.seek();
                    }
                    me.draw();
                }
                Hand::Cancel => {
                    me.drag.set(Drag::Idle);
                    me.draw();
                }
            }
        });
        let me = self.me.clone();
        self.bar.connect_value_changed(move |bar| {
            let Some(me) = me.upgrade().filter(|me| !me.quiet.get()) else { return };
            let text = clock((bar.value() * 1e6) as i64);
            me.past.set_label(&text);
            me.bar.update_property(&[gtk::accessible::Property::ValueText(&text)]);
            match me.drag.get() {
                Drag::Held | Drag::Changed => {
                    me.drag.set(Drag::Changed);
                    return;
                }
                Drag::Cancelled => return,
                Drag::Idle => {}
            }
            let m = me.me.clone();
            let id = glib::timeout_add_local_once(SETTLE, move || {
                if let Some(me) = m.upgrade() {
                    me.hand.take();
                    me.seek();
                }
            });
            if let Some(old) = me.hand.replace(Some(id)) {
                old.remove();
            }
        });
    }

    /// Pede o ponto que a pessoa escolheu e já conta a partir dele. Se o tocador não aceitar, a leitura seguinte corrige.
    fn seek(&self) {
        let (now, to) = (self.now.borrow(), (self.bar.value() * 1e6) as i64);
        if !now.seek || now.length <= 0 {
            return;
        }
        let from = self.point.get().now(now.on, now.length);
        self.ask.seek(&now.track, from, to);
        self.point.set(Point { at: to, since: Instant::now(), ..self.point.get() });
    }

    pub fn set(&self, p: Playing, point: Point) {
        let old = self.now.replace(p.clone());
        // Um arraste iniciado em outra música nunca manda um pedido para a nova.
        if old.track != p.track || old.title != p.title || old.artist != p.artist || !p.seek {
            if self.drag.get() != Drag::Idle {
                self.drag.set(Drag::Cancelled);
            }
            if let Some(t) = self.hand.take() {
                t.remove();
            }
        }
        self.point.set(point);
        self.checked.set(Instant::now());
        let first = old.name.is_empty();
        if first || (&old.title, &old.artist) != (&p.title, &p.artist) {
            self.title.set_label(&p.title);
            self.artist.set_label(&p.artist);
            if !first {
                play(&self.texts, "fresh");
            }
        }
        if first || old.art != p.art {
            self.cover();
        }
        self.back.set_sensitive(p.back);
        self.next.set_sensitive(p.next);
        self.morph.set(p.on, !first);
        let tip = if p.on { tr("Pausar") } else { tr("Tocar") };
        self.play.update_property(&[gtk::accessible::Property::Label(tip)]);
        // Quem não oferece deixa o lugar vazio, para os outros não mudarem de lugar.
        for (b, has, on, tip) in [
            (&self.mix, p.shuffle.is_some(), p.shuffle == Some(true), tr("Aleatório")),
            (&self.again, p.repeat.is_some(), !matches!(p.repeat, None | Some(Loop::None)), p.repeat.unwrap_or(Loop::None).title()),
        ] {
            b.set_opacity(if has { 1.0 } else { 0.0 });
            b.set_sensitive(has);
            if on {
                b.add_css_class("on")
            } else {
                b.remove_css_class("on")
            }
            b.set_tooltip_text(Some(tip));
            b.update_property(&[gtk::accessible::Property::Label(tip)]);
        }
        if let Some(i) = self.again.child().and_downcast::<Icon>() {
            i.set(if p.repeat == Some(Loop::Track) { "repeat-one" } else { "repeat" });
        }
        // Rádio e transmissão ao vivo não têm fim: sem barra.
        self.line.set_visible(p.length > 0);
        if p.length > 0 && old.length != p.length {
            self.quiet.set(true);
            self.bar.set_range(0.0, p.length as f64 / 1e6);
            self.bar.set_increments(5.0, 30.0);
            self.quiet.set(false);
            let text = clock(p.length);
            for l in [&self.past, &self.total] {
                l.set_width_chars(text.len() as i32);
            }
            self.total.set_label(&text);
        }
        self.bar.set_can_target(p.seek);
        self.bar.set_focusable(p.seek);
        self.bar.set_on(p.on);
        self.root.update_property(&[gtk::accessible::Property::Label(&tf!("{}, em {}", p.title, p.app))]);
        self.draw();
        self.run();
    }

    pub fn moved(&self, to: i64) {
        self.point.set(Point { at: to, since: Instant::now(), ..self.point.get() });
        self.draw();
    }

    /// Põe a barra e o relógio no ponto de agora.
    fn draw(&self) {
        if self.drag.get() != Drag::Idle || self.hand.borrow().is_some() {
            return;
        }
        let now = self.now.borrow();
        let at = self.point.get().now(now.on, now.length);
        self.quiet.set(true);
        self.bar.set_value(at as f64 / 1e6);
        self.quiet.set(false);
        let text = clock(at);
        if self.past.label() != text {
            self.past.set_label(&text);
            self.bar.update_property(&[gtk::accessible::Property::ValueText(&text)]);
        }
    }

    /// Conta o tempo só se houver o que contar.
    fn run(&self) {
        if let Some(t) = self.tick.take() {
            t.remove();
        }
        let now = self.now.borrow();
        if !(self.full && now.on && now.length > 0) {
            return;
        }
        let me = self.me.clone();
        let every = step(now.length, self.bar.width().max(px(200)));
        *self.tick.borrow_mut() = Some(glib::timeout_add_local(every, move || {
            let Some(me) = me.upgrade() else { return glib::ControlFlow::Break };
            me.draw();
            if me.checked.get().elapsed() > RECHECK {
                me.checked.set(Instant::now());
                let m = me.me.clone();
                me.ask.position(move |at| {
                    if let Some(me) = m.upgrade().filter(|me| me.drag.get() == Drag::Idle && me.hand.borrow().is_none()) {
                        me.moved(at);
                    }
                });
            }
            glib::ControlFlow::Continue
        }));
    }

    /// A capa que estava fica até a nova chegar.
    fn cover(&self) {
        self.missing.set(false);
        let Some(uri) = self.now.borrow().art.clone() else { return self.paint(None) };
        if let Some(t) = WEB.with_borrow(|all| all.iter().find(|(u, _)| *u == uri).map(|(_, t)| t.clone())) {
            return self.paint(Some(t));
        }
        // Com folga para uma tela de escala maior.
        let most = px(60) * self.root.scale_factor().max(2);
        let (me, text) = (self.me.clone(), uri.to_string());
        glib::spawn_future_local(async move {
            let t = gio::spawn_blocking(move || cover::read(&text, most)).await.ok().flatten();
            if let Some(t) = t.clone().filter(|_| cover::on_web(&uri)) {
                WEB.with_borrow_mut(|all| {
                    all.insert(0, (uri.clone(), t));
                    all.truncate(KEPT);
                });
            }
            // A música pode ter mudado enquanto isso.
            if let Some(me) = me.upgrade().filter(|me| me.now.borrow().art.as_ref() == Some(&uri)) {
                me.missing.set(t.is_none());
                me.paint(t);
            }
        });
    }

    pub fn retry(&self) {
        if self.missing.get() {
            self.cover();
        }
    }

    pub fn focus(&self) {
        self.play.grab_focus();
    }

    /// Sem capa, o ícone do aplicativo.
    fn paint(&self, cover: Option<gdk::Texture>) {
        let size = self.art.width_request();
        let w: gtk::Widget = match cover {
            Some(t) => {
                let pic = gtk::Picture::builder().paintable(&t).content_fit(gtk::ContentFit::Cover).can_shrink(true).build();
                // A capa pede o tamanho natural dela: presa numa caixa, ocupa só o quadrado.
                let hold = gtk::Overlay::builder().width_request(size).height_request(size).build();
                hold.add_overlay(&pic);
                hold.upcast()
            }
            None => {
                let entry = self.now.borrow().entry.clone();
                let app = Some(entry).filter(|e| !e.is_empty()).and_then(|e| apps::find(&format!("{e}.desktop")));
                match app.and_then(|a| a.icon()) {
                    Some(i) => ui::app_image(Some(&i), size).upcast(),
                    None => {
                        let i = Icon::new("music", px(25));
                        i.set_size_request(size, size);
                        i.upcast()
                    }
                }
            }
        };
        // A que está saindo some aos poucos. As mais velhas já podem ir.
        let now = self.art.visible_child();
        let mut next = self.art.first_child();
        while let Some(old) = next {
            next = old.next_sibling();
            if Some(&old) != now.as_ref() {
                self.art.remove(&old);
            }
        }
        self.art.add_child(&w);
        self.art.set_visible_child(&w);
    }

    /// O painel fechou ou o cartão saiu: nada continua contando.
    pub fn rest(&self) {
        self.drag.set(Drag::Idle);
        for id in [&self.tick, &self.hand] {
            if let Some(t) = id.take() {
                t.remove();
            }
        }
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        self.rest();
    }
}

// O desenho de tocar que vira o de pausar.

/// Duas metades, com quatro cantos cada uma: o triângulo partido ao meio e as duas barras.
const PLAY: [[(f32, f32); 4]; 2] =
    [[(7.3, 5.0), (12.95, 8.5), (12.95, 15.5), (7.3, 19.0)], [(12.95, 8.5), (18.6, 12.0), (18.6, 12.0), (12.95, 15.5)]];
const PAUSE: [[(f32, f32); 4]; 2] =
    [[(6.25, 5.1), (8.4, 5.1), (8.4, 18.9), (6.25, 18.9)], [(15.6, 5.1), (17.75, 5.1), (17.75, 18.9), (15.6, 18.9)]];
const TURN: f64 = 190_000.0;

mod imp {
    use super::*;
    use gtk::subclass::prelude::*;
    use gtk::{graphene, gsk};

    #[derive(Default)]
    pub struct Morph {
        pub size: Cell<i32>,
        /// 0 é tocar e 1 é pausar.
        pub at: Cell<f32>,
        pub to: Cell<f32>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Morph {
        const NAME: &'static str = "WindPlayPause";
        type Type = super::Morph;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Morph {}

    impl WidgetImpl for Morph {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (self.size.get(), self.size.get(), -1, -1)
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            let w = self.obj();
            let k = self.size.get() as f32 / 24.0;
            s.save();
            s.translate(&graphene::Point::new((w.width() - self.size.get()) as f32 / 2.0, (w.height() - self.size.get()) as f32 / 2.0));
            s.scale(k, k);
            let path = gsk::PathBuilder::new();
            let t = self.at.get();
            for (a, b) in PLAY.iter().zip(&PAUSE) {
                for (i, (p, q)) in a.iter().zip(b).enumerate() {
                    let (x, y) = (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
                    if i == 0 { path.move_to(x, y) } else { path.line_to(x, y) }
                }
                path.close();
            }
            let path = path.to_path();
            let round = gsk::Stroke::builder(1.7).line_join(gsk::LineJoin::Round).build();
            s.append_fill(&path, gsk::FillRule::Winding, &w.color());
            s.append_stroke(&path, &round, &w.color());
            s.restore();
        }
    }
}

glib::wrapper! {
    pub struct Morph(ObjectSubclass<imp::Morph>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Morph {
    fn new(size: i32) -> Self {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        let o: Self = glib::Object::builder()
            .property("can-target", false)
            .property("valign", gtk::Align::Center)
            .property("halign", gtk::Align::Center)
            .build();
        o.imp().size.set(size);
        o
    }

    fn set(&self, on: bool, slowly: bool) {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        let to = f32::from(u8::from(on));
        if self.imp().to.replace(to) == to && slowly {
            return;
        }
        if let Some(t) = self.imp().tick.take() {
            t.remove();
        }
        if !(slowly && moves() && self.is_mapped()) {
            self.imp().at.set(to);
            return self.queue_draw();
        }
        let (from, begin) = (self.imp().at.get(), Cell::new(None));
        let id = self.add_tick_callback(move |w, clock| {
            let now = clock.frame_time();
            let start = begin.get().unwrap_or(now);
            begin.set(Some(start));
            let t = (((now - start) as f64 / TURN).min(1.0)) as f32;
            // Rápido no começo, macio no fim.
            w.imp().at.set(from + (to - from) * (1.0 - (1.0 - t).powi(3)));
            w.queue_draw();
            if t < 1.0 {
                return glib::ControlFlow::Continue;
            }
            w.imp().tick.take();
            glib::ControlFlow::Break
        });
        *self.imp().tick.borrow_mut() = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_from_the_last_reading() {
        let p = Point { at: 10_000_000, rate: 2.0, since: Instant::now() - Duration::from_secs(3) };
        assert!((16_000_000..16_100_000).contains(&p.now(true, 60_000_000)));
        assert_eq!(p.now(false, 60_000_000), 10_000_000);
        assert_eq!(p.now(true, 12_000_000), 12_000_000);
        assert_eq!(Point::new(-5, 1.0).now(false, 10), 0);
    }

    #[test]
    fn writes_the_time() {
        assert_eq!([6_900_000, 374_000_000, 3_723_000_000, -1].map(clock), ["0:06", "6:14", "1:02:03", "0:00"]);
    }

    #[test]
    fn moves_often_only_in_short_songs() {
        let s = 1_000_000;
        assert_eq!(step(5 * s, 200), Duration::from_millis(100));
        assert_eq!(step(100 * s, 200), Duration::from_millis(250));
        assert_eq!(step(7200 * s, 200), Duration::from_millis(500));
    }
}
