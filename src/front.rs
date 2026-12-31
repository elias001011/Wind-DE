//! O que a tela de bloqueio e a de entrada têm em comum: fundo escurecido, relógio, nome, campo de senha e recado.

use crate::clock::{self, Clock};
use crate::i18n::tr;
use crate::icon::{self, Icon};
use crate::ui::{self, px};
use crate::{net, secret, wl};
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::path::Path;

pub struct Front {
    pub root: gtk::Overlay,
    pub form: gtk::Box,
    pub name: gtk::Label,
    pub field: gtk::Text,
    pub go: gtk::Button,
    pub note: gtk::Label,
    /// Canto de baixo, à direita.
    pub corner: gtk::Box,
    pub net: Icon,
    pub battery: Icon,
}

/// Recado do Caps Lock, que toma o lugar do da tentativa anterior.
pub fn caps_note(on: bool) -> &'static str {
    if on { tr("O Caps Lock está ligado") } else { "" }
}

/// O papel de parede escurecido, do tamanho do monitor.
pub fn backdrop(monitor: &gdk::Monitor, wallpaper: Option<&Path>) -> gtk::Picture {
    let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).build();
    // Um monitor recém-ligado ainda não sabe o próprio tamanho; o fundo entra quando ele souber.
    let paint = {
        let (picture, wallpaper) = (picture.downgrade(), wallpaper.map(Path::to_path_buf));
        move |m: &gdk::Monitor| {
            // Nesse começo o GTK chega a informar números sem sentido.
            let (w, h, k) = (m.geometry().width(), m.geometry().height(), m.scale_factor().clamp(1, 4));
            if let (Some(p), Some(file), true) = (picture.upgrade(), &wallpaper, (1..=16_384).contains(&w) && (1..=16_384).contains(&h)) {
                p.set_paintable(wl::dimmed(file, w * k, h * k, 0.45).ok().as_ref());
            }
        }
    };
    paint(monitor);
    let id = std::cell::Cell::new(Some(monitor.connect_geometry_notify(paint)));
    let monitor = monitor.clone();
    picture.connect_destroy(move |_| {
        if let Some(id) = id.take() {
            monitor.disconnect(id);
        }
    });
    picture
}

/// Com dois teclados, qual está valendo: a senha digitada no outro sairia errada sem a pessoa saber por quê.
fn active_layout() -> Option<gtk::Label> {
    let names = Some(crate::session::layouts()).filter(|l| l.len() > 1)?;
    let keyboard = gdk::Display::default()?.default_seat()?.keyboard()?;
    let label = gtk::Label::builder().css_classes(["lock-layout"]).tooltip_text(tr("Tipo de teclado")).build();
    let show = {
        let label = label.downgrade();
        move |k: &gdk::Device| {
            let name = usize::try_from(k.active_layout_index()).ok().and_then(|i| names.get(i));
            if let (Some(l), Some(n)) = (label.upgrade(), name) {
                l.set_label(n);
            }
        }
    };
    show(&keyboard);
    let id = keyboard.connect_active_layout_index_notify(show);
    // O teclado vive mais que a tela, que é refeita a cada monitor.
    let id = std::cell::Cell::new(Some(id));
    label.connect_destroy(move |_| {
        if let Some(id) = id.take() {
            keyboard.disconnect(id);
        }
    });
    Some(label)
}

/// Monta tudo dentro de `window`, com o teclado já no campo.
pub fn build(
    window: &impl IsA<gtk::Window>,
    monitor: &gdk::Monitor,
    wallpaper: Option<&Path>,
    clock: &Clock,
    buffer: &gtk::PasswordEntryBuffer,
) -> Front {
    let root = gtk::Overlay::new();
    root.set_child(Some(&backdrop(monitor, wallpaper)));

    let top = gtk::Box::builder().orientation(gtk::Orientation::Vertical).halign(gtk::Align::Center).valign(gtk::Align::Start).build();
    let time = gtk::Label::builder().css_classes(["lock-time"]).build();
    let date = gtk::Label::builder().css_classes(["lock-date"]).build();
    top.append(&time);
    top.append(&date);
    root.add_overlay(&top);
    let (time, date) = (time.downgrade(), date.downgrade());
    clock.on_tick(move || {
        if let Some(time) = time.upgrade() {
            time.set_label(&clock::time());
        }
        if let Some(date) = date.upgrade() {
            date.set_label(&clock::date());
        }
    });

    let form = gtk::Box::builder()
        .css_classes(["lock-form"])
        .orientation(gtk::Orientation::Vertical)
        .spacing(px(14))
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Start)
        .build();
    let name = gtk::Label::builder().css_classes(["lock-name"]).build();
    form.append(&name);
    let pill = gtk::Box::builder().css_classes(["lock-field"]).halign(gtk::Align::Center).build();
    let field = secret::field(tr("Senha"));
    field.set_buffer(buffer);
    let go = ui::icon_button("next", px(18), tr("Entrar"), "lock-go");
    pill.append(&field);
    if let Some(l) = active_layout() {
        pill.append(&l);
    }
    pill.append(&go);
    form.append(&pill);
    let note = gtk::Label::builder().css_classes(["lock-note"]).wrap(true).justify(gtk::Justification::Center).build();
    note.set_max_width_chars(60);
    form.append(&note);
    root.add_overlay(&form);
    // Relógio e senha ficam na mesma proporção em qualquer tela, sem um encostar no outro.
    let upper = top.clone();
    root.connect_get_child_position(move |all, child| {
        let at = |part: f64| (all.height() as f64 * part) as i32;
        let size = |w: &gtk::Widget| (w.measure(gtk::Orientation::Horizontal, -1).1, w.measure(gtk::Orientation::Vertical, -1).1);
        let y = if child == upper.upcast_ref::<gtk::Widget>() {
            at(0.208)
        } else if child.has_css_class("lock-form") {
            at(0.545).max(at(0.208) + size(upper.upcast_ref()).1 + px(12))
        } else {
            return None;
        };
        let (w, h) = size(child);
        Some(gdk::Rectangle::new((all.width() - w) / 2, y, w, h))
    });

    let (net, battery) = (Icon::new("", px(22)), Icon::new("", px(24)));
    let corner = gtk::Box::builder()
        .spacing(px(14))
        .halign(gtk::Align::End)
        .valign(gtk::Align::End)
        .margin_end(px(32))
        .margin_bottom(px(28))
        .build();
    corner.append(&net);
    corner.append(&battery);
    root.add_overlay(&corner);
    window.as_ref().set_child(Some(&root));
    gtk::prelude::GtkWindowExt::set_focus(window, Some(&field));
    Front { root, form, name, field, go, note, corner, net, battery }
}

impl Front {
    /// Enter no campo ou clique na seta.
    pub fn on_enter(&self, f: impl Fn(&gtk::Text) + Clone + 'static) {
        let enter = f.clone();
        self.field.connect_activate(move |field| enter(field));
        let field = self.field.clone();
        self.go.connect_clicked(move |_| {
            field.grab_focus();
            f(&field);
        });
    }

    /// Esc limpa o campo. `typed` avisa que a pessoa começou a digitar; `caps`, que o Caps Lock mudou.
    pub fn on_keys(&self, window: &impl IsA<gtk::Widget>, typed: impl Fn() + 'static, caps: impl Fn(bool) + 'static) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let field = self.field.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                field.set_text("");
                return glib::Propagation::Stop;
            }
            if key.to_unicode().is_some_and(|c| !c.is_control()) {
                typed();
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
        if let Some(k) = gdk::Display::default().and_then(|d| d.default_seat()).and_then(|s| s.keyboard()) {
            let id = std::cell::Cell::new(Some(k.connect_caps_lock_state_notify(move |k| caps(k.is_caps_locked()))));
            window.connect_destroy(move |_| {
                if let Some(id) = id.take() {
                    k.disconnect(id);
                }
            });
        }
    }

    pub fn show_system(&self, net: Option<&net::Status>, battery: Option<(f64, bool)>) {
        // Sem rede não há ícone nenhum: um sinal cortado aqui não diria do que é.
        let net = net.filter(|n| n.link != net::Link::Offline);
        self.net.set_visible(net.is_some());
        if let Some(n) = net {
            self.net.set(n.icon());
            // O nome da rede não aparece antes da senha.
            self.net.set_tooltip_text(Some(tr("Conectado")));
        }
        self.battery.set_visible(battery.is_some());
        if let Some((pct, charging)) = battery {
            self.battery.set_shape(&icon::battery(pct, charging));
            self.battery.set_tooltip_text(Some(&format!("{}{pct:.0}%", if charging { tr("Carregando, ") } else { tr("Bateria ") })));
        }
    }
}
