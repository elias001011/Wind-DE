//! Layouts de janela: um quadro no alto mostra seis jeitos de dividir a tela. A janela em uso vai para a parte
//! escolhida, e a Wind pergunta qual das outras fica em cada lugar que sobrou.
//!
//! Quem move a janela é o compositor. Cada parte é uma região dele, com uma tecla que só a interface aperta.

use crate::areas::{Pictures, arrange};
use crate::config::Config;
use crate::dock::Dock;
use crate::i18n::tr;
use crate::ui::{self, Popup, px};
use crate::{shots, wl};
use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::fmt::Write;
use std::rc::Rc;
use std::time::Duration;

/// Uma parte da tela, em porcentagem da área livre.
struct Part {
    name: &'static str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

const fn part(name: &'static str, x: i32, y: i32, w: i32, h: i32) -> Part {
    Part { name, x, y, w, h }
}

const PARTS: [Part; 13] = [
    part("Metade esquerda", 0, 0, 50, 100),
    part("Metade direita", 50, 0, 50, 100),
    part("Dois terços à esquerda", 0, 0, 67, 100),
    part("Terço direito", 67, 0, 33, 100),
    part("Canto de cima, à esquerda", 0, 0, 50, 50),
    part("Canto de cima, à direita", 50, 0, 50, 50),
    part("Canto de baixo, à esquerda", 0, 50, 50, 50),
    part("Canto de baixo, à direita", 50, 50, 50, 50),
    part("Terço esquerdo", 0, 0, 33, 100),
    part("Terço do meio", 33, 0, 34, 100),
    part("Quarto esquerdo", 0, 0, 25, 100),
    part("Metade do meio", 25, 0, 50, 100),
    part("Quarto direito", 75, 0, 25, 100),
];

/// Cada layout, com as posições das partes dele em `PARTS`.
const LAYOUTS: [&[usize]; 6] = [&[0, 1], &[2, 3], &[0, 5, 7], &[4, 5, 6, 7], &[8, 9, 3], &[10, 11, 12]];

/// Miniatura de um layout e a folga em volta, que também recebe o clique das partes da borda.
const MINI: (i32, i32) = (72, 42);
const SLACK: i32 = 5;
/// Quanto a tela dos lugares espera pelas imagens das janelas antes de abrir sem elas.
const READY: Duration = Duration::from_millis(300);

/// As regiões e as teclas delas, para a configuração do compositor.
pub fn labwc() -> String {
    let (mut regions, mut keys) = (String::new(), String::new());
    for (i, (p, key)) in PARTS.iter().zip(wl::KEYS).enumerate() {
        let _ = writeln!(regions, r#"    <region name="wind-{i}" x="{}%" y="{}%" width="{}%" height="{}%" />"#, p.x, p.y, p.w, p.h);
        let _ = writeln!(
            keys,
            r#"    <keybind key="{key:#x}" layoutDependent="yes"><action name="SnapToRegion" region="wind-{i}" /></keybind>"#
        );
    }
    format!("  <regions>\n{regions}  </regions>\n  <keyboard>\n{keys}  </keyboard>\n")
}

/// Onde uma parte fica na área livre, já com o espaço entre janelas. É a mesma conta do compositor.
fn place(p: &Part, (w, h): (i32, i32), gap: i32) -> (i32, i32, i32, i32) {
    // Na borda da tela vai o espaço inteiro; entre duas janelas, metade para cada uma.
    let near = |at: i32| if at == 0 { gap } else { gap / 2 };
    let far = |end: i32| if end == 100 { gap } else { gap / 2 };
    let (left, right) = (w * p.x / 100 + near(p.x), w * (p.x + p.w) / 100 - far(p.x + p.w));
    let (top, bottom) = (h * p.y / 100 + near(p.y), h * (p.y + p.h) / 100 - far(p.y + p.h));
    (left, top, right - left, bottom - top)
}

pub struct Layouts {
    popup: Popup,
    config: Config,
    dock: Rc<Dock>,
    screen: wl::Commands,
    root: gtk::Overlay,
    /// Onde a prévia e os lugares são desenhados, na área livre inteira.
    stage: gtk::Fixed,
    preview: gtk::Box,
    pictures: Pictures,
    /// Partes ainda vazias e janelas que já têm lugar. Sem partes, é a barra que está aberta.
    left: RefCell<Vec<usize>>,
    used: RefCell<Vec<u32>>,
    /// Monitor da janela que abriu a barra.
    output: RefCell<String>,
    /// Um clique fora disto fecha.
    solid: RefCell<Option<gtk::Widget>>,
    /// Entre um lugar e outro a tela some por um instante, sem ter acabado.
    moving: Cell<bool>,
}

impl Layouts {
    pub fn new(app: &gtk::Application, config: Config, dock: Rc<Dock>, screen: wl::Commands) -> Rc<Self> {
        let popup = Popup::new(app, "wind-layouts", ui::Spot::Free);
        let root = gtk::Overlay::builder().hexpand(true).vexpand(true).build();
        root.set_child(Some(&gtk::Box::builder().build()));
        let stage = gtk::Fixed::new();
        root.add_overlay(&stage);
        popup.panel.append(&root);
        let me = Rc::new(Layouts {
            popup,
            config,
            pictures: Pictures::new(dock.clone()),
            dock,
            screen,
            root,
            stage,
            preview: gtk::Box::builder().css_classes(["layout-preview"]).build(),
            left: RefCell::default(),
            used: RefCell::default(),
            output: RefCell::default(),
            solid: RefCell::default(),
            moving: Cell::new(false),
        });

        let click = gtk::GestureClick::builder().button(0).build();
        let weak = Rc::downgrade(&me);
        click.connect_pressed(move |_, _, x, y| {
            let Some(me) = weak.upgrade() else { return };
            let at = gtk::graphene::Point::new(x as f32, y as f32);
            let inside = me.solid.borrow().as_ref().and_then(|s| s.compute_bounds(&me.root)).is_some_and(|b| b.contains_point(&at));
            if !inside {
                me.popup.close();
            }
        });
        me.root.add_controller(click);

        // Na escolha das janelas, Esc deixa só aquele lugar vazio.
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        let weak = Rc::downgrade(&me);
        keys.connect_key_pressed(move |_, key, _, _| match weak.upgrade() {
            Some(me) if key == gdk::Key::Escape && me.left.borrow().len() > 1 => {
                me.left.borrow_mut().remove(0);
                me.fill();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        me.popup.window.add_controller(keys);

        let weak = Rc::downgrade(&me);
        me.popup.on_change(move |open| {
            if let (false, Some(me)) = (open, weak.upgrade()) {
                me.clear();
                if !me.moving.get() {
                    me.pictures.clear();
                    me.left.borrow_mut().clear();
                }
            }
        });
        // Uma janela que fecha não pode continuar entre as que se escolhe.
        let weak = Rc::downgrade(&me);
        me.dock.on_windows(move || {
            if let Some(me) = weak.upgrade()
                && me.popup.is_open()
                && !me.left.borrow().is_empty()
            {
                me.fill();
            }
        });
        me
    }

    pub fn toggle(self: &Rc<Self>) {
        if self.popup.is_open() {
            return self.popup.close();
        }
        // Sem janela em uso, ou com um jogo em tela cheia, não há o que dividir.
        let active = self.dock.active();
        let Some((id, _, window)) = self.dock.all_windows().into_iter().find(|w| Some(w.0) == active) else { return };
        if window.fullscreen || self.moving.get() {
            return;
        }
        let monitors = gdk::Display::default().map(|d| d.monitors());
        let home = monitors.and_then(|m| m.iter::<gdk::Monitor>().flatten().find(|m| m.connector().is_some_and(|c| c == window.output)));
        self.popup.set_home(home);
        self.output.replace(window.output.clone());
        self.used.replace(vec![id]);
        self.bar(id, &window);
        self.popup.open();
        let first = self.solid.borrow().as_ref().and_then(|bar| bar.first_child()?.first_child());
        if let Some(b) = first {
            b.grab_focus();
        }
        GtkWindowExt::set_focus_visible(&self.popup.window, true);
    }

    fn clear(&self) {
        while let Some(c) = self.stage.first_child() {
            self.stage.remove(&c);
        }
        if let Some(s) = self.solid.take().filter(|s| s.parent().as_ref() == Some(self.root.upcast_ref())) {
            self.root.remove_overlay(&s);
        }
    }

    /// Tamanho da área livre. Antes de a tela aparecer, é o que ela deve ter.
    fn size(&self) -> (i32, i32) {
        (self.popup.window.width(), self.popup.window.height())
    }

    fn at(&self, n: usize) -> (i32, i32, i32, i32) {
        place(&PARTS[n], self.size(), self.config.get().windows.gap)
    }

    /// A barra com os layouts.
    fn bar(self: &Rc<Self>, id: u32, window: &wl::Window) {
        self.clear();
        let bar = gtk::Grid::builder().css_classes(["layout-bar"]).halign(gtk::Align::Center).valign(gtk::Align::Start).build();
        bar.set_margin_top(px(10));
        // Duas fileiras de três: compacta, como um quadro.
        for (i, layout) in LAYOUTS.into_iter().enumerate() {
            bar.attach(&self.mini(layout, id, window), i as i32 % 3, i as i32 / 3, 1, 1);
        }
        self.root.add_overlay(&bar);
        self.solid.replace(Some(bar.upcast()));
    }

    /// Um layout em miniatura: cada parte é um botão.
    fn mini(self: &Rc<Self>, layout: &'static [usize], id: u32, window: &wl::Window) -> gtk::Fixed {
        let (w, h, slack) = (px(MINI.0), px(MINI.1), px(SLACK));
        let mini = gtk::Fixed::builder().css_classes(["layout"]).build();
        for &n in layout {
            let p = &PARTS[n];
            // Nas bordas o botão vai até o fim da folga, para o clique não precisar ser certeiro.
            let edge = |at: i32, all: i32| match at {
                0 => 0,
                100 => all + 2 * slack,
                _ => slack + all * at / 100,
            };
            let (left, top) = (edge(p.x, w), edge(p.y, h));
            let (right, bottom) = (edge(p.x + p.w, w), edge(p.y + p.h, h));
            let face = gtk::Box::builder().css_classes(["layout-part"]).hexpand(true).vexpand(true).build();
            face.set_margin_start(if p.x == 0 { slack } else { 1 });
            face.set_margin_top(if p.y == 0 { slack } else { 1 });
            face.set_margin_end(if p.x + p.w == 100 { slack } else { 1 });
            face.set_margin_bottom(if p.y + p.h == 100 { slack } else { 1 });
            let b = gtk::Button::builder().child(&face).css_classes(["layout-spot"]).build();
            b.set_size_request(right - left, bottom - top);
            b.update_property(&[gtk::accessible::Property::Label(tr(p.name))]);
            mini.put(&b, left as f64, top as f64);

            // Passar o mouse e andar com o teclado são a mesma escolha.
            let over = gtk::EventControllerMotion::new();
            let button = b.downgrade();
            over.connect_enter(move |_, _, _| {
                if let Some(b) = button.upgrade().filter(|b| !b.is_focus()) {
                    b.grab_focus();
                    if let Some(w) = b.root().and_downcast::<gtk::Window>() {
                        GtkWindowExt::set_focus_visible(&w, false);
                    }
                }
            });
            b.add_controller(over);
            let (weak, group) = (Rc::downgrade(self), mini.downgrade());
            b.connect_state_flags_changed(move |b, before| {
                let on = b.state_flags().contains(gtk::StateFlags::FOCUSED);
                if on != before.contains(gtk::StateFlags::FOCUSED)
                    && let (Some(me), Some(g)) = (weak.upgrade(), group.upgrade())
                {
                    if on {
                        g.add_css_class("now");
                        me.show(n);
                    } else {
                        g.remove_css_class("now");
                    }
                }
            });
            let (weak, window) = (Rc::downgrade(self), window.clone());
            b.connect_clicked(move |_| {
                if let Some(me) = weak.upgrade() {
                    *me.left.borrow_mut() = layout.iter().copied().filter(|m| *m != n).collect();
                    me.put(id, &window, n);
                }
            });
        }
        mini
    }

    /// Mostra na tela onde a janela vai ficar.
    fn show(self: &Rc<Self>, n: usize) {
        if !self.left.borrow().is_empty() {
            return;
        }
        if self.size().0 < 2 {
            // A tela ainda não apareceu: o foco chega antes da medida.
            let me = self.clone();
            glib::timeout_add_local_once(Duration::from_millis(16), move || {
                if me.popup.is_open() && me.preview.parent().is_none() {
                    me.show(n);
                }
            });
            return;
        }
        let (x, y, w, h) = self.at(n);
        self.preview.set_size_request(w, h);
        match self.preview.parent() {
            Some(_) => self.stage.move_(&self.preview, x as f64, y as f64),
            None => self.stage.put(&self.preview, x as f64, y as f64),
        }
    }

    /// Põe a janela na parte `n` e segue para o próximo lugar vazio.
    fn put(self: &Rc<Self>, id: u32, window: &wl::Window, n: usize) {
        if !self.used.borrow().contains(&id) {
            self.used.borrow_mut().push(id);
        }
        self.moving.set(true);
        self.popup.close_now();
        // O compositor precisa saber que esta tela saiu, para a janela poder ficar em uso.
        if let Some(d) = gdk::Display::default() {
            d.sync();
        }
        self.screen.send(wl::Command::Press(Box::new(window.clone()), n, None));
        let me = self.clone();
        glib::spawn_future_local(async move { me.next().await });
    }

    /// As janelas que podem ir para um lugar vazio: desta área e deste monitor, ainda sem lugar.
    fn free(&self) -> Vec<(u32, String, wl::Window)> {
        let (used, output) = (self.used.borrow(), self.output.borrow());
        let mut all = self.dock.all_windows();
        all.retain(|w| !used.contains(&w.0) && w.2.output == *output && self.dock.places.here(w.0));
        all
    }

    async fn next(self: Rc<Self>) {
        let free = self.free();
        if free.is_empty() || self.left.borrow().is_empty() {
            self.moving.set(false);
            self.pictures.clear();
            self.left.borrow_mut().clear();
            return;
        }
        if !free.iter().any(|w| self.pictures.has(w.0)) {
            let (tx, rx) = async_channel::unbounded();
            let most = ui::screen().map_or(960, |s| s.0 / 2);
            std::thread::spawn(move || shots::take(most, tx));
            let me = self.clone();
            let collect = glib::spawn_future_local(async move {
                while let Ok(s) = rx.recv().await {
                    me.pictures.keep(s);
                }
            });
            let _ = glib::future_with_timeout(READY, collect).await;
        }
        self.popup.open();
        self.moving.set(false);
        GtkWindowExt::set_focus_visible(&self.popup.window, true);
        // A medida da área só existe depois de a tela aparecer.
        while self.popup.is_open() && self.size().0 < 2 {
            glib::timeout_future(Duration::from_millis(8)).await;
        }
        if self.popup.is_open() {
            self.fill();
        }
    }

    /// O lugar da vez com as janelas para escolher, e os outros só marcados.
    fn fill(self: &Rc<Self>) {
        self.clear();
        let free = self.free();
        let left = self.left.borrow().clone();
        let Some((&now, rest)) = left.split_first().filter(|_| !free.is_empty()) else {
            return self.popup.close();
        };
        for &n in rest {
            let (x, y, w, h) = self.at(n);
            let wait = gtk::Box::builder().css_classes(["layout-wait"]).build();
            wait.set_size_request(w, h);
            self.stage.put(&wait, x as f64, y as f64);
        }
        let (x, y, w, h) = self.at(now);
        let panel = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["layout-pick"]).build();
        panel.set_size_request(w, h);
        panel.set_overflow(gtk::Overflow::Hidden);
        let title = ui::label(tr("O que vai aqui?"), "layout-title");
        title.set_halign(gtk::Align::Center);
        title.set_margin_top(px(28));
        let hint = ui::label(tr("Esc deixa o lugar vazio"), "dim");
        hint.set_halign(gtk::Align::Center);
        hint.set_margin_bottom(px(24));

        let (gap, caption) = (px(28), px(40));
        let sizes: Vec<_> = free.iter().map(|w| self.pictures.size_of(w.0)).collect();
        let (cols, fit) = arrange(&sizes, w - 2 * px(32), h - px(150), gap, caption);
        let middle = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(gap / 2)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .vexpand(true)
            .build();
        let mut first = None;
        for (line, sizes) in free.chunks(cols).zip(fit.chunks(cols)) {
            let row = gtk::Box::builder().spacing(gap).halign(gtk::Align::Center).build();
            for ((id, key, window), size) in line.iter().zip(sizes) {
                let card = self.card(*id, key, window, *size, now);
                row.append(&card);
                first.get_or_insert(card);
            }
            middle.append(&row);
        }
        panel.append(&title);
        panel.append(&middle);
        panel.append(&hint);
        self.stage.put(&panel, x as f64, y as f64);
        self.solid.replace(Some(panel.upcast()));
        if let Some(b) = first {
            b.grab_focus();
        }
    }

    fn card(self: &Rc<Self>, id: u32, key: &str, window: &wl::Window, (w, h): (i32, i32), n: usize) -> gtk::Button {
        let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        column.append(&self.pictures.show(id, key, (w, h), "area-shot"));
        let line = gtk::Box::builder().spacing(px(8)).halign(gtk::Align::Center).margin_top(px(12)).build();
        line.append(&ui::app_image(Some(&self.pictures.icon(key)), px(20)));
        let name = if window.title.is_empty() { key } else { &window.title };
        let title = ui::label(name, "area-title");
        // O nome nunca alarga a imagem.
        title.set_max_width_chars(((w - px(28)) / px(9)).max(4));
        line.append(&title);
        line.set_size_request(1, -1);
        column.append(&line);
        let b = gtk::Button::builder().child(&column).css_classes(["area-window"]).valign(gtk::Align::End).build();
        b.update_property(&[gtk::accessible::Property::Label(name)]);
        let (weak, window) = (Rc::downgrade(self), window.clone());
        b.connect_clicked(move |_| {
            if let Some(me) = weak.upgrade() {
                me.left.borrow_mut().retain(|m| *m != n);
                me.put(id, &window, n);
            }
        });
        b
    }
}

/// Quanto a lingueta espera por alguém antes de sumir, e quanto o compositor tem para dizer onde está o ponteiro.
const WAIT: Duration = Duration::from_millis(3500);
const PROBE: Duration = Duration::from_millis(700);
/// Altura da lingueta, e a parte do alto em que o ponteiro está quando a janela é solta ali.
const TAB: i32 = 34;
const EDGE: f64 = 12.0;

/// A lingueta que oferece os layouts depois que uma janela é levada até o alto da tela.
///
/// Enquanto a janela é arrastada o compositor fica com o mouse só para ele e não avisa ninguém. O que dá para ver é o fim:
/// a janela acabou de ser maximizada e o ponteiro está na borda de cima. Maximizar pelo botão ou pelo teclado não passa
/// por ali. Nada fica ligado: a janela desta peça só existe entre a soltura e a resposta.
pub struct Offer {
    app: gtk::Application,
    config: Config,
    dock: Rc<Dock>,
    open: Box<dyn Fn()>,
    /// Janelas que não estavam maximizadas da última vez.
    loose: RefCell<Vec<u32>>,
    window: RefCell<Option<gtk::ApplicationWindow>>,
}

impl Offer {
    pub fn new(app: &gtk::Application, config: Config, dock: Rc<Dock>, open: impl Fn() + 'static) -> Rc<Self> {
        let me = Rc::new(Offer { app: app.clone(), config, dock, open: Box::new(open), loose: RefCell::default(), window: RefCell::default() });
        let weak = Rc::downgrade(&me);
        me.dock.on_windows(move || {
            if let Some(me) = weak.upgrade() {
                me.look();
            }
        });
        me
    }

    fn look(self: &Rc<Self>) {
        let all = self.dock.all_windows();
        let now = all.iter().find(|(id, _, w)| w.active && w.maximized && !w.fullscreen && self.loose.borrow().contains(id));
        let now = now.map(|(_, _, w)| w.clone());
        self.loose.replace(all.iter().filter(|(_, _, w)| !w.maximized && !w.fullscreen).map(|(id, ..)| *id).collect());
        let w = self.config.get().windows;
        match now {
            Some(window) if w.snap && w.maximize && w.offer => self.probe(&window),
            // A janela voltou ao tamanho de antes, ou outra veio para a frente.
            None if !all.iter().any(|(_, _, w)| w.active && w.maximized) => self.close(),
            _ => {}
        }
    }

    fn close(&self) {
        if let Some(w) = self.window.take() {
            w.destroy();
        }
    }

    fn close_in(self: &Rc<Self>, w: &gtk::ApplicationWindow, time: Duration, still: impl Fn() -> bool + 'static) {
        let (me, w) = (Rc::downgrade(self), w.downgrade());
        glib::timeout_add_local_once(time, move || {
            if let (Some(me), Some(w)) = (me.upgrade(), w.upgrade())
                && me.window.borrow().as_ref() == Some(&w)
                && still()
            {
                me.close();
            }
        });
    }

    /// Uma faixa transparente no alto descobre se o ponteiro está lá. Se estiver, a lingueta aparece nela.
    fn probe(self: &Rc<Self>, window: &wl::Window) {
        self.close();
        let w = gtk::ApplicationWindow::builder().application(&self.app).css_classes(["wind-popup"]).build();
        w.init_layer_shell();
        w.set_namespace(Some("wind-oferta"));
        w.set_layer(Layer::Overlay);
        w.set_keyboard_mode(KeyboardMode::None);
        w.set_exclusive_zone(-1);
        for e in [Edge::Top, Edge::Left, Edge::Right] {
            w.set_anchor(e, true);
        }
        let monitors = gdk::Display::default().map(|d| d.monitors());
        let home = monitors.and_then(|m| m.iter::<gdk::Monitor>().flatten().find(|m| m.connector().is_some_and(|c| c == window.output)));
        w.set_monitor(home.as_ref());

        // O desenho de um dos layouts, pequeno.
        let parts = gtk::Box::builder().css_classes(["layout"]).halign(gtk::Align::Center).valign(gtk::Align::Center).spacing(2).build();
        for _ in 0..3 {
            parts.append(&gtk::Box::builder().css_classes(["layout-part"]).build());
        }
        let tab = gtk::Button::builder().child(&parts).css_classes(["layout-tab"]).halign(gtk::Align::Center).valign(gtk::Align::Start).build();
        tab.set_size_request(px(96), px(TAB));
        tab.set_opacity(0.0);
        tab.update_property(&[gtk::accessible::Property::Label(tr("Layouts de janela"))]);
        let strip = gtk::CenterBox::builder().css_classes(["layout-offer"]).hexpand(true).height_request(px(TAB)).build();
        strip.set_center_widget(Some(&tab));
        w.set_child(Some(&strip));

        let here = Rc::new(Cell::new(false));
        let over = gtk::EventControllerMotion::new();
        let (weak, win, t, seen) = (Rc::downgrade(self), w.downgrade(), tab.clone(), here.clone());
        over.connect_enter(move |_, _, y| {
            let (Some(me), Some(w)) = (weak.upgrade(), win.upgrade()) else { return };
            if y > EDGE || seen.replace(true) {
                return;
            }
            t.set_opacity(1.0);
            // O resto da faixa deixa o mouse passar para a janela de baixo.
            if let (Some(s), Some(b)) = (w.surface(), t.compute_bounds(&w)) {
                let area = gtk::cairo::RectangleInt::new(b.x() as i32, 0, b.width() as i32, b.height() as i32);
                s.set_input_region(Some(&gtk::cairo::Region::create_rectangle(&area)));
            }
            me.close_in(&w, WAIT, || true);
        });
        strip.add_controller(over);
        // Puxar o ponteiro para dentro dela já abre. Parado na borda, onde a janela foi solta, ainda não.
        let inside = gtk::EventControllerMotion::new();
        let (weak, seen) = (Rc::downgrade(self), here.clone());
        inside.connect_motion(move |_, _, y| {
            if let Some(me) = weak.upgrade().filter(|_| seen.get() && y > EDGE) {
                // Fora do evento: quem o recebe deixa de existir aqui.
                glib::idle_add_local_once(move || me.accept());
            }
        });
        tab.add_controller(inside);
        let weak = Rc::downgrade(self);
        tab.connect_clicked(move |_| {
            if let Some(me) = weak.upgrade() {
                glib::idle_add_local_once(move || me.accept());
            }
        });
        w.present();
        self.window.replace(Some(w.clone()));
        // O compositor só confere quem está embaixo do ponteiro quando algo se move. Trazer para a frente a janela que já
        // está nela não muda nada na tela e faz ele conferir, com a faixa já no lugar.
        for wait in [60, 200] {
            let (window, seen) = (window.clone(), here.clone());
            glib::timeout_add_local_once(Duration::from_millis(wait), move || {
                if !seen.get() {
                    window.activate();
                }
            });
        }
        self.close_in(&w, PROBE, move || !here.get());
    }

    fn accept(&self) {
        if self.window.borrow().is_some() {
            self.close();
            (self.open)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_layout_cobre_a_tela_uma_vez() {
        for l in LAYOUTS {
            for (x, y) in (0..100).flat_map(|x| (0..100).map(move |y| (x, y))) {
                let n = l.iter().map(|n| &PARTS[*n]).filter(|p| (p.x..p.x + p.w).contains(&x) && (p.y..p.y + p.h).contains(&y)).count();
                assert_eq!(n, 1, "{l:?} em {x},{y}");
            }
        }
        assert!(PARTS.len() <= wl::KEYS.len());
    }

    #[test]
    fn partes_vizinhas_ficam_com_o_espaco_escolhido() {
        let size = (1920, 996);
        let (l, r) = (place(&PARTS[0], size, 8), place(&PARTS[1], size, 8));
        assert_eq!(l, (8, 8, 948, 980));
        assert_eq!(r.0 - (l.0 + l.2), 8);
        assert_eq!(r.0 + r.2, 1912);
    }

    #[test]
    fn toda_parte_tem_a_sua_tecla() {
        let text = labwc();
        assert_eq!(text.matches("<region ").count(), PARTS.len());
        assert_eq!(text.matches("SnapToRegion").count(), PARTS.len());
        assert!(text.contains(r#"key="0xfd01""#));
    }
}
