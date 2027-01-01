//! Perguntas antes de desligar, reiniciar e sair. A janela é a de `wind_ui::dialog`.

use crate::i18n::tr;
use crate::power::{self, Action};
use crate::ui;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;

pub use wind_ui::dialog::{Dialog, ask};

thread_local! {
    static OPEN: RefCell<Option<gtk::Window>> = const { RefCell::new(None) };
}

fn close() {
    if let Some(w) = OPEN.take() {
        wind_ui::dialog::leave(&w);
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

/// Pergunta um nome. O campo vem com `first` marcado, menos a terminação de um arquivo.
pub async fn name(icon: &str, title: &str, label: &str, first: &str, yes: &str, good: fn(&str) -> bool) -> Option<String> {
    let entry = gtk::Entry::builder().text(first).placeholder_text(label).css_classes(["ask-field"]).build();
    entry.update_property(&[gtk::accessible::Property::Label(label)]);
    let d = Dialog::new("wind-nome", icon, title, &[], Some(entry.upcast_ref()), yes);
    let yes = d.yes.clone();
    yes.set_sensitive(good(first));
    entry.connect_changed(move |e| yes.set_sensitive(good(&e.text())));
    let yes = d.yes.clone();
    entry.connect_activate(move |_| {
        if yes.is_sensitive() { yes.emit_clicked(); }
    });
    let (e, end) = (entry.clone(), first.rfind('.').filter(|i| *i > 0).map_or(-1, |i| first[..i].chars().count() as i32));
    glib::idle_add_local_once(move || {
        e.grab_focus();
        e.select_region(0, end);
    });
    d.answer().await.then(|| entry.text().to_string())
}
