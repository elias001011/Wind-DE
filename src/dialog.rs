//! Janela do meio da tela, com o resto escurecido. É a mesma peça na senha de administrador e nas
//! perguntas antes de desligar, reiniciar e sair.

use crate::i18n::tr;
use crate::icon::Icon;
use crate::power::{self, Action};
use crate::ui::{self, px};
use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::rc::Rc;

const MODS: gdk::ModifierType = gdk::ModifierType::SUPER_MASK
    .union(gdk::ModifierType::CONTROL_MASK)
    .union(gdk::ModifierType::ALT_MASK)
    .union(gdk::ModifierType::SHIFT_MASK);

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
            .width_request(px(464))
            .build();
        let head = gtk::Box::builder().spacing(px(16)).build();
        let badge = gtk::Box::builder().css_classes(["ask-badge"]).halign(gtk::Align::Center).valign(gtk::Align::Start).build();
        let image = Icon::new(icon, px(22));
        image.set_hexpand(true);
        badge.append(&image);
        badge.set_hexpand(false);
        head.append(&badge);
        let texts =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(4)).valign(gtk::Align::Center).hexpand(true).build();
        // Um título comprido, como o comando de um atalho, quebra em duas linhas.
        let title = ui::label(title, "ask-title");
        title.set_wrap(true);
        title.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        title.set_max_width_chars(1);
        title.set_hexpand(true);
        title.set_lines(2);
        texts.append(&title);
        let mut labels = Vec::new();
        for text in lines {
            let l = ui::label(text, "dim");
            l.set_wrap(true);
            l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            l.set_max_width_chars(1);
            l.set_hexpand(true);
            l.set_lines(4);
            texts.append(&l);
            labels.push(l);
        }
        head.append(&texts);
        panel.append(&head);
        if let Some(m) = middle {
            m.set_margin_top(px(20));
            panel.append(m);
        }
        let note = gtk::Label::builder().css_classes(["ask-note"]).margin_top(px(8)).margin_bottom(px(8)).build();
        // Um recado comprido quebra a linha em vez de alargar a janela.
        note.set_wrap(true);
        note.set_justify(gtk::Justification::Center);
        note.set_max_width_chars(1);
        note.set_hexpand(true);
        panel.append(&note);
        let buttons = gtk::Box::builder().spacing(px(12)).homogeneous(true).build();
        let no = gtk::Button::builder().label(tr("Cancelar")).css_classes(["pill-button"]).build();
        let yes = gtk::Button::builder().label(yes).css_classes(["pill-button", "strong"]).build();
        buttons.append(&no);
        buttons.append(&yes);
        panel.append(&buttons);
        window.set_child(Some(&panel));
        Dialog { window, lines: labels, note, no, yes }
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

/// Pergunta e espera a resposta, mostrando a lista inteira do que vai mudar, se houver.
/// O foco começa em Cancelar, para um Enter sem querer não confirmar.
pub async fn ask(name: &str, icon: &str, title: &str, lines: &[String], list: &[String], yes: &str) -> bool {
    let rows = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(3)).css_classes(["ask-list"]).build();
    for text in list {
        let l = ui::label(text, "ask-item");
        l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        rows.append(&l);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .child(&rows)
        .css_classes(["ask-scroll"])
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(px(230))
        .build();
    let middle = (!list.is_empty()).then(|| scroll.upcast_ref::<gtk::Widget>());
    let d = Dialog::new(name, icon, title, lines, middle, yes);
    let (tx, rx) = async_channel::bounded(1);
    let t = tx.clone();
    d.yes.connect_clicked(move |_| {
        let _ = t.try_send(true);
    });
    d.on_cancel(move || {
        let _ = tx.try_send(false);
    });
    d.window.present();
    d.no.grab_focus();
    let r = rx.recv().await.unwrap_or(false);
    d.window.destroy();
    r
}

thread_local! {
    static OPEN: RefCell<Option<gtk::Window>> = const { RefCell::new(None) };
}

fn close() {
    if let Some(w) = OPEN.take() {
        w.destroy();
    }
}

/// Pergunta antes de desligar, reiniciar ou sair. Enter confirma e Esc cancela.
pub fn confirm(action: Action) {
    let (icon, title, yes) = match action {
        Action::PowerOff => ("power", tr("Desligar o computador?"), tr("Desligar")),
        Action::Restart => ("restart", tr("Reiniciar o computador?"), tr("Reiniciar")),
        Action::Exit => ("exit", tr("Sair da sessão?"), tr("Sair")),
        Action::Suspend | Action::Lock => return crate::energy::run(action),
    };
    ui::close_popups();
    close();
    let d = Dialog::new("wind-confirmar", icon, title, &[tr("Salve o que estiver aberto.").into()], None, yes);
    d.on_cancel(close);
    let note = d.note.clone();
    d.yes.connect_clicked(move |b| {
        b.set_sensitive(false);
        let (b, note) = (b.clone(), note.clone());
        glib::spawn_future_local(async move {
            if let Err(e) = power::run(action).await {
                eprintln!("wind-shell: {}: {e}", b.label().unwrap_or_default());
                note.set_label(tr("O sistema não aceitou o pedido."));
                b.set_sensitive(true);
            }
        });
    });
    d.window.present();
    d.yes.grab_focus();
    OPEN.set(Some(d.window));
}
