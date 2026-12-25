//! Peças de interface usadas em mais de um lugar.

use crate::icon::Icon;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Altura da dock e da ilha, folga até a borda da tela e folga até as janelas.
pub const BAR: i32 = 54;
pub const GAP: i32 = 12;
/// Espaço em volta das barras para a sombra delas.
pub const SHADE: i32 = 10;
/// Folga entre a dock e uma janela maximizada.
const AIR: i32 = 6;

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
    w.set_margin(Edge::Bottom, GAP - SHADE);
    w.set_keyboard_mode(KeyboardMode::None);
    if corner {
        w.set_anchor(Edge::Right, true);
        w.set_margin(Edge::Right, GAP - SHADE);
        w.set_exclusive_zone(-1);
    } else {
        w.set_exclusive_zone(BAR + GAP + AIR);
    }
    w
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
