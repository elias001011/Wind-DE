//! Peças da dock, da ilha e do que abre delas. As que servem a qualquer programa vêm de `wind_ui`.

use crate::config::{Bar, Side};
use crate::icon::Icon;
use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub use wind_ui::pieces::{
    Entry, app_image, clear, close_menu, dash, filled, icon_button, label, menu, menu_at, menus_open, note, on_menu_key, on_menus,
    on_right_click, set_app_icon, show,
};
pub use wind_ui::rise::Rise;
pub use wind_ui::style::{fit, own_env, prepare, px, pxf, recolor, scale, screen, style};

/// Altura padrão da dock e da ilha, e a folga delas até as bordas da tela.
const BAR: i32 = 68;
const BOTTOM: i32 = 10;
const SIDE: i32 = 12;
/// Espaço em volta das barras para a sombra delas.
pub const SHADE: i32 = 10;
/// Quanto os painéis e os avisos andam ao aparecer.
pub const RISE: i32 = 36;
/// Folga entre a dock e uma janela maximizada.
const AIR: i32 = 6;

thread_local! {
    /// Conector do monitor principal.
    static MAIN: RefCell<String> = const { RefCell::new(String::new()) };
    /// Muda a cada tecla usada nas barras.
    static BAR_ROUND: Cell<u32> = const { Cell::new(0) };
    static BAR_FOCUS: Cell<bool> = const { Cell::new(false) };
    static LOOK: Cell<Bar> = Cell::new(Bar::default());
    /// Ícones das barras com o tamanho deles na barra padrão.
    static BAR_ICONS: RefCell<Vec<(glib::WeakRef<Icon>, i32)>> = const { RefCell::new(Vec::new()) };
    static ON_BUSY: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    static POPUPS: RefCell<Vec<Popup>> = const { RefCell::new(Vec::new()) };
}

/// Aparência das barras em uso.
pub fn look() -> Bar {
    LOOK.get()
}

pub fn set_look(b: Bar) {
    LOOK.set(b);
    wind_ui::style::set_bars(b.size as f64 / BAR as f64, 1.0 - b.clear as f64 / 100.0);
    BAR_ICONS.with_borrow_mut(|all| {
        all.retain(|(i, size)| i.upgrade().map(|i| i.resize(bar_px(*size))).is_some());
    });
}

/// Medida do que fica dentro das barras: acompanha também o tamanho escolhido para elas.
pub fn bar_px(n: i32) -> i32 {
    (n as f64 * scale() * look().size as f64 / BAR as f64).round() as i32
}

/// Ícone de uma barra: muda de tamanho junto com ela.
pub fn bar_icon(name: &str, size: i32) -> Icon {
    let i = Icon::new(name, bar_px(size));
    BAR_ICONS.with_borrow_mut(|all| all.push((i.downgrade(), size)));
    i
}

/// Espessura da barra, com o espaço da sombra quando ela flutua.
pub fn bar_thickness() -> i32 {
    px(look().size) + if look().full { 0 } else { 2 * SHADE }
}

/// O lado da tela onde as barras estão e o sentido delas.
pub fn axis() -> gtk::Orientation {
    if look().side.vertical() { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }
}

fn edge() -> Edge {
    match look().side {
        Side::Bottom => Edge::Bottom,
        Side::Top => Edge::Top,
        Side::Left => Edge::Left,
        Side::Right => Edge::Right,
    }
}

/// Para onde os menus das barras abrem: longe da borda.
pub fn away() -> gtk::PositionType {
    match look().side {
        Side::Bottom => gtk::PositionType::Top,
        Side::Top => gtk::PositionType::Bottom,
        Side::Left => gtk::PositionType::Right,
        Side::Right => gtk::PositionType::Left,
    }
}

/// De onde vem o que abre das barras: do lado em que elas estão, `n` pontos antes do lugar.
pub fn from_bar(n: i32) -> (i32, i32) {
    match look().side {
        Side::Bottom => (0, n),
        Side::Top => (0, -n),
        Side::Left => (-n, 0),
        Side::Right => (n, 0),
    }
}

/// Folga de um menu até o botão da barra que o abriu.
pub fn offset_away(pop: &gtk::Popover, n: i32) {
    match look().side {
        Side::Bottom => pop.set_offset(0, -n),
        Side::Top => pop.set_offset(0, n),
        Side::Left => pop.set_offset(n, 0),
        Side::Right => pop.set_offset(-n, 0),
    }
}

/// Distância entre a borda da tela e o que abre a partir das barras.
fn clearance() -> i32 {
    let b = look();
    match (b.full, b.hide) {
        // Escondida, a barra não reserva espaço; os painéis contam com ela, que aparece junto.
        (false, true) => px(b.size) + BOTTOM,
        (true, true) => px(b.size),
        (false, false) => -AIR,
        (true, false) => 0,
    }
}

/// Monitor onde ficam a dock, a ilha e o que abre delas. `None` com um monitor só, que não precisa dizer.
pub fn main_monitor() -> Option<gdk::Monitor> {
    let monitors = gdk::Display::default()?.monitors();
    if monitors.n_items() < 2 {
        return None;
    }
    let name = MAIN.with_borrow(|n| n.clone());
    let all: Vec<gdk::Monitor> = monitors.iter::<gdk::Monitor>().flatten().collect();
    all.iter()
        .find(|m| m.connector().is_some_and(|c| c == name))
        .or(all.iter().min_by_key(|m| (m.geometry().x(), m.geometry().y())))
        .cloned()
}

pub fn set_main_monitor(connector: &str) {
    MAIN.replace(connector.into());
}

/// Altura do menu iniciar: cerca de 70% da tela, com um máximo para monitores altos.
pub fn menu_height(screen_h: i32) -> i32 {
    let bar = if look().side.vertical() { 0 } else { px(look().size) + BOTTOM };
    let room = screen_h - bar - 2 * SIDE - 10;
    (screen_h as f64 * 0.685).round().clamp(px(740) as f64, px(880) as f64).min(room as f64) as i32
}

/// Janela da dock ou da ilha. O lugar vem depois, em `place_bar`.
pub fn bar(app: &gtk::Application, name: &str) -> gtk::ApplicationWindow {
    let w = gtk::ApplicationWindow::builder().application(app).css_classes(["wind-bar"]).resizable(false).build();
    w.init_layer_shell();
    w.set_namespace(Some(name));
    w.set_layer(Layer::Top);
    w.set_keyboard_mode(KeyboardMode::None);
    w.connect_is_active_notify(|w| {
        // O foco sai e volta quando se liga um teclado ou se abre um menu da própria barra: espera assentar.
        let w = w.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
            if let Some(w) = w.upgrade().filter(|w| !w.is_active()) {
                leave_bar(&w);
            }
        });
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = w.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| match (key, weak.upgrade()) {
        (gdk::Key::Escape, Some(w)) => {
            leave_bar(&w);
            glib::Propagation::Stop
        }
        (_, Some(w)) => {
            stay_on_bar(&w);
            glib::Propagation::Proceed
        }
        _ => glib::Propagation::Proceed,
    });
    w.add_controller(keys);
    w
}

/// O lugar de uma barra ao longo da borda.
#[derive(Clone, Copy, PartialEq)]
pub enum Seat {
    /// A dock.
    Middle,
    /// A ilha.
    End,
    /// O botão de atalhos.
    Start,
}

/// Prende a barra no lado escolhido.
pub fn place_bar(w: &gtk::ApplicationWindow, seat: Seat) {
    let b = look();
    let edge = edge();
    let corner = seat != Seat::Middle;
    let corner_edge = match (seat, b.side.vertical()) {
        (Seat::Start, true) => Edge::Top,
        (Seat::Start, false) => Edge::Left,
        (_, true) => Edge::Bottom,
        (_, false) => Edge::Right,
    };
    w.set_monitor(main_monitor().as_ref());
    let across = if b.side.vertical() { [Edge::Top, Edge::Bottom] } else { [Edge::Left, Edge::Right] };
    for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        w.set_anchor(e, e == edge || (b.full && across.contains(&e)) || (corner && e == corner_edge));
        w.set_margin(
            e,
            match e {
                _ if b.full => 0,
                _ if e == edge => BOTTOM - SHADE,
                _ if corner && e == corner_edge => SIDE - SHADE,
                _ => 0,
            },
        );
    }
    // De ponta a ponta, quem dá o comprimento é o compositor.
    w.set_resizable(b.full);
    let zone = if b.full { px(b.size) } else { px(b.size) + BOTTOM + AIR };
    w.set_exclusive_zone(if corner || b.hide { -1 } else { zone });
}

/// O canto de cima à esquerda de uma peça nossa, contado do canto do monitor de tamanho `screen`.
pub fn corner_of(w: &gtk::Window, screen: (i32, i32)) -> (i32, i32) {
    let b = look();
    // Quem respeita o lugar guardado pela dock fica fora dele.
    let deep = match (b.hide, b.full) {
        (true, _) => 0,
        (_, true) => px(b.size),
        _ => px(b.size) + BOTTOM + AIR,
    };
    let room = |side: Side| if w.exclusive_zone() == 0 && b.side == side { deep } else { 0 };
    let along = |start: Edge, end: Edge, long: i32, own: i32, (before, after): (i32, i32)| match (w.is_anchor(start), w.is_anchor(end)) {
        (true, false) => before + w.margin(start),
        (false, true) => long - after - w.margin(end) - own,
        _ => before + (long - before - after - own) / 2,
    };
    (
        along(Edge::Left, Edge::Right, screen.0, w.width(), (room(Side::Left), room(Side::Right))),
        along(Edge::Top, Edge::Bottom, screen.1, w.height(), (room(Side::Top), room(Side::Bottom))),
    )
}

/// O monitor em que uma peça nossa está.
pub fn monitor_of(w: &gtk::Window) -> Option<gdk::Monitor> {
    WidgetExt::display(w).monitor_at_surface(&w.surface()?)
}

/// Onde estão as nossas peças que ficam por cima das janelas, como a dock, a ilha e os avisos: monitor, canto e tamanho.
pub fn pieces_on_screen() -> Vec<(Option<String>, (i32, i32, i32, i32))> {
    let all = gtk::Window::list_toplevels().into_iter().filter_map(|w| w.downcast::<gtk::Window>().ok());
    all.filter(|w| w.is_layer_window() && w.is_mapped() && matches!(w.layer(), Layer::Top | Layer::Overlay))
        .filter_map(|w| {
            let m = monitor_of(&w)?;
            let (x, y) = corner_of(&w, (m.geometry().width(), m.geometry().height()));
            Some((m.connector().map(|c| c.to_string()), (x, y, w.width(), w.height())))
        })
        .collect()
}

/// Onde uma janela encosta nas barras: pontos 3 px para dentro da tela, ao longo delas, em um monitor
/// de `screen`. `dock`, `island` e `quick` são os comprimentos delas, sem a sombra; sem o botão de atalhos, `quick` é 0.
pub fn reach(screen: (i32, i32), dock: i32, island: i32, quick: i32) -> Vec<(i32, i32)> {
    /// Mais curto do que qualquer janela.
    const STEP: i32 = 48;
    let b = look();
    let (long, deep) = if b.side.vertical() { (screen.1, screen.0) } else { screen };
    let mut ranges = match b.full {
        true => vec![(0, long - 1)],
        false => vec![((long - dock) / 2, (long + dock) / 2), (long - SIDE - island, long - SIDE)],
    };
    if !b.full && quick > 0 {
        ranges.push((SIDE, SIDE + quick));
    }
    let far = px(b.size) + if b.full { 0 } else { BOTTOM } + 3;
    let across = if matches!(b.side, Side::Top | Side::Left) { far } else { deep - 1 - far };
    let along = ranges.into_iter().flat_map(|(a, b)| {
        let n = ((b - a) / STEP).max(1);
        (0..=n).map(move |i| a + (b - a) * i / n)
    });
    along.map(|t| if b.side.vertical() { (across, t) } else { (t, across) }).collect()
}

/// Ajusta a janela ao que tem dentro. De ponta a ponta, só a espessura vem de dentro.
pub fn fit_bar(w: &gtk::ApplicationWindow) {
    if look().full {
        w.set_default_size(0, 0);
    } else {
        w.set_default_size(-1, -1);
    }
}

/// Algo está aberto a partir das barras, ou o teclado está nelas?
pub fn busy() -> bool {
    menus_open() || BAR_FOCUS.get() || POPUPS.with_borrow(|all| all.iter().any(Popup::is_open))
}

/// Chama `f` quando `busy` pode ter mudado.
pub fn on_busy(f: impl Fn() + 'static) {
    ON_BUSY.set(Some(Rc::new(f)));
    on_menus(busy_changed);
}

fn busy_changed() {
    let f = ON_BUSY.with_borrow(|f| f.clone());
    if let Some(f) = f {
        f();
    }
}

/// Leva o teclado para uma barra, em `first`. Setas andam, Enter abre e Esc devolve.
/// Parado por uns segundos, o teclado também volta para a janela: com a barra em foco ela não recebe cliques.
pub fn focus_bar(w: &gtk::ApplicationWindow, first: &impl IsA<gtk::Widget>) {
    close_popups();
    BAR_FOCUS.set(true);
    busy_changed();
    first.grab_focus();
    GtkWindowExt::set_focus_visible(w, true);
    w.set_keyboard_mode(KeyboardMode::Exclusive);
    stay_on_bar(w);
}

fn stay_on_bar(w: &gtk::ApplicationWindow) {
    BAR_ROUND.set(BAR_ROUND.get() + 1);
    let (mine, w) = (BAR_ROUND.get(), w.downgrade());
    glib::timeout_add_local_once(std::time::Duration::from_secs(8), move || {
        if let Some(w) = w.upgrade().filter(|_| BAR_ROUND.get() == mine) {
            leave_bar(&w);
        }
    });
}

fn leave_bar(w: &gtk::ApplicationWindow) {
    if w.keyboard_mode() != KeyboardMode::None {
        w.set_keyboard_mode(KeyboardMode::None);
        GtkWindowExt::set_focus_visible(w, false);
        GtkWindowExt::set_focus(w, None::<&gtk::Widget>);
        BAR_FOCUS.set(false);
        busy_changed();
    }
}

/// Fecha menu, painel e listas, para uma pergunta aparecer sozinha.
pub fn close_popups() {
    let all = POPUPS.with_borrow(|all| all.clone());
    all.iter().for_each(Popup::close);
}

/// Há um painel aberto no canto onde os avisos aparecem?
pub fn corner_busy() -> bool {
    POPUPS.with_borrow(|all| all.iter().any(|p| p.is_open() && p.spot == Spot::Corner))
}

/// A tela de áreas está aberta?
pub fn screen_busy() -> bool {
    POPUPS.with_borrow(|all| all.iter().any(|p| p.is_open() && p.spot == Spot::Screen))
}

type Listeners = Rc<RefCell<Vec<Box<dyn Fn(bool)>>>>;
type Gone = Rc<RefCell<Vec<Box<dyn Fn()>>>>;

/// Onde uma janela suspensa abre.
#[derive(Clone, Copy, PartialEq)]
pub enum Spot {
    /// Junto da dock.
    Middle,
    /// No canto da ilha.
    Corner,
    /// Junto do botão de atalhos.
    Quick,
    /// Na tela inteira, por baixo da dock e da ilha.
    Screen,
    /// Na área que sobra para as janelas, toda transparente: quem usa desenha o que quiser nela.
    Free,
}

/// Janela suspensa que fecha com Esc ou com um clique fora dela.
///
/// Ela ocupa a área livre da tela (transparente) só enquanto está aberta, para receber o clique de fora.
#[derive(Clone)]
pub struct Popup {
    pub window: gtk::ApplicationWindow,
    pub panel: gtk::Box,
    /// O painel com a moldura dele e, se houver, o cartão solto.
    column: gtk::Box,
    /// Um cartão à parte, do outro lado do painel em relação à barra.
    float: Rc<std::cell::OnceCell<gtk::Box>>,
    rise: Rise,
    spot: Spot,
    open: Rc<Cell<bool>>,
    listeners: Listeners,
    gone: Gone,
    /// Monitor em que abre, quando não é o principal.
    home: Rc<RefCell<Option<gdk::Monitor>>>,
}

impl Popup {
    pub fn new(app: &gtk::Application, name: &str, spot: Spot) -> Self {
        let window = gtk::ApplicationWindow::builder().application(app).css_classes(["wind-popup"]).build();
        window.init_layer_shell();
        window.set_namespace(Some(name));
        window.set_layer(Layer::Top);
        for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(e, true);
        }
        let full = spot == Spot::Screen;
        window.set_exclusive_zone(if full { -1 } else { 0 });
        window.set_keyboard_mode(KeyboardMode::Exclusive);

        let (panel_class, frame_class) = match spot {
            Spot::Screen => ("screen", "plain"),
            Spot::Free => ("plain", "plain"),
            _ => ("panel", "halo"),
        };
        let panel =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes([panel_class]).overflow(gtk::Overflow::Hidden).build();
        // Moldura transparente: a sombra do painel é desenhada dentro dela.
        let frame = gtk::Box::builder().css_classes([frame_class]).build();
        frame.append(&panel);
        panel.set_hexpand(true);
        let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        column.append(&frame);
        let rise = Rise::new(&column);
        window.set_child(Some(&rise));

        let p = Popup {
            window,
            panel,
            column,
            float: Rc::default(),
            rise,
            spot,
            open: Rc::default(),
            listeners: Rc::default(),
            gone: Rc::default(),
            home: Rc::default(),
        };
        POPUPS.with_borrow_mut(|all| all.push(p.clone()));

        let click = gtk::GestureClick::builder().button(0).build();
        let me = p.clone();
        click.connect_pressed(move |_, _, x, y| {
            let at = gtk::graphene::Point::new(x as f32, y as f32);
            let inside = |w: &gtk::Box| w.is_mapped() && w.compute_bounds(&me.window).is_some_and(|b| b.contains_point(&at));
            let inside = inside(&me.panel) || me.float.get().is_some_and(inside);
            if !inside {
                me.close();
            }
        });
        p.window.add_controller(click);

        let keys = gtk::EventControllerKey::new();
        let me = p.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                me.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        p.window.add_controller(keys);

        let me = p.clone();
        p.window.connect_close_request(move |_| {
            me.close();
            glib::Propagation::Stop
        });
        p
    }

    /// Põe `child` num cartão solto, separado do painel por um vão e com o mesmo acabamento.
    pub fn set_float(&self, child: &impl IsA<gtk::Widget>, class: &str) {
        let card = gtk::Box::builder().css_classes(["panel", class]).overflow(gtk::Overflow::Hidden).hexpand(true).build();
        card.append(child);
        let frame = gtk::Box::builder().css_classes(["halo"]).build();
        frame.append(&card);
        self.column.append(&frame);
        // A moldura some junto com o que está dentro.
        child.bind_property("visible", &frame, "visible").sync_create().build();
        let _ = self.float.set(card);
    }

    /// Só o cartão solto, sem o painel.
    pub fn show_panel(&self, on: bool) {
        let Some(frame) = self.panel.parent() else { return };
        frame.set_visible(on);
        self.dress();
    }

    /// Afasta o painel do canto, ao longo da barra.
    pub fn shift(&self, n: i32) {
        let vertical = look().side.vertical();
        self.rise.set_margin_end(if vertical { 0 } else { n.max(0) });
        self.rise.set_margin_bottom(if vertical { n.max(0) } else { 0 });
    }

    /// Encosta o painel na barra, do lado em que ela estiver.
    fn place(&self) {
        use gtk::Align::{Center, End, Start};
        if matches!(self.spot, Spot::Screen | Spot::Free) {
            return;
        }
        let along = match self.spot == Spot::Corner {
            true => End,
            // Na barra inteira ele fica junto da ilha.
            false if self.spot == Spot::Quick => {
                if look().full {
                    End
                } else {
                    Start
                }
            }
            // Na barra inteira os ícones começam na ponta, e o menu abre em cima do botão dele.
            false if look().full => Start,
            false => Center,
        };
        let (h, v) = match look().side {
            Side::Bottom => (along, End),
            Side::Top => (along, Start),
            Side::Left => (Start, along),
            Side::Right => (End, along),
        };
        self.rise.set_halign(h);
        self.rise.set_valign(v);
        let (x, y) = from_bar(px(RISE));
        self.rise.come_from(x, y);
        self.dress();
        for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            self.window.set_margin(e, if e == edge() { clearance() } else { 0 });
        }
    }

    /// O painel encosta na barra, e o cartão solto fica depois dele, com um vão no meio.
    fn dress(&self) {
        let (Some(float), Some(frame)) = (self.float.get().and_then(|f| f.parent()), self.panel.parent()) else { return };
        let below = look().side == Side::Top;
        let (first, last) = if below { (&frame, &float) } else { (&float, &frame) };
        self.column.reorder_child_after(last, Some(first));
        let class = match below {
            _ if !frame.get_visible() => "alone",
            true => "below",
            false => "above",
        };
        float.set_css_classes(&["halo", class]);
    }

    /// Avisa quando abre (true) e quando fecha (false).
    pub fn on_change(&self, f: impl Fn(bool) + 'static) {
        self.listeners.borrow_mut().push(Box::new(f));
    }

    /// Avisa quando já saiu da tela, para soltar o que estava dentro.
    pub fn on_gone(&self, f: impl Fn() + 'static) {
        self.gone.borrow_mut().push(Box::new(f));
    }

    fn notify(&self) {
        for f in self.listeners.borrow().iter() {
            f(self.open.get());
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn set_home(&self, monitor: Option<gdk::Monitor>) {
        self.home.replace(monitor);
    }

    pub fn open(&self) {
        if self.open.replace(true) {
            return;
        }
        // Só uma janela suspensa por vez.
        self.close_others();
        self.appear();
    }

    /// Abre por cima da que está aberta, que só fecha quando esta recebe o teclado: nada do que se digita se perde.
    pub fn open_over(&self) {
        if self.open.replace(true) {
            return;
        }
        self.appear();
        let me = self.clone();
        let round = Rc::new(Cell::new(0));
        glib::timeout_add_local(std::time::Duration::from_millis(15), move || {
            round.set(round.get() + 1);
            if !me.window.is_active() && round.get() < 30 && me.is_open() {
                return glib::ControlFlow::Continue;
            }
            if me.is_open() {
                me.close_others();
            }
            glib::ControlFlow::Break
        });
    }

    fn close_others(&self) {
        let others = POPUPS.with_borrow(|all| all.iter().filter(|p| p.window != self.window).cloned().collect::<Vec<_>>());
        others.iter().for_each(Popup::close);
    }

    fn appear(&self) {
        // Ainda estava saindo: termina já, para abrir de novo do começo.
        if self.window.is_visible() {
            self.vanish();
        }
        self.window.set_keyboard_mode(KeyboardMode::Exclusive);
        self.window.set_monitor(self.home.borrow().clone().or_else(main_monitor).as_ref());
        close_menu();
        self.place();
        self.rise.show_up();
        self.window.present();
        // Depois de aparecer, para o foco no campo de busca valer.
        self.notify();
        busy_changed();
    }

    pub fn close(&self) {
        if !self.open.replace(false) {
            return;
        }
        // O teclado e o mouse já são da janela de baixo; o desenho termina de sair sozinho.
        self.window.set_keyboard_mode(KeyboardMode::None);
        if let Some(s) = self.window.surface() {
            s.set_input_region(Some(&gtk::cairo::Region::create()));
        }
        self.window.queue_draw();
        let me = self.clone();
        self.rise.go_away(move || {
            if !me.is_open() {
                me.vanish();
            }
        });
        self.notify();
        busy_changed();
    }

    /// Fecha sem movimento, para o que vem em seguida já encontrar as outras janelas livres.
    pub fn close_now(&self) {
        if self.open.replace(false) {
            self.rise.settle();
            self.vanish();
            self.notify();
            busy_changed();
        }
    }

    fn vanish(&self) {
        self.window.set_visible(false);
        // Solta também a imagem do tamanho da tela que a janela guardava.
        WidgetExt::unrealize(&self.window);
        self.gone.borrow().iter().for_each(|f| f());
        // Fechou: devolve ao sistema a memória que a janela usou.
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), || unsafe {
            libc::malloc_trim(0);
        });
    }

    /// Fecha e esquece a janela, para outra ser montada no lugar.
    pub fn destroy(&self) {
        self.close();
        self.rise.settle();
        POPUPS.with_borrow_mut(|all| all.retain(|p| p.window != self.window));
        self.window.destroy();
    }

    pub fn toggle(&self) {
        if self.is_open() { self.close() } else { self.open() }
    }
}

/// Janela pequena que surge sobre a ilha e some sozinha (avisos).
pub fn corner_window(app: &gtk::Application, name: &str) -> gtk::ApplicationWindow {
    let w = gtk::ApplicationWindow::builder().application(app).css_classes(["wind-popup"]).resizable(false).build();
    w.init_layer_shell();
    w.set_namespace(Some(name));
    w.set_layer(Layer::Top);
    w.set_exclusive_zone(0);
    w.set_keyboard_mode(KeyboardMode::None);
    w
}

/// Prende a janela de avisos no canto da ilha.
pub fn place_corner(w: &gtk::ApplicationWindow) {
    let side = look().side;
    w.set_monitor(main_monitor().as_ref());
    for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        let across = if side == Side::Left { Edge::Left } else { Edge::Right };
        w.set_anchor(e, e == edge() || e == across || (side.vertical() && e == Edge::Bottom));
        w.set_margin(e, if e == edge() { clearance() } else { 0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wind_ui::style::set_scale;

    #[test]
    fn escala_cabe_na_tela() {
        assert_eq!(fit((1920, 1080), 1.0), 1.0);
        assert_eq!(fit((2560, 1440), 1.0), 1.0);
        assert_eq!(fit((1366, 768), 1.0), 0.85);
        // Mesmo pedindo muito grande, o menu precisa caber.
        for s in [(1366, 768), (1280, 720), (1920, 1080), (1536, 864), (800, 600)] {
            for wish in [0.5, 1.0, 2.5] {
                set_scale(fit(s, wish));
                assert!(menu_height(s.1) + px(look().size) + BOTTOM + SIDE < s.1, "{s:?} {wish}");
                assert!(px(760) < s.0, "{s:?} {wish}");
            }
        }
        set_scale(1.0);
        assert_eq!(menu_height(1080), 740);
    }
}
