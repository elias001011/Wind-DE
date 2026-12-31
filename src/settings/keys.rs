//! Atalhos, em Teclado e mouse: trocar os da Wind e criar outros, para um aplicativo ou um comando.

use super::{App, Card, choice, head, page, row};
use crate::config::Quick;
use crate::dialog::Dialog;
use crate::i18n::tr;
use crate::icon::Icon;
use crate::keys::{self, ICONS, Key, Keys, NONE, Own, Pressed, Run, User};
use crate::quick::{image, title};
use crate::ui::{self, px};
use crate::{apps, config, session, tell};
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// Os que não mudam: a tecla Super, os lugares da dock, a troca de janelas e os de dentro da interface.
const FIXED: [(&str, &str); 6] = [
    ("Super", "Menu iniciar"),
    ("Super + 1 a 9", "Aplicativo daquele lugar da dock"),
    ("Alt + Tab", "Trocar de janela"),
    ("Tecla de menu", "Opções do item em foco"),
    ("Tab e setas", "Andar pelos itens"),
    ("Esc", "Fechar ou voltar"),
];
/// Sem nenhuma tecla por esse tempo, a janela fecha e os outros atalhos voltam.
const PATIENCE: Duration = Duration::from_secs(55);

/// Qual atalho está sendo mudado.
#[derive(Clone)]
enum Target {
    Wind(&'static Key),
    Own(Own),
    New(New),
}

/// Um atalho que ainda não existe.
#[derive(Clone)]
struct New {
    run: Run,
    name: Option<String>,
    icon: Option<String>,
}

/// O que se escreve de um comando.
#[derive(Clone, Default)]
struct Command {
    text: String,
    name: String,
    icon: String,
}

#[derive(Clone, PartialEq)]
enum Answer {
    Set(String),
    Normal,
    Delete,
    /// Mudar o comando, o nome ou o ícone dele.
    Edit,
}

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    fill(app, &root);
    root.upcast()
}

fn fill(app: &Rc<App>, root: &gtk::Box) {
    ui::clear(root);
    let now = app.config.get().keys.clone();
    let mine = session::own_labwc().is_some();
    let quick = app.config.get().quick;
    let list = |title: &str, rows: Vec<gtk::Widget>| {
        root.append(&head(title));
        let card = Card::new();
        card.0.add_css_class("set-tight");
        rows.iter().for_each(|r| card.add(r));
        root.append(&card.0);
    };

    let mut rows: Vec<gtk::Widget> = now
        .own
        .iter()
        .map(|o| {
            let icon = image(o, px(20), |i| super::pieces::dim_icon(i).upcast());
            let keys = if o.keys == NONE { String::new() } else { keys::label(&o.keys) };
            let b = line(Some(&icon), &title(o), &keys);
            open(app, root, &b, Target::Own(o.clone()));
            if quick == Quick::Off { b.upcast() } else { with_star(app, b, o) }
        })
        .collect();
    rows.push(create(app, root).upcast());
    root.append(&head(tr("Seus atalhos")));
    let card = Card::new();
    card.add(&button_choice(app, root, quick));
    root.append(&card.0);
    let card = Card::new();
    card.0.add_css_class("set-tight");
    card.0.add_css_class("set-gap");
    rows.iter().for_each(|r| card.add(r));
    root.append(&card.0);
    root.append(&ui::note(if quick == Quick::Off {
        tr("Clique em um atalho para trocar as teclas.")
    } else {
        tr("A estrela põe o atalho no botão. Clique em um atalho para trocar as teclas.")
    }));

    if mine {
        root.append(&ui::note(tr("Os da Wind estão no seu arquivo rc.xml, em ~/.config/wind/labwc, e só mudam por lá.")));
    } else {
        for (name, all) in &keys::GROUPS {
            let rows = all.iter().map(|k| {
                let b = line(None, tr(k.title), &now.text(k.id));
                open(app, root, &b, Target::Wind(k));
                b.upcast()
            });
            list(tr(name), rows.collect());
        }
        let mut fixed: Vec<(&str, &str)> = FIXED.to_vec();
        if app.config.get().magnifier {
            fixed.insert(3, ("Super + (+), (-) e 0", "Lupa"));
        }
        let rows = fixed.iter().map(|(k, what)| row(None, tr(what), "", Some(ui::label(tr(k), "set-keys").upcast_ref())).upcast());
        list(tr("Fixos"), rows.collect());
    }

    if !now.changed.is_empty() && !mine {
        let b = gtk::Button::builder().label(tr("Voltar todos ao padrão")).css_classes(["pill-button"]).halign(gtk::Align::Center).build();
        b.set_margin_top(px(20));
        let (a, r) = (app.clone(), root.clone());
        b.connect_clicked(move |_| {
            if a.edit_local("teclado", |file| {
                for k in keys::all() {
                    let _ = file.remove_key(keys::GROUP, k.id);
                }
            }) {
                fill(&a, &r);
            }
        });
        root.append(&b);
    }
}

/// Liga o botão de atalhos e escolhe o jeito dele.
fn button_choice(app: &Rc<App>, root: &gtk::Box, now: Quick) -> gtk::Button {
    let name = Quick::ALL.iter().find(|q| q.0 == now).map_or("", |q| tr(q.2));
    let options = move || Quick::ALL.iter().map(|q| (tr(q.2).to_string(), q.0 == now)).collect();
    let detail = tr("Fica do outro lado da ilha, com os atalhos marcados.");
    let (a, r) = (app.clone(), root.clone());
    super::pieces::choice_with(Some("star"), tr("Botão de atalhos"), detail, name, options, move |i| {
        a.save("dock", "atalhos", Quick::ALL[i].1);
        let (a, r) = (a.clone(), r.clone());
        // A lista de opções ainda está fechando em cima da linha.
        glib::idle_add_local_once(move || fill(&a, &r));
    })
}

/// A linha com a estrela, que põe e tira o atalho do botão. Ela fica por cima: um botão dentro de outro não recebe foco.
fn with_star(app: &Rc<App>, line: gtk::Button, own: &Own) -> gtk::Widget {
    let star = gtk::ToggleButton::builder().css_classes(["set-star"]).active(own.quick).build();
    star.set_halign(gtk::Align::End);
    star.set_valign(gtk::Align::Center);
    let draw = |b: &gtk::ToggleButton| b.set_child(Some(&Icon::new(if b.is_active() { "starred" } else { "star" }, px(19))));
    draw(&star);
    star.set_tooltip_text(Some(tr("Mostrar no botão de atalhos")));
    star.update_property(&[gtk::accessible::Property::Label(&format!("{}: {}", title(own), tr("Mostrar no botão de atalhos")))]);
    let (a, group) = (app.clone(), own.group.clone());
    star.connect_toggled(move |b| {
        draw(b);
        a.save(&group, "no_botao", if b.is_active() { "true" } else { "false" });
    });
    if let Some(row) = line.child() {
        row.add_css_class("set-starred");
    }
    let over = gtk::Overlay::builder().child(&line).build();
    over.add_overlay(&star);
    over.upcast()
}

fn line(icon: Option<&gtk::Widget>, name: &str, keys: &str) -> gtk::Button {
    let line = super::pieces::row_with(icon, name, "", Some(ui::label(keys, "set-keys").upcast_ref()));
    let b = gtk::Button::builder().child(&line).css_classes(["set-choice"]).build();
    b.update_property(&[gtk::accessible::Property::Label(&format!("{name}: {keys}"))]);
    b
}

/// A linha que cria um atalho: escolhe o que ele abre e depois a combinação.
fn create(app: &Rc<App>, root: &gtk::Box) -> gtk::Button {
    let all: Rc<RefCell<Vec<String>>> = Rc::default();
    let list = all.clone();
    let options = move || {
        let found = apps::all();
        *list.borrow_mut() = found.iter().map(|a| a.id.clone()).collect();
        let command = (tr("Um comando").to_string(), false);
        std::iter::once(command).chain(found.into_iter().map(|a| (a.name, false))).collect()
    };
    let (a, r) = (app.clone(), root.clone());
    choice(Some("plus"), tr("Criar atalho"), "", options, move |i| {
        let run = i.checked_sub(1).and_then(|i| all.borrow().get(i).cloned()).map(Run::App);
        let (a, r) = (a.clone(), r.clone());
        glib::spawn_future_local(async move {
            let new = match run {
                Some(run) => Some(New { run, name: None, icon: None }),
                None => edit(&Command::default(), tr("Continuar")).await.map(|c| New {
                    run: Run::Command(c.text),
                    name: Some(c.name).filter(|n| !n.is_empty()),
                    icon: Some(c.icon),
                }),
            };
            if let Some(new) = new {
                change(&a, &Target::New(new)).await;
            }
            fill(&a, &r);
        });
    })
}

fn open(app: &Rc<App>, root: &gtk::Box, b: &gtk::Button, target: Target) {
    let (a, r) = (app.clone(), root.clone());
    b.connect_clicked(move |b| {
        // O lugar do foco, para voltar a ele depois de a lista ser montada de novo.
        let at = buttons(&r).iter().position(|x| x == b);
        let (a, r, target) = (a.clone(), r.clone(), target.clone());
        glib::spawn_future_local(async move {
            if change(&a, &target).await {
                fill(&a, &r);
                if let Some(b) = at.and_then(|i| buttons(&r).into_iter().nth(i)) {
                    b.grab_focus();
                }
            }
        });
    });
}

fn buttons(root: &gtk::Box) -> Vec<gtk::Button> {
    let mut out = Vec::new();
    super::walk(root.upcast_ref(), &mut |w| out.extend(w.clone().downcast::<gtk::Button>()));
    out
}

/// Pergunta o comando.
pub async fn command(icon: &str, title: &str, text: &str) -> Option<String> {
    let entry = gtk::Entry::builder().placeholder_text(tr("Comando")).css_classes(["ask-field"]).activates_default(true).build();
    entry.update_property(&[gtk::accessible::Property::Label(tr("Comando"))]);
    let d = Dialog::new("wind-atalho", icon, title, &[text.into()], Some(entry.upcast_ref()), tr("Continuar"));
    d.window.set_default_widget(Some(&d.yes));
    d.yes.set_sensitive(false);
    let yes = d.yes.clone();
    entry.connect_changed(move |e| yes.set_sensitive(!e.text().trim().is_empty()));
    let (tx, rx) = async_channel::bounded(1);
    let t = tx.clone();
    d.yes.connect_clicked(move |_| {
        let _ = t.try_send(Some(entry.text().trim().to_string()));
    });
    d.on_cancel(move || {
        let _ = tx.try_send(None);
    });
    d.window.present();
    let out = rx.recv().await.ok().flatten();
    d.leave();
    out
}

/// Pergunta o comando, o nome e o ícone.
async fn edit(now: &Command, yes: &str) -> Option<Command> {
    let entry = |hint: &str, text: &str| {
        let e = gtk::Entry::builder().placeholder_text(hint).text(text).css_classes(["ask-field"]).activates_default(true).build();
        e.update_property(&[gtk::accessible::Property::Label(hint)]);
        e
    };
    let (text, name) = (entry(tr("Comando"), &now.text), entry(tr("Nome, se quiser"), &now.name));
    let grid = gtk::Grid::builder().column_homogeneous(true).row_spacing(px(6)).column_spacing(px(6)).build();
    let chosen = Rc::new(RefCell::new(if now.icon.is_empty() { ICONS[0].to_string() } else { now.icon.clone() }));
    let mut first: Option<gtk::ToggleButton> = None;
    for (i, icon) in ICONS.iter().enumerate() {
        let b = gtk::ToggleButton::builder().child(&Icon::new(icon, px(22))).css_classes(["ask-icon"]).build();
        b.update_property(&[gtk::accessible::Property::Label(&tf!("Ícone {}", i + 1))]);
        b.set_group(first.as_ref());
        b.set_active(*icon == chosen.borrow().as_str());
        let c = chosen.clone();
        b.connect_toggled(move |b| {
            if b.is_active() {
                c.replace(icon.to_string());
            }
        });
        grid.attach(&b, i as i32 % 8, i as i32 / 8, 1, 1);
        first.get_or_insert(b);
    }
    let middle = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(10)).build();
    middle.append(&text);
    middle.append(&name);
    middle.append(&grid);
    let line = tr("O que ele deve fazer? Escreva como no terminal.");
    let d = Dialog::new("wind-atalho", "keyboard", tr("Atalho para um comando"), &[line.into()], Some(middle.upcast_ref()), yes);
    d.window.set_default_widget(Some(&d.yes));
    d.yes.set_sensitive(!now.text.is_empty());
    let ok = d.yes.clone();
    text.connect_changed(move |e| ok.set_sensitive(!e.text().trim().is_empty()));
    let (tx, rx) = async_channel::bounded(1);
    let t = tx.clone();
    d.yes.connect_clicked(move |_| {
        let trim = |e: &gtk::Entry| e.text().trim().to_string();
        let _ = t.try_send(Some(Command { text: trim(&text), name: trim(&name), icon: chosen.borrow().clone() }));
    });
    d.on_cancel(move || {
        let _ = tx.try_send(None);
    });
    d.window.present();
    let out = rx.recv().await.ok().flatten();
    d.leave();
    out
}

/// Pergunta a combinação e grava. Diz se algo mudou.
async fn change(app: &Rc<App>, target: &Target) -> bool {
    // O compositor pega os atalhos antes de qualquer janela. Parados, a combinação chega aqui.
    tell("atalhos-parar");
    let answer = capture(app, target).await;
    tell("atalhos-voltar");
    let Some(answer) = answer else { return false };
    let edited = if answer == Answer::Edit {
        let Target::Own(o) = target else { return false };
        let Run::Command(text) = &o.run else { return false };
        let before = Command { text: text.clone(), name: o.name.clone().unwrap_or_default(), icon: o.icon().into() };
        let Some(c) = edit(&before, tr("Salvar")).await else { return false };
        Some(c)
    } else {
        None
    };
    let quick = app.config.get().quick;
    app.edit_local("teclado", |file| {
        let now = Keys::read(file);
        match (&answer, target) {
            (Answer::Set(c), Target::Wind(k)) => {
                take(file, &now, &[c], target);
                file.set_string(keys::GROUP, k.id, c);
            }
            (Answer::Set(c), Target::Own(o)) => {
                take(file, &now, &[c], target);
                file.set_string(&o.group, "teclas", c);
            }
            (Answer::Set(c), Target::New(new)) => {
                take(file, &now, &[c], target);
                let group = now.free_group();
                file.set_string(&group, "teclas", c);
                match &new.run {
                    Run::App(id) => file.set_string(&group, "aplicativo", id),
                    Run::Command(c) => file.set_string(&group, "comando", c),
                }
                for (key, value) in [("nome", &new.name), ("icone", &new.icon)] {
                    value.iter().for_each(|v| file.set_string(&group, key, v));
                }
                if quick != Quick::Off {
                    file.set_string(&group, "no_botao", "true");
                }
            }
            (Answer::Edit, Target::Own(o)) => {
                let Some(c) = &edited else { return };
                file.set_string(&o.group, "comando", &c.text);
                file.set_string(&o.group, "icone", &c.icon);
                if c.name.is_empty() {
                    let _ = file.remove_key(&o.group, "nome");
                } else {
                    file.set_string(&o.group, "nome", &c.name);
                }
            }
            (Answer::Normal, Target::Wind(k)) => {
                take(file, &now, k.normal, target);
                let _ = file.remove_key(keys::GROUP, k.id);
            }
            (Answer::Delete, Target::Own(o)) => {
                let _ = file.remove_group(&o.group);
            }
            _ => {}
        }
    })
}

/// Tira as combinações de quem as tinha escolhido. Quem as tinha por padrão perde sozinho.
fn take(file: &glib::KeyFile, now: &Keys, combos: &[&str], target: &Target) {
    for c in combos.iter().filter(|c| **c != NONE) {
        for (id, _) in now.changed.iter().filter(|(_, k)| keys::same(k, c)) {
            if !matches!(target, Target::Wind(k) if k.id == id) {
                file.set_string(keys::GROUP, id, NONE);
            }
        }
        for o in now.own.iter().filter(|o| keys::same(&o.keys, c)) {
            if !matches!(target, Target::Own(t) if t.group == o.group) {
                file.set_string(&o.group, "teclas", NONE);
            }
        }
    }
}

/// O recado sobre uma combinação e se ela pode ser usada.
fn verdict(now: &Keys, combo: &str, target: &Target, stock: &str, taken: &[&str]) -> (String, bool) {
    let other = match now.user(combo, stock, taken) {
        Some(User::Fixed) => return (tr("Essa combinação é fixa. Escolha outra.").into(), false),
        Some(User::Wind(id)) if !matches!(target, Target::Wind(k) if k.id == id) => {
            keys::all().find(|k| k.id == id).map(|k| tr(k.title).into())
        }
        Some(User::Own(i)) if !matches!(target, Target::Own(t) if t.group == now.own[i].group) => Some(title(&now.own[i])),
        _ => None,
    };
    match other {
        Some(name) => (tf!("Hoje ela é de: {}. Ao salvar, passa para este.", name), true),
        None if keys::common(combo) => (tr("Alguns aplicativos usam essa combinação, e ela deixaria de funcionar neles.").into(), true),
        None => (String::new(), true),
    }
}

/// A janela que espera a combinação.
async fn capture(app: &Rc<App>, target: &Target) -> Option<Answer> {
    let now = app.config.get().keys.clone();
    let (name, combos, yes) = match target {
        Target::Wind(k) => (tr(k.title).to_string(), now.text(k.id), tr("Salvar")),
        Target::Own(o) => (title(o), keys::label(&o.keys), tr("Salvar")),
        Target::New(n) => {
            let own = Own { group: String::new(), keys: NONE.into(), run: n.run.clone(), name: n.name.clone(), icon: None, quick: false };
            (title(&own), tr("Aperte as teclas").to_string(), tr("Criar"))
        }
    };
    let shown = gtk::Label::builder().label(combos).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
    // Um texto não fica com o foco; o quadro dele fica.
    let field = gtk::Box::builder().css_classes(["ask-keys"]).focusable(true).build();
    field.append(&shown);
    let middle = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(10)).build();
    middle.append(&field);
    // Com o botão ligado, um atalho novo pode ficar só nele.
    let free = matches!(target, Target::New(_)) && app.config.get().quick != Quick::Off;
    let own = free || !matches!(target, Target::New(_));
    let text = match target {
        Target::New(_) if free => tr("Escolha a combinação, ou crie sem teclas, para usar só pelo botão. Esc cancela."),
        Target::New(_) => tr("Escolha a combinação. Esc cancela."),
        _ => tr("Aperte a combinação nova. Backspace deixa sem atalho e Esc cancela."),
    };
    let d = Dialog::new("wind-atalho", "keyboard", &name, &[text.into()], Some(middle.upcast_ref()), yes);
    d.keep_note();
    d.yes.set_sensitive(free);
    let choice: Rc<RefCell<Option<Answer>>> = Rc::new(RefCell::new(free.then(|| Answer::Set(NONE.into()))));
    let (tx, rx) = async_channel::bounded(1);

    let extra = match target {
        Target::Wind(k) if now.of(k.id) != k.normal => vec![(tr("Voltar ao padrão"), Answer::Normal)],
        Target::Own(Own { run: Run::Command(_), .. }) => {
            vec![(tr("Mudar comando, nome e ícone"), Answer::Edit), (tr("Apagar este atalho"), Answer::Delete)]
        }
        Target::Own(_) => vec![(tr("Apagar este atalho"), Answer::Delete)],
        _ => vec![],
    };
    for (text, answer) in extra {
        let b = gtk::Button::builder().label(text).css_classes(["pill-button"]).build();
        let tx = tx.clone();
        b.connect_clicked(move |_| {
            let _ = tx.try_send(Some(answer.clone()));
        });
        middle.append(&b);
    }

    let stock = session::stock_rc();
    let mut taken: Vec<&str> = Vec::new();
    if app.config.get().magnifier {
        taken.extend(keys::ZOOM.iter().map(|z| z.0));
    }
    if app.config.get().input.second.is_some() && app.config.get().input.swap == config::Swap::SuperSpace {
        taken.push("W-space");
    }
    let press = gtk::EventControllerKey::new();
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (choose, yes, note, target, spot) = (choice.clone(), d.yes.clone(), d.note.clone(), target.clone(), field.clone());
    press.connect_key_pressed(move |ctl, key, code, mods| {
        let set = |combo: &str| {
            shown.set_label(&keys::label(combo));
            let (text, fine) = if combo == NONE { (String::new(), true) } else { verdict(&now, combo, &target, &stock, &taken) };
            note.set_label(&text);
            yes.set_sensitive(fine);
            *choose.borrow_mut() = Some(Answer::Set(combo.into()));
        };
        match keys::pressed(&base_name(ctl, key, code), mods) {
            Pressed::Waiting => glib::Propagation::Proceed,
            Pressed::Combo(c) => {
                set(&c);
                glib::Propagation::Stop
            }
            // Com o foco em um botão, espaço, Enter e Tab são dele.
            Pressed::Alone if !spot.has_focus() => glib::Propagation::Proceed,
            Pressed::Alone => match key {
                gdk::Key::BackSpace if own => {
                    set(NONE);
                    glib::Propagation::Stop
                }
                gdk::Key::Return | gdk::Key::KP_Enter => {
                    if yes.is_sensitive() {
                        yes.emit_clicked();
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::Escape | gdk::Key::Tab | gdk::Key::ISO_Left_Tab => glib::Propagation::Proceed,
                _ => {
                    note.set_label(tr("Junte com Super, Ctrl ou Alt."));
                    glib::Propagation::Stop
                }
            },
        }
    });
    d.window.add_controller(press);

    let t = tx.clone();
    d.yes.connect_clicked(move |_| {
        let _ = t.try_send(choice.borrow().clone());
    });
    let t = tx.clone();
    d.on_cancel(move || {
        let _ = t.try_send(None);
    });
    d.window.present();
    field.grab_focus();
    let bored = glib::timeout_add_local_once(PATIENCE, move || {
        let _ = tx.try_send(None);
    });
    let out = rx.recv().await.ok().flatten();
    // Se foi ele que respondeu, já não existe.
    if glib::MainContext::default().find_source_by_id(&bored).is_some() {
        bored.remove();
    }
    d.leave();
    out
}

/// Nome da tecla sem contar o Shift: com ele, o "4" chegaria como "$".
fn base_name(ctl: &gtk::EventControllerKey, key: gdk::Key, code: u32) -> String {
    let layout = ctl.current_event().and_then(|e| e.downcast::<gdk::KeyEvent>().ok()).map_or(0, |e| e.layout() as i32);
    let all = ctl.widget().map(|w| w.display()).and_then(|d| d.map_keycode(code)).unwrap_or_default();
    let plain = |group: i32| all.iter().find(|(k, _)| k.group() == group && k.level() == 0).map(|(_, key)| *key);
    let key = plain(layout).or_else(|| plain(0)).unwrap_or_else(|| key.to_lower());
    key.name().map(|n| n.to_string()).unwrap_or_default()
}
