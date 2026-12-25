//! Peças de interface usadas em mais de um lugar.

use crate::colors;
use crate::icon::Icon;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Altura da dock e da ilha, folga até as bordas de baixo e do lado da tela.
const BAR: i32 = 68;
const BOTTOM: i32 = 10;
const SIDE: i32 = 12;
/// Espaço em volta das barras para a sombra delas.
const SHADE: i32 = 10;
/// Folga entre a dock e uma janela maximizada.
const AIR: i32 = 6;

thread_local! {
    static SCALE: Cell<f64> = const { Cell::new(1.0) };
    static STYLE: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    /// Muda a cada tecla usada nas barras.
    static BAR_ROUND: Cell<u32> = const { Cell::new(0) };
    static POPUPS: RefCell<Vec<Popup>> = const { RefCell::new(Vec::new()) };
}

/// Converte uma medida do desenho (tela de 1080 linhas) para o tamanho em uso.
pub fn px(n: i32) -> i32 {
    (n as f64 * SCALE.get()).round() as i32
}

/// Altura da barra com o espaço da sombra.
pub fn bar_height() -> i32 {
    px(BAR) + 2 * SHADE
}

/// Área da menor tela ligada, já descontada a escala do monitor.
pub fn screen() -> Option<(i32, i32)> {
    let monitors = gdk::Display::default()?.monitors();
    let sizes = monitors.iter::<gdk::Monitor>().flatten().map(|m| (m.geometry().width(), m.geometry().height()));
    sizes.filter(|(w, h)| (1..=32_768).contains(w) && (1..=32_768).contains(h)).min_by_key(|(_, h)| *h)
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
    let room = screen_h - px(BAR) - BOTTOM - 2 * SIDE - 10;
    (screen_h as f64 * 0.685).round().clamp(px(740) as f64, px(880) as f64).min(room as f64) as i32
}

/// Aplica a escala a todas as medidas em px do CSS. Linhas de 1 e 2 px continuam finas,
/// e o que estiver escrito como "Px" fica do tamanho que está.
pub fn scale_css(css: &str) -> String {
    let k = SCALE.get();
    let mut out = String::with_capacity(css.len() + 256);
    let mut rest = css;
    while let Some(at) = rest.find("px") {
        let head = &rest[..at];
        let start = head.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |i| i + 1);
        out.push_str(&head[..start]);
        match head[start..].parse::<f64>() {
            Ok(n) if n > 2.0 => out.push_str(&format!("{:.2}", n * k)),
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
    STYLE.with_borrow(|css| {
        if let Some(css) = css {
            let shapes = scale_css(include_str!("../data/style.css"));
            // Vale para as janelas prontas do GTK, como a de escolher um arquivo.
            if let Some(s) = gtk::Settings::default() {
                s.set_gtk_application_prefer_dark_theme(look.theme.is_dark());
            }
            css.load_from_string(&format!("{}{shapes}{}", colors::css(look.theme, look.accent), crate::settings::dots()));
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

/// Barra flutuante presa embaixo da tela.
pub fn bar(app: &gtk::Application, name: &str, corner: bool) -> gtk::ApplicationWindow {
    let w = gtk::ApplicationWindow::builder().application(app).css_classes(["wind-bar"]).resizable(false).build();
    w.init_layer_shell();
    w.set_namespace(Some(name));
    w.set_layer(Layer::Top);
    w.set_anchor(Edge::Bottom, true);
    w.set_margin(Edge::Bottom, BOTTOM - SHADE);
    w.set_keyboard_mode(KeyboardMode::None);
    if corner {
        w.set_anchor(Edge::Right, true);
        w.set_margin(Edge::Right, SIDE - SHADE);
        w.set_exclusive_zone(-1);
    } else {
        w.set_exclusive_zone(px(BAR) + BOTTOM + AIR);
    }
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

/// Leva o teclado para uma barra, em `first`. Setas andam, Enter abre e Esc devolve.
/// Parado por uns segundos, o teclado também volta para a janela: com a barra em foco ela não recebe cliques.
pub fn focus_bar(w: &gtk::ApplicationWindow, first: &impl IsA<gtk::Widget>) {
    close_popups();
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
    POPUPS.with_borrow(|all| all.iter().any(|p| p.is_open() && p.revealer.halign() == gtk::Align::End))
}

type Listeners = Rc<RefCell<Vec<Box<dyn Fn(bool)>>>>;

/// Janela suspensa que fecha com Esc ou com um clique fora dela.
///
/// Ela ocupa a área livre da tela (transparente) só enquanto está aberta, para receber o clique de fora.
#[derive(Clone)]
pub struct Popup {
    pub window: gtk::ApplicationWindow,
    pub panel: gtk::Box,
    revealer: gtk::Revealer,
    open: Rc<Cell<bool>>,
    listeners: Listeners,
}

impl Popup {
    pub fn new(app: &gtk::Application, name: &str, halign: gtk::Align) -> Self {
        let window = gtk::ApplicationWindow::builder().application(app).css_classes(["wind-popup"]).build();
        window.init_layer_shell();
        window.set_namespace(Some(name));
        window.set_layer(Layer::Top);
        for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(e, true);
        }
        window.set_exclusive_zone(0);
        window.set_margin(Edge::Bottom, -AIR);
        window.set_keyboard_mode(KeyboardMode::Exclusive);

        let panel =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["panel"]).overflow(gtk::Overflow::Hidden).build();
        // Moldura transparente: a sombra do painel é desenhada dentro dela.
        let frame = gtk::Box::builder().css_classes(["halo"]).build();
        frame.append(&panel);
        panel.set_hexpand(true);
        let revealer = gtk::Revealer::builder()
            .child(&frame)
            .transition_type(gtk::RevealerTransitionType::Crossfade)
            .transition_duration(110)
            .halign(halign)
            .valign(gtk::Align::End)
            .build();
        window.set_child(Some(&revealer));

        let p = Popup { window, panel, revealer, open: Rc::default(), listeners: Rc::default() };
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

    /// Afasta o painel do lado direito da tela.
    pub fn shift(&self, right: i32) {
        self.revealer.set_margin_end(right.max(0));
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
        let others = POPUPS.with_borrow(|all| all.iter().filter(|p| p.window != self.window).cloned().collect::<Vec<_>>());
        others.iter().for_each(Popup::close);
        self.window.present();
        // Depois de aparecer, para o foco no campo de busca valer.
        self.notify();
        self.revealer.set_reveal_child(true);
    }

    pub fn close(&self) {
        if !self.open.replace(false) {
            return;
        }
        self.revealer.set_reveal_child(false);
        self.window.set_visible(false);
        self.notify();
        // Solta também a imagem do tamanho da tela que a janela guardava.
        WidgetExt::unrealize(&self.window);
        // Fechou: devolve ao sistema a memória que a janela usou.
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), || unsafe {
            libc::malloc_trim(0);
        });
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
    w.set_anchor(Edge::Bottom, true);
    w.set_anchor(Edge::Right, true);
    w.set_exclusive_zone(0);
    w.set_margin(Edge::Bottom, -AIR);
    w.set_keyboard_mode(KeyboardMode::None);
    w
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

/// Mostra um menu e o solta quando fecha.
pub fn show(pop: &gtk::Popover, anchor: &impl IsA<gtk::Widget>) {
    pop.set_parent(anchor);
    pop.connect_closed(|p| {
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
                assert!(menu_height(s.1) + px(BAR) + BOTTOM + SIDE < s.1, "{s:?} {wish}");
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
