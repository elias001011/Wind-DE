//! Alto da página Contas: o nome e a senha de quem está usando o computador.

use super::{Card, head, row, say};
use crate::i18n::tr;
use crate::secret::{self, Secret};
use crate::ui::px;
use crate::{account, dialog};
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::rc::Rc;

pub fn fill(root: &gtk::Box) {
    root.append(&head(tr("Você")));
    let card = Card::new();
    let (login, name) = account::me();
    let change = |what: &str| {
        let b = gtk::Button::builder().label(tr("Mudar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
        b.update_property(&[gtk::accessible::Property::Label(what)]);
        b
    };

    let b = change(tr("Mudar o nome"));
    let line = row(Some("user"), tr("Nome"), &shown(&login, &name), Some(b.upcast_ref()));
    let l = line.clone();
    b.connect_clicked(move |b| {
        let (b, l) = (b.clone(), l.clone());
        glib::spawn_future_local(async move {
            let (login, name) = account::me();
            let title = tr("Como você quer ser chamado?");
            let Some(new) = dialog::name("user", title, tr("Nome"), &name, tr("Mudar"), account::good_name).await else { return };
            if new.trim() == name {
                return;
            }
            b.set_sensitive(false);
            let r = account::set_name(&new).await;
            b.set_sensitive(true);
            match r {
                Err(e) if !e.is_empty() => say(&l, &e),
                _ => say(&l, &shown(&login, &account::me().1)),
            }
        });
    });
    card.add(&line);

    let b = change(tr("Mudar a senha"));
    let line = row(Some("lock"), tr("Senha"), tr("Vale para entrar, desbloquear a tela e mudar o sistema."), Some(b.upcast_ref()));
    let l = line.clone();
    b.connect_clicked(move |_| {
        let l = l.clone();
        glib::spawn_future_local(async move {
            if password().await {
                say(&l, tr("Senha mudada."));
            }
        });
    });
    card.add(&line);
    root.append(&card.0);
}

/// O nome que aparece e, se for outro, o de entrada, que não muda.
fn shown(login: &str, name: &str) -> String {
    if name.eq_ignore_ascii_case(login) { name.into() } else { tf!("{} ({} ao entrar)", name, login) }
}

/// Pergunta e muda a senha. Uma senha recusada deixa a janela aberta, com o motivo.
async fn password() -> bool {
    secret::protect();
    let fields = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(10)).build();
    let mut all = Vec::new();
    let hints = [tr("Senha atual"), tr("Senha nova"), tr("Senha nova outra vez")];
    let skip = usize::from(!account::has_password());
    for hint in &hints[skip..] {
        let pill = gtk::Box::builder().css_classes(["ask-field"]).build();
        let f = secret::field(hint);
        pill.append(&f);
        fields.append(&pill);
        all.push(f);
    }
    let d = Rc::new(dialog::Dialog::new("wind-senha", "lock", tr("Mudar a senha"), &[], Some(fields.upcast_ref()), tr("Mudar")));
    d.keep_note();
    d.yes.set_sensitive(false);
    let (tx, rx) = async_channel::bounded(1);

    for (i, f) in all.iter().enumerate() {
        let (every, d1) = (all.clone(), d.clone());
        f.connect_changed(move |_| {
            // Depois de uma recusa os campos se esvaziam sozinhos, e o motivo tem que continuar na tela.
            if every.iter().any(|f| f.text_length() > 0) {
                d1.note.set_label("");
            }
            d1.yes.set_sensitive(every.iter().all(|f| f.text_length() > 0));
        });
        // Enter passa ao campo seguinte e, no último, confirma.
        let (next, d1) = (all.get(i + 1).cloned(), d.clone());
        f.connect_activate(move |_| match &next {
            Some(n) => drop(n.grab_focus()),
            None => d1.yes.emit_clicked(),
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let d1 = d.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key.to_unicode().is_some_and(|c| !c.is_control()) && secret::caps_lock() && key != gdk::Key::Caps_Lock {
                d1.note.set_label(tr("O Caps Lock está ligado"));
            }
            glib::Propagation::Proceed
        });
        f.add_controller(keys);
    }

    let held = fields.clone();
    let (every, d1, t) = (all.clone(), d.clone(), tx.clone());
    d.yes.connect_clicked(move |b| {
        if !b.is_sensitive() {
            return;
        }
        let mut typed: Vec<Secret> = every.iter().map(Secret::take).collect();
        let (again, new) = (typed.pop(), typed.pop());
        let (Some(again), Some(new)) = (again, new) else { return };
        let first = every[0].clone();
        if again.bytes() != new.bytes() {
            d1.note.set_label(tr("As duas senhas novas não são iguais."));
            first.grab_focus();
            return;
        }
        drop(again);
        let now = typed.pop();
        d1.note.set_label(tr("Conferindo…"));
        fields.set_sensitive(false);
        let (d1, t, fields) = (d1.clone(), t.clone(), fields.clone());
        glib::spawn_future_local(async move {
            match account::set_password(now, new).await {
                Ok(()) => {
                    let _ = t.try_send(true);
                }
                Err(e) => {
                    fields.set_sensitive(true);
                    d1.note.set_label(&e);
                    first.grab_focus();
                }
            }
        });
    });
    // No meio da troca não há o que cancelar: em instantes ela dá certo ou diz por que não.
    d.on_cancel(move || {
        if held.is_sensitive() {
            let _ = tx.try_send(false);
        }
    });
    d.window.present();
    all[0].grab_focus();
    let done = rx.recv().await.unwrap_or(false);
    all.iter().for_each(|f| drop(Secret::take(f)));
    d.window.destroy();
    secret::unprotect();
    done
}
