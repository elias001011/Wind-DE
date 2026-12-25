//! Peças de interface usadas em mais de um lugar.

use crate::colors;
use crate::config::{Bar, Side};
use crate::icon::Icon;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Altura padrão da dock e da ilha, e a folga delas até as bordas da tela.
const BAR: i32 = 68;
const BOTTOM: i32 = 10;
const SIDE: i32 = 12;
/// Espaço em volta das barras para a sombra delas.
const SHADE: i32 = 10;
/// Folga entre a dock e uma janela maximizada.
const AIR: i32 = 6;

thread_local! {
    static SCALE: Cell<f64> = const { Cell::new(1.0) };
    /// Tamanho só do texto. 1 é o padrão.
    static TEXT: Cell<f64> = const { Cell::new(1.0) };
    /// Conector do monitor principal.
    static MAIN: RefCell<String> = const { RefCell::new(String::new()) };
    static STYLE: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    /// Muda a cada tecla usada nas barras.
    static BAR_ROUND: Cell<u32> = const { Cell::new(0) };
    static BAR_FOCUS: Cell<bool> = const { Cell::new(false) };
    static LOOK: Cell<Bar> = Cell::new(Bar::default());
    /// Ícones das barras com o tamanho deles na barra padrão.
    static BAR_ICONS: RefCell<Vec<(glib::WeakRef<Icon>, i32)>> = const { RefCell::new(Vec::new()) };
    /// Menus do botão direito abertos.
    static MENUS: Cell<u32> = const { Cell::new(0) };
    static MENU: RefCell<Option<glib::WeakRef<gtk::Popover>>> = const { RefCell::new(None) };
    static ON_BUSY: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    static POPUPS: RefCell<Vec<Popup>> = const { RefCell::new(Vec::new()) };
}

/// Converte uma medida do desenho (tela de 1080 linhas) para o tamanho em uso.
pub fn px(n: i32) -> i32 {
    (n as f64 * SCALE.get()).round() as i32
}

/// Aparência das barras em uso.
pub fn look() -> Bar {
    LOOK.get()
}

pub fn set_look(b: Bar) {
    LOOK.set(b);
    BAR_ICONS.with_borrow_mut(|all| {
        all.retain(|(i, size)| i.upgrade().map(|i| i.resize(bar_px(*size))).is_some());
    });
}

/// Medida do que fica dentro das barras: acompanha também o tamanho escolhido para elas.
pub fn bar_px(n: i32) -> i32 {
    (n as f64 * SCALE.get() * look().size as f64 / BAR as f64).round() as i32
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

/// Área da menor tela ligada, já descontada a escala do monitor.
pub fn screen() -> Option<(i32, i32)> {
    let monitors = gdk::Display::default()?.monitors();
    let sizes = monitors.iter::<gdk::Monitor>().flatten().map(|m| (m.geometry().width(), m.geometry().height()));
    sizes.filter(|(w, h)| (1..=32_768).contains(w) && (1..=32_768).contains(h)).min_by_key(|(_, h)| *h)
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

/// Tamanho da interface: 1 em telas de 1080 linhas ou mais, um pouco menor nas baixas.
/// `wish` é a escala escolhida pela pessoa; o resultado sempre deixa o menu caber na tela.
pub fn fit(screen: (i32, i32), wish: f64) -> f64 {
    let (w, h) = (screen.0 as f64, screen.1 as f64);
    let base = (h / 1080.0).clamp(0.85, 1.0) * wish.clamp(0.5, 2.5);
    let most = f64::min((h - 60.0) / 640.0, (w - 40.0) / 760.0).max(0.5);
    (base.min(most) * 100.0).round() / 100.0
}

pub fn scale() -> f64 {
    SCALE.get()
}

pub fn set_scale(k: f64) {
    SCALE.set(k);
}

/// Altura do menu iniciar: cerca de 70% da tela, com um máximo para monitores altos.
pub fn menu_height(screen_h: i32) -> i32 {
    let bar = if look().side.vertical() { 0 } else { px(look().size) + BOTTOM };
    let room = screen_h - bar - 2 * SIDE - 10;
    (screen_h as f64 * 0.685).round().clamp(px(740) as f64, px(880) as f64).min(room as f64) as i32
}

/// Troca as medidas em "Bx", do que fica dentro das barras, por px.
fn bar_css(css: &str) -> String {
    let k = look().size as f64 / BAR as f64;
    let mut parts = css.split("Bx");
    let mut out = parts.next().unwrap_or_default().to_string();
    for next in parts {
        let start = out.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |i| i + 1);
        let n = out[start..].parse::<f64>().unwrap_or_default();
        out.truncate(start);
        out.push_str(&format!("{:.2}px{next}", n * k));
    }
    out
}

/// Aplica a escala a todas as medidas em px do CSS. Linhas de 1 e 2 px continuam finas,
/// e o que estiver escrito como "Px" fica do tamanho que está.
pub fn scale_css(css: &str) -> String {
    let (k, text) = (SCALE.get(), TEXT.get());
    let mut out = String::with_capacity(css.len() + 256);
    let mut rest = css;
    while let Some(at) = rest.find("px") {
        let head = &rest[..at];
        let start = head.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |i| i + 1);
        out.push_str(&head[..start]);
        match head[start..].parse::<f64>() {
            Ok(n) if n > 2.0 => {
                let letter = head[..start].trim_end().ends_with("font-size:");
                out.push_str(&format!("{:.2}", n * k * if letter { text } else { 1.0 }));
            }
            _ => out.push_str(&head[start..]),
        }
        out.push_str("px");
        rest = &rest[at + 2..];
    }
    (out + rest).replace("Px", "px")
}

/// Cores, formas e letra. Vale para a interface, a tela de bloqueio e a janela de senha.
pub fn style(display: &gdk::Display, look: &crate::config::Look) {
    if let Some(s) = screen() {
        set_scale(fit(s, look.scale));
    }
    let css = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    STYLE.replace(Some(css));
    recolor(look);
    // Sem "hinting": em letra pequena ele apagava o pingo do i e o topo do f.
    if let Some(s) = gtk::Settings::default() {
        s.set_property("gtk-font-rendering", gtk::FontRendering::Manual);
        s.set_gtk_xft_antialias(1);
        s.set_gtk_xft_hinting(0);
        s.set_gtk_xft_hintstyle(Some("hintnone"));
    }
}

/// Troca as cores na hora, sem refazer nenhuma janela.
pub fn recolor(look: &crate::config::Look) {
    TEXT.set(look.text as f64 / 100.0);
    STYLE.with_borrow(|css| {
        if let Some(css) = css {
            let shapes = scale_css(&bar_css(include_str!("../data/style.css")));
            // Vale para as janelas prontas do GTK, como a de escolher um arquivo.
            if let Some(s) = gtk::Settings::default() {
                if look.still {
                    s.set_gtk_enable_animations(false);
                }
                // Do GTK 4.20 em diante a propriedade é outra, e a antiga só gera aviso.
                let nick = if look.theme.is_dark() { "dark" } else { "light" };
                let new = s
                    .find_property("gtk-interface-color-scheme")
                    .and_then(|p| glib::EnumClass::with_type(p.value_type())?.to_value_by_nick(nick));
                if let Some(v) = new {
                    s.set_property_from_value("gtk-interface-color-scheme", &v);
                } else {
                    s.set_gtk_application_prefer_dark_theme(look.theme.is_dark());
                }
            }
            css.load_from_string(&format!(
                "{}{}:root {{ --w-bar: alpha(var(--w-bg), {:.2}); --w-accent-dark: {}; --w-font: \"{}\"; }}\n{shapes}{}",
                colors::css(look.theme, look.accent),
                if look.contrast { colors::stronger(look.theme) } else { "" },
                1.0 - self::look().clear as f64 / 100.0,
                colors::hex(look.accent.rgb(true)),
                if look.font.is_empty() { crate::config::FONT } else { &look.font },
                crate::settings::dots()
            ));
        }
    });
}

/// Ajustes de ambiente da interface, antes de o GTK abrir.
pub fn own_env() {
    for (key, value) in crate::apps::OWN_ENV {
        if std::env::var_os(key).is_none() {
            // Seguro: ainda não existe nenhuma outra thread.
            unsafe { std::env::set_var(key, value) };
        }
    }
}

/// Abre o GTK para as telas que rodam em processo próprio.
pub fn prepare(look: &crate::config::Look) -> bool {
    own_env();
    if gtk::init().is_err() {
        return false;
    }
    let Some(d) = gdk::Display::default() else { return false };
    style(&d, look);
    true
}

pub fn label(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder().label(text).css_classes([class]).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

/// Frase de apoio abaixo de um bloco. Quebra a linha em vez de alargar a página.
pub fn note(text: &str) -> gtk::Label {
    let l = label(text, "set-note");
    l.set_wrap(true);
    l.set_ellipsize(gtk::pango::EllipsizeMode::None);
    l.set_max_width_chars(1);
    l.set_hexpand(true);
    l
}

pub fn icon_button(icon: &str, size: i32, tip: &str, class: &str) -> gtk::Button {
    let b = gtk::Button::builder().child(&Icon::new(icon, size)).tooltip_text(tip).css_classes([class]).valign(gtk::Align::Center).build();
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    b
}

pub fn app_image(icon: Option<&gio::Icon>, size: i32) -> gtk::Image {
    let img = gtk::Image::builder().pixel_size(size).build();
    set_app_icon(&img, icon);
    img
}

/// Aplicativo sem ícone, ou com um ícone que o tema não tem, recebe o ícone genérico.
pub fn set_app_icon(img: &gtk::Image, icon: Option<&gio::Icon>) {
    let theme = gtk::IconTheme::for_display(&img.display());
    match icon.filter(|i| !i.is::<gio::ThemedIcon>() || theme.has_gicon(*i)) {
        Some(i) => img.set_from_gicon(i),
        None => img.set_icon_name(Some("application-x-executable")),
    }
}

pub fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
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

/// Prende a barra no lado escolhido. `corner` é a ilha, que fica no canto.
pub fn place_bar(w: &gtk::ApplicationWindow, corner: bool) {
    let b = look();
    let edge = edge();
    let corner_edge = if b.side.vertical() { Edge::Bottom } else { Edge::Right };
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
    MENUS.get() > 0 || BAR_FOCUS.get() || POPUPS.with_borrow(|all| all.iter().any(Popup::is_open))
}

/// Chama `f` quando `busy` pode ter mudado.
pub fn on_busy(f: impl Fn() + 'static) {
    ON_BUSY.set(Some(Rc::new(f)));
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

/// Chama `f` com a tecla de menu ou Shift + F10 no item em foco.
pub fn on_menu_key(w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, mods| {
        if key == gdk::Key::Menu || (key == gdk::Key::F10 && mods.contains(gdk::ModifierType::SHIFT_MASK)) {
            f();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    w.add_controller(keys);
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

type Listeners = Rc<RefCell<Vec<Box<dyn Fn(bool)>>>>;

/// Onde uma janela suspensa abre.
#[derive(Clone, Copy, PartialEq)]
pub enum Spot {
    /// Junto da dock.
    Middle,
    /// No canto da ilha.
    Corner,
    /// Na tela inteira, por baixo da dock e da ilha.
    Screen,
}

/// Janela suspensa que fecha com Esc ou com um clique fora dela.
///
/// Ela ocupa a área livre da tela (transparente) só enquanto está aberta, para receber o clique de fora.
#[derive(Clone)]
pub struct Popup {
    pub window: gtk::ApplicationWindow,
    pub panel: gtk::Box,
    revealer: gtk::Revealer,
    spot: Spot,
    open: Rc<Cell<bool>>,
    listeners: Listeners,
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

        let (panel_class, frame_class) = if full { ("screen", "plain") } else { ("panel", "halo") };
        let panel =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes([panel_class]).overflow(gtk::Overflow::Hidden).build();
        // Moldura transparente: a sombra do painel é desenhada dentro dela.
        let frame = gtk::Box::builder().css_classes([frame_class]).build();
        frame.append(&panel);
        panel.set_hexpand(true);
        let revealer =
            gtk::Revealer::builder().child(&frame).transition_type(gtk::RevealerTransitionType::Crossfade).transition_duration(110).build();
        window.set_child(Some(&revealer));

        let p = Popup { window, panel, revealer, spot, open: Rc::default(), listeners: Rc::default() };
        POPUPS.with_borrow_mut(|all| all.push(p.clone()));

        let click = gtk::GestureClick::builder().button(0).build();
        let me = p.clone();
        click.connect_pressed(move |_, _, x, y| {
            let inside =
                me.panel.compute_bounds(&me.window).is_some_and(|b| b.contains_point(&gtk::graphene::Point::new(x as f32, y as f32)));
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

    /// Afasta o painel do canto, ao longo da barra.
    pub fn shift(&self, n: i32) {
        let vertical = look().side.vertical();
        self.revealer.set_margin_end(if vertical { 0 } else { n.max(0) });
        self.revealer.set_margin_bottom(if vertical { n.max(0) } else { 0 });
    }

    /// Encosta o painel na barra, do lado em que ela estiver.
    fn place(&self) {
        use gtk::Align::{Center, End, Start};
        if self.spot == Spot::Screen {
            return;
        }
        let along = match self.spot == Spot::Corner {
            true => End,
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
        self.revealer.set_halign(h);
        self.revealer.set_valign(v);
        for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            self.window.set_margin(e, if e == edge() { clearance() } else { 0 });
        }
    }

    /// Avisa quando abre (true) e quando fecha (false).
    pub fn on_change(&self, f: impl Fn(bool) + 'static) {
        self.listeners.borrow_mut().push(Box::new(f));
    }

    fn notify(&self) {
        for f in self.listeners.borrow().iter() {
            f(self.open.get());
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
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
        self.window.set_monitor(main_monitor().as_ref());
        close_menu();
        self.place();
        self.window.present();
        // Depois de aparecer, para o foco no campo de busca valer.
        self.notify();
        self.revealer.set_reveal_child(true);
        busy_changed();
    }

    pub fn close(&self) {
        if !self.open.replace(false) {
            return;
        }
        self.revealer.set_reveal_child(false);
        self.window.set_visible(false);
        self.notify();
        busy_changed();
        // Solta também a imagem do tamanho da tela que a janela guardava.
        WidgetExt::unrealize(&self.window);
        // Fechou: devolve ao sistema a memória que a janela usou.
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), || unsafe {
            libc::malloc_trim(0);
        });
    }

    /// Fecha e esquece a janela, para outra ser montada no lugar.
    pub fn destroy(&self) {
        self.close();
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

pub type Entry = (String, Box<dyn Fn()>);

/// Menu do botão direito, preso a `anchor`.
pub fn menu(anchor: &impl IsA<gtk::Widget>, side: gtk::PositionType, entries: Vec<Entry>) {
    let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    let pop = gtk::Popover::builder().child(&list).has_arrow(false).css_classes(["wind-menu"]).position(side).build();
    for (text, f) in entries {
        let b = gtk::Button::builder().child(&label(&text, "menu-text")).css_classes(["menu-row"]).build();
        let p = pop.downgrade();
        b.connect_clicked(move |_| {
            if let Some(p) = p.upgrade() {
                p.popdown();
            }
            f();
        });
        list.append(&b);
    }
    show(&pop, anchor);
}

/// Fecha o menu do botão direito que estiver aberto, que senão ficaria com o teclado.
fn close_menu() {
    if let Some(p) = MENU.take().and_then(|p| p.upgrade()) {
        p.popdown();
    }
}

/// Mostra um menu e o solta quando fecha.
pub fn show(pop: &gtk::Popover, anchor: &impl IsA<gtk::Widget>) {
    pop.set_parent(anchor);
    MENUS.set(MENUS.get() + 1);
    busy_changed();
    close_menu();
    MENU.replace(Some(pop.downgrade()));
    pop.connect_closed(|p| {
        MENUS.set(MENUS.get().saturating_sub(1));
        busy_changed();
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
}

/// Chama `f` no clique com o botão direito.
pub fn on_right_click(w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let g = gtk::GestureClick::builder().button(3).build();
    g.connect_pressed(move |g, _, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
        f();
    });
    w.add_controller(g);
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn css_muda_so_as_medidas() {
        set_scale(0.5);
        assert_eq!(scale_css("a{b:10px 1px 3.0px;c:0.4;d:-6px}"), "a{b:5.00px 1px 1.50px;c:0.4;d:-3.00px}");
        set_scale(1.0);
    }
}
