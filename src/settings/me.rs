//! Alto da página Contas: o nome e a senha de quem está usando o computador.

use super::{Card, head, row, say, switch_with};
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
            if password(PasswordAction::Own).await {
                say(&l, tr("Senha mudada."));
            }
        });
    });
    card.add(&line);
    root.append(&card.0);

    root.append(&head(tr("Outras contas deste computador")));
    let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(10)).build();
    root.append(&list);
    local_accounts(&list, None);
}

/// Só administradores podem mudar outras contas. Cada pedido tem sua própria autorização.
///
/// `said` é o que houve com a mudança de administrador de uma conta, que aparece na linha dela.
fn local_accounts(list: &gtk::Box, said: Option<(&str, &str)>) {
    crate::ui::clear(list);
    let card = Card::new();
    let add = gtk::Button::builder().label(tr("Adicionar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
    let line = row(Some("user"), tr("Criar conta"), tr("Uma conta comum, com sua própria senha."), Some(add.upcast_ref()));
    let (l, w) = (list.downgrade(), line.clone());
    add.connect_clicked(move |b| {
        let (l, w, b) = (l.clone(), w.clone(), b.clone());
        b.set_sensitive(false);
        glib::spawn_future_local(async move {
            let login = dialog::name("user", tr("Criar conta"), tr("Nome de usuário"), "", tr("Continuar"), account::good_login).await;
            if let Some(login) = login
                && password(PasswordAction::Create(login)).await
            {
                if let Some(l) = l.upgrade() {
                    local_accounts(&l, None);
                }
            } else {
                b.set_sensitive(true);
                say(&w, tr("Uma conta comum, com sua própria senha."));
            }
        });
    });
    card.add(&line);
    list.append(&card.0);
    for a in account::others() {
        let buttons = gtk::Box::builder().spacing(px(8)).build();
        let name = gtk::Button::builder().label(tr("Mudar o nome")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
        let passwd = gtk::Button::builder().label(tr("Mudar a senha")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
        let title = shown(&a.login, &a.name);
        name.update_property(&[gtk::accessible::Property::Label(&tf!("Mudar o nome de {}", a.login))]);
        passwd.update_property(&[gtk::accessible::Property::Label(&tf!("Mudar a senha de {}", a.login))]);
        buttons.append(&name);
        buttons.append(&passwd);
        let line = row(Some("user"), &title, &a.login, Some(buttons.upcast_ref()));
        let (l, w, who) = (list.downgrade(), line.clone(), a.clone());
        name.connect_clicked(move |b| {
            let (l, w, who, b) = (l.clone(), w.clone(), who.clone(), b.clone());
            b.set_sensitive(false);
            glib::spawn_future_local(async move {
                if let Some(new) = dialog::name("user", tr("Mudar o nome"), tr("Nome"), &who.name, tr("Mudar"), account::good_name).await {
                    match account::set_other_name(&who.login, &new).await {
                        Ok(()) => {
                            if let Some(l) = l.upgrade() { local_accounts(&l, None); }
                        }
                        Err(e) if !e.is_empty() => say(&w, &e),
                        _ => {}
                    }
                }
                b.set_sensitive(true);
            });
        });
        let (w, login, who) = (line.clone(), a.login.clone(), a.clone());
        passwd.connect_clicked(move |b| {
            let (w, login, b) = (w.clone(), login.clone(), b.clone());
            b.set_sensitive(false);
            glib::spawn_future_local(async move {
                if password(PasswordAction::Reset(login)).await {
                    say(&w, tr("Senha mudada."));
                }
                b.set_sensitive(true);
            });
        });
        let card = Card::new();
        card.add(&line);

        let (l, login) = (list.downgrade(), who.login.clone());
        let hint = said.filter(|(w, _)| *w == login).map_or(tr("Pode instalar programas e mudar o sistema, com a própria senha."), |s| s.1);
        card.add(&switch_with(Some("shield"), tr("Administrador"), hint, account::is_admin(&login), move |on| {
            let (l, login) = (l.clone(), login.clone());
            glib::spawn_future_local(async move {
                let r = account::set_admin(&login, on).await;
                // Feito, cancelado ou recusado, a lista mostra como ficou.
                let said = r.err().filter(|e| !e.is_empty());
                if let Some(l) = l.upgrade() {
                    local_accounts(&l, said.as_deref().map(|e| (login.as_str(), e)));
                }
            });
        }));

        let b = gtk::Button::builder().label(tr("Apagar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
        b.update_property(&[gtk::accessible::Property::Label(&tf!("Apagar a conta {}", who.login))]);
        let line = row(Some("trash"), tr("Apagar a conta"), tr("Você escolhe se os arquivos dela ficam guardados."), Some(b.upcast_ref()));
        let (l, w) = (list.downgrade(), line.clone());
        b.connect_clicked(move |b| {
            let (l, w, b, who) = (l.clone(), w.clone(), b.clone(), who.clone());
            glib::spawn_future_local(async move {
                let files = gtk::CheckButton::builder().label(tr("Apagar também todos os arquivos dela")).css_classes(["ask-check"]).build();
                let lines = [shown(&who.login, &who.name), tr("Sem marcar abaixo, a pasta pessoal fica guardada, e só o administrador abre.").into()];
                let d = dialog::Dialog::new("wind-conta", "trash", tr("Apagar esta conta?"), &lines, Some(files.upcast_ref()), tr("Apagar"));
                if !d.answer().await {
                    return;
                }
                b.set_sensitive(false);
                match account::delete(&who.login, files.is_active()).await {
                    Ok(()) => {
                        if let Some(l) = l.upgrade() { local_accounts(&l, None); }
                    }
                    Err(e) if !e.is_empty() => say(&w, &e),
                    _ => {}
                }
                b.set_sensitive(true);
            });
        });
        card.add(&line);
        list.append(&card.0);
    }
}

#[derive(Clone)]
enum PasswordAction {
    Own,
    Create(String),
    Reset(String),
}

/// O nome que aparece e, se for outro, o de entrada, que não muda.
fn shown(login: &str, name: &str) -> String {
    if name.eq_ignore_ascii_case(login) { name.into() } else { tf!("{} ({} ao entrar)", name, login) }
}

/// Pergunta e muda a senha. Uma senha recusada deixa a janela aberta, com o motivo.
async fn password(action: PasswordAction) -> bool {
    secret::protect();
    let fields = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(10)).build();
    let mut all = Vec::new();
    let hints = [tr("Senha atual"), tr("Senha nova"), tr("Senha nova outra vez")];
    let skip = usize::from(!matches!(&action, PasswordAction::Own) || !account::has_password());
    for hint in &hints[skip..] {
        let pill = gtk::Box::builder().css_classes(["ask-field"]).build();
        let f = secret::field(hint);
        pill.append(&f);
        fields.append(&pill);
        all.push(f);
    }
    let (title, detail, yes) = match &action {
        PasswordAction::Own => (tr("Mudar a senha"), vec![], tr("Mudar")),
        PasswordAction::Create(login) => (tr("Criar conta"), vec![login.clone(), tr("Use pelo menos 8 caracteres.").into()], tr("Criar")),
        PasswordAction::Reset(login) => (tr("Mudar a senha"), vec![login.clone(), tr("Use pelo menos 8 caracteres.").into()], tr("Mudar")),
    };
    let d = Rc::new(dialog::Dialog::new("wind-senha", "lock", title, &detail, Some(fields.upcast_ref()), yes));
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
        let (d1, t, fields, action) = (d1.clone(), t.clone(), fields.clone(), action.clone());
        glib::spawn_future_local(async move {
            let result = match action {
                PasswordAction::Own => account::set_password(now, new).await,
                PasswordAction::Create(login) => account::new_password(&login, new, true).await,
                PasswordAction::Reset(login) => account::new_password(&login, new, false).await,
            };
            match result {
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
    d.leave();
    secret::unprotect();
    done
}
