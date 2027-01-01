//! Janela do meio da tela, com o resto escurecido. É a mesma peça na senha de administrador e em toda
//! pergunta.

use crate::i18n::tr;
use crate::icon::Icon;
use crate::pieces::{check, label, skip_still_areas};
use crate::style::{px, screen};
use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::rc::Rc;

const MODS: gdk::ModifierType = gdk::ModifierType::SUPER_MASK
    .union(gdk::ModifierType::CONTROL_MASK)
    .union(gdk::ModifierType::ALT_MASK)
    .union(gdk::ModifierType::SHIFT_MASK);


/// Onde começam os textos, contando da margem: a largura do círculo do ícone (`.ask-badge`) e o vão depois dele.
pub const TEXT: i32 = 46 + 16;

pub struct Dialog {
    pub window: gtk::Window,
    /// Textos abaixo do título, na ordem em que vieram.
    pub lines: Vec<gtk::Label>,
    pub note: gtk::Label,
    pub no: gtk::Button,
    pub yes: gtk::Button,
}

impl Dialog {
    /// `middle` fica entre os textos e os botões.
    pub fn new(name: &str, icon: &str, title: &str, lines: &[String], middle: Option<&gtk::Widget>, yes: &str) -> Self {
        let window = gtk::Window::builder().css_classes(["wind-popup", "dimmed"]).build();
        window.init_layer_shell();
        window.set_namespace(Some(name));
        window.set_layer(Layer::Overlay);
        for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(e, true);
        }
        window.set_exclusive_zone(-1);
        window.set_keyboard_mode(KeyboardMode::Exclusive);

        let panel = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["panel", "ask"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .width_request(px(496))
            .build();
        let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let head = gtk::Box::builder().spacing(px(16)).build();
        let badge = gtk::Box::builder().css_classes(["ask-badge"]).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        let image = Icon::new(icon, px(22));
        image.set_hexpand(true);
        badge.append(&image);
        badge.set_hexpand(false);
        head.append(&badge);
        let texts =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(8)).valign(gtk::Align::Center).hexpand(true).build();
        // O título e os detalhes podem quebrar linhas, mas não ficam cortados. Isso é
        // importante para saber qual programa está pedindo autorização.
        let title = label(title, "ask-title");
        title.set_wrap(true);
        title.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        title.set_max_width_chars(1);
        title.set_hexpand(true);
        title.set_ellipsize(gtk::pango::EllipsizeMode::None);
        texts.append(&title);
        let mut labels = Vec::new();
        for text in lines {
            let l = label(text, "dim");
            l.set_wrap(true);
            l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            l.set_max_width_chars(1);
            l.set_hexpand(true);
            l.set_ellipsize(gtk::pango::EllipsizeMode::None);
            texts.append(&l);
            labels.push(l);
        }
        head.append(&texts);
        body.append(&head);
        if let Some(m) = middle {
            m.set_margin_top(px(20));
            body.append(m);
        }
        let note = gtk::Label::builder().css_classes(["ask-note"]).margin_top(px(12)).visible(false).build();
        // Um recado comprido quebra a linha em vez de alargar a janela.
        note.set_wrap(true);
        note.set_justify(gtk::Justification::Center);
        note.set_max_width_chars(1);
        note.set_hexpand(true);
        body.append(&note);
        // Em telas baixas, os detalhes podem rolar, mas Cancelar e Autorizar
        // ficam à vista e a janela continua modal, sem cliques por trás dela.
        let room = (screen().map_or(1080, |s| s.1) - px(150)).max(px(100));
        let scroll = gtk::ScrolledWindow::builder()
            .child(&body)
            .overlay_scrolling(false)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(room)
            .build();
        panel.append(&scroll);
        // Sem recado, o vão antes dos botões é o mesmo das laterais. Um recado que aparece fica no meio dele.
        note.connect_label_notify(|n| {
            if !n.label().is_empty() {
                n.set_visible(true);
            }
        });
        let buttons = gtk::Box::builder().spacing(px(12)).homogeneous(true).margin_top(px(24)).build();
        let b = buttons.clone();
        note.connect_visible_notify(move |n| b.set_margin_top(px(if n.get_visible() { 12 } else { 24 })));
        let no = gtk::Button::builder().label(tr("Cancelar")).css_classes(["pill-button"]).build();
        let yes = gtk::Button::builder().label(yes).css_classes(["pill-button", "strong"]).build();
        buttons.append(&no);
        buttons.append(&yes);
        panel.append(&buttons);
        window.set_child(Some(&panel));
        skip_still_areas(&window);
        Dialog { window, lines: labels, note, no, yes }
    }

    /// Guarda o lugar do recado desde o começo, onde ele vai e vem: a janela não muda de tamanho com a pessoa digitando.
    pub fn keep_note(&self) {
        self.note.set_visible(true);
    }

    pub fn leave(&self) {
        leave(&self.window);
    }

    /// Chama `f` no Esc, no Cancelar e se a janela for fechada por fora.
    pub fn on_cancel(&self, f: impl Fn() + 'static) {
        let f = Rc::new(f);
        let g = f.clone();
        self.no.connect_clicked(move |_| g());
        let g = f.clone();
        self.window.connect_close_request(move |_| {
            g();
            glib::Propagation::Stop
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, mods| {
            // Com um modificador é outra coisa: Ctrl + Shift + Esc pode ser o atalho que a pessoa está escolhendo.
            if key == gdk::Key::Escape && !mods.intersects(MODS) {
                f();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.window.add_controller(keys);
    }
}

/// Fecha fora da entrega do evento que o pediu, sem animar.
pub fn leave(w: &gtk::Window) {
    if w.has_css_class("leaving") {
        return;
    }
    w.add_css_class("leaving");
    w.set_sensitive(false);
    let w = w.clone();
    glib::idle_add_local_once(move || w.destroy());
}

/// Lista do que vai mudar, que rola quando é comprida.
pub fn list(items: &[String], most: i32) -> gtk::ScrolledWindow {
    let rows = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(3)).css_classes(["ask-list"]).build();
    for text in items {
        let l = label(text, "ask-item");
        l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        rows.append(&l);
    }
    gtk::ScrolledWindow::builder()
        .overlay_scrolling(false)
        .child(&rows)
        .css_classes(["ask-scroll"])
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(px(most))
        .build()
}

/// Caixa de marcar com a lista do que ela tira, que aparece com a caixa marcada.
pub fn option(middle: &gtk::Box, title: &str, detail: &str, on: bool, items: &[String]) -> gtk::CheckButton {
    let c = check(title, detail, on);
    middle.append(&c);
    if !items.is_empty() {
        let list = list(items, 96);
        list.set_margin_start(px(TEXT));
        c.bind_property("active", &list, "visible").sync_create().build();
        middle.append(&list);
    }
    c
}

/// Pergunta e espera a resposta, mostrando a lista inteira do que vai mudar, se houver.
pub async fn ask(name: &str, icon: &str, title: &str, lines: &[String], all: &[String], yes: &str) -> bool {
    let scroll = (!all.is_empty()).then(|| list(all, 230));
    Dialog::new(name, icon, title, lines, scroll.as_ref().map(|s| s.upcast_ref()), yes).answer().await
}

impl Dialog {
    /// Mostra a janela, espera a resposta e fecha.
    /// O foco começa em Cancelar, para um Enter sem querer não confirmar.
    pub async fn answer(&self) -> bool {
        let (tx, rx) = async_channel::bounded(1);
        let t = tx.clone();
        self.yes.connect_clicked(move |_| {
            let _ = t.try_send(true);
        });
        self.on_cancel(move || {
            let _ = tx.try_send(false);
        });
        self.window.present();
        // Uma janela só com um recado tem um botão só.
        if self.no.is_visible() {
            self.no.grab_focus()
        } else {
            self.yes.grab_focus()
        };
        let r = rx.recv().await.unwrap_or(false);
        self.leave();
        r
    }
}
