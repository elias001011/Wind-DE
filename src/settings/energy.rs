//! Página Energia. Só mostra o que este computador tem: sem bateria ou tampa, essas linhas não aparecem.

use super::{App, Card, choice, head, page, pick, toggle};
use crate::bus;
use crate::config::{Lid, PowerButton};
use crate::i18n::tr;
use crate::icon::Icon;
use crate::power;
use crate::ui::{self, px};
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

const MINUTES: [u32; 10] = [1, 2, 3, 5, 10, 15, 30, 60, 120, 0];

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let (root2, app) = (root.clone(), app.clone());
    glib::spawn_future_local(async move { fill(root2, app).await });
    root.upcast()
}

async fn fill(root: gtk::Box, app: Rc<App>) {
    let (mut battery, mut lid, mut sleeps) = (false, false, true);
    let system = bus::system().await;
    if let Some(c) = &system {
        battery = power::battery(c).await.is_some();
        lid = power::has_lid(c).await;
        sleeps = power::can_suspend(c).await;
        if let Some(p) = power::profiles(c).await {
            root.append(&head(tr("Modo de desempenho")));
            root.append(&profiles(c, p));
        }
    }
    if battery {
        root.append(&head(tr("Bateria")));
        let card = Card::new();
        let on = crate::config::text("energia", "porcentagem_ilha").as_deref() == Some("true");
        card.add(&toggle(&app, "battery", tr("Mostrar porcentagem na ilha"), "", on, "energia", "porcentagem_ilha"));
        root.append(&card.0);
    }
    let e = app.config.get().energy.clone();
    let sources = [(tr("Na bateria"), "battery", "_bateria", battery), (tr("Na tomada"), "plug", "", true)];

    root.append(&head(tr("Apagar a tela")));
    let card = Card::new();
    for (title, icon, end, _) in sources.into_iter().filter(|s| s.3) {
        let now = if end.is_empty() { e.blank.plugged } else { e.blank.battery };
        let title = if battery { title } else { tr("Depois de") };
        card.add(&wait(&app, icon, title, now, "tela", format!("apagar_minutos{end}")));
    }
    root.append(&card.0);

    if sleeps || lid {
        root.append(&head(if sleeps { tr("Suspender") } else { tr("Tampa") }));
    }
    let card = Card::new();
    for (title, icon, end, _) in sources.into_iter().filter(|s| s.3 && sleeps) {
        let now = if end.is_empty() { e.suspend.plugged } else { e.suspend.battery };
        let title = if battery { title } else { tr("Depois de") };
        card.add(&wait(&app, icon, title, now, "energia", format!("suspender_minutos{end}")));
    }
    if lid {
        card.add(&pick(&app, "laptop", tr("Ao fechar a tampa"), &Lid::ALL, e.lid, "energia", "tampa"));
    }
    if sleeps || lid {
        root.append(&card.0);
    }

    root.append(&head(tr("Botão de ligar")));
    let card = Card::new();
    card.add(&pick(&app, "power", tr("Ao apertar"), &PowerButton::ALL, e.button, "energia", "botao_ligar"));
    root.append(&card.0);
}

pub fn minutes(m: u32) -> String {
    match m {
        0 => tr("Nunca").into(),
        1 => tr("1 minuto").into(),
        60 => tr("1 hora").into(),
        m if m % 60 == 0 => tf!("{} horas", m / 60),
        m => tf!("{} minutos", m),
    }
}

/// Linha de tempo parado, em minutos.
fn wait(app: &Rc<App>, icon: &str, title: &str, now: u32, group: &'static str, key: String) -> gtk::Button {
    let mut all = MINUTES.to_vec();
    if !all.contains(&now) {
        // Valor escrito à mão no arquivo.
        all.insert(all.partition_point(|m| *m != 0 && *m < now), now);
    }
    let current = Rc::new(std::cell::Cell::new(now));
    let (list, c) = (all.clone(), current.clone());
    let app = app.clone();
    let options = move || list.iter().map(|m| (minutes(*m), *m == c.get())).collect();
    choice(Some(icon), title, &minutes(now), options, move |i| {
        current.set(all[i]);
        app.save(group, &key, &all[i].to_string());
    })
}

/// Os modos lado a lado, com uma frase sobre o escolhido.
fn profiles(c: &gtk::gio::DBusConnection, p: power::Profiles) -> gtk::Box {
    let card = Card::new();
    let inner = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["set-block"]).build();
    let bar = gtk::Box::builder().css_classes(["set-segments"]).homogeneous(true).build();
    let note = ui::label("", "set-detail");
    note.set_wrap(true);
    let mut buttons: Vec<(String, gtk::ToggleButton)> = Vec::new();
    for id in &p.all {
        let line = gtk::Box::builder().spacing(px(9)).halign(gtk::Align::Center).build();
        line.append(&Icon::new(crate::power::profile_icon(id), px(18)));
        line.append(&gtk::Label::new(Some(power::profile_name(id))));
        let b = gtk::ToggleButton::builder().child(&line).css_classes(["set-segment"]).build();
        if let Some((_, first)) = buttons.first() {
            b.set_group(Some(first));
        }
        bar.append(&b);
        buttons.push((id.clone(), b));
    }
    inner.append(&bar);
    inner.append(&note);
    card.add(&inner);

    let current = Rc::new(RefCell::new(p.active.clone()));
    let show = {
        let (buttons, note, current) = (buttons.clone(), note.clone(), current.clone());
        move |active: &str| {
            current.replace(active.to_string());
            for (id, b) in &buttons {
                b.set_active(id == active);
            }
            note.set_label(match active {
                "performance" => tr("O máximo do computador. Esquenta e gasta mais."),
                "power-saver" => tr("Gasta menos, com desempenho menor."),
                _ => tr("Bom para o dia a dia. Em jogos, use o Desempenho."),
            });
        }
    };
    show(&p.active);
    for (id, b) in &buttons {
        let (id, c, show, note, bar, current) = (id.clone(), c.clone(), show.clone(), note.clone(), bar.clone(), current.clone());
        b.connect_clicked(move |_| {
            let before = current.borrow().clone();
            bar.set_sensitive(false);
            let (id, c, note, bar, show) = (id.clone(), c.clone(), note.clone(), bar.clone(), show.clone());
            glib::spawn_future_local(async move {
                let ok = power::set_profile(&c, &id).await.is_ok();
                let actual = power::profiles(&c).await.map(|p| p.active);
                show(actual.as_deref().unwrap_or(if ok { &id } else { &before }));
                if !ok {
                    note.set_label(tr("O sistema não aceitou o pedido."));
                }
                bar.set_sensitive(true);
            });
        });
    }
    // O painel da ilha também troca o modo.
    let (c2, show) = (c.clone(), show.clone());
    let watch = power::watch_profiles(c, move || {
        let (c, show) = (c2.clone(), show.clone());
        glib::spawn_future_local(async move {
            if let Some(p) = power::profiles(&c).await {
                show(&p.active);
            }
        });
    });
    let watch = RefCell::new(Some(watch));
    card.0.connect_destroy(move |_| drop(watch.take()));
    card.0
}

#[cfg(test)]
mod tests {
    #[test]
    fn tempos_por_extenso() {
        assert_eq!([0, 1, 5, 60, 90, 120].map(super::minutes), ["Nunca", "1 minuto", "5 minutos", "1 hora", "90 minutos", "2 horas"]);
    }
}
