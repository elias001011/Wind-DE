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
