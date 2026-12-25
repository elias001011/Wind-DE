//! Página Energia. Só mostra o que este computador tem: sem bateria ou tampa, essas linhas não aparecem.

use super::{App, Card, choice, head, page};
use crate::bus;
use crate::config::{Lid, PowerButton};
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
    let (mut battery, mut lid) = (false, false);
    let system = bus::system().await;
    if let Some(c) = &system {
        battery = power::battery(c).await.is_some();
        lid = power::has_lid(c).await;
        if let Some(p) = power::profiles(c).await {
            root.append(&head("Modo de desempenho"));
            root.append(&profiles(c, p));
        }
    }
    let e = app.config.get().energy.clone();
    let sources = [("Na bateria", "battery", "_bateria", battery), ("Na tomada", "plug", "", true)];

    root.append(&head("Apagar a tela"));
    let card = Card::new();
    for (title, icon, end, _) in sources.into_iter().filter(|s| s.3) {
        let now = if end.is_empty() { e.blank.plugged } else { e.blank.battery };
        let title = if battery { title } else { "Depois de" };
        card.add(&wait(&app, icon, title, now, "tela", format!("apagar_minutos{end}")));
    }
    root.append(&card.0);

    root.append(&head("Suspender"));
    let card = Card::new();
    for (title, icon, end, _) in sources.into_iter().filter(|s| s.3) {
        let now = if end.is_empty() { e.suspend.plugged } else { e.suspend.battery };
        let title = if battery { title } else { "Depois de" };
        card.add(&wait(&app, icon, title, now, "energia", format!("suspender_minutos{end}")));
    }
    if lid {
        card.add(&pick(&app, "laptop", "Ao fechar a tampa", &Lid::ALL, e.lid, "tampa"));
    }
    root.append(&card.0);

    root.append(&head("Botão de ligar"));
    let card = Card::new();
    card.add(&pick(&app, "power", "Ao apertar", &PowerButton::ALL, e.button, "botao_ligar"));
    root.append(&card.0);
}

pub fn minutes(m: u32) -> String {
    match m {
        0 => "Nunca".into(),
        1 => "1 minuto".into(),
        60 => "1 hora".into(),
        m if m % 60 == 0 => format!("{} horas", m / 60),
        m => format!("{m} minutos"),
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

fn pick<T: Copy + PartialEq + 'static>(
    app: &Rc<App>,
    icon: &str,
    title: &str,
    all: &'static [(T, &'static str, &'static str)],
    now: T,
    key: &'static str,
) -> gtk::Button {
    let current = Rc::new(std::cell::Cell::new(now));
    let name = all.iter().find(|a| a.0 == now).map_or("", |a| a.2);
    let (c, app) = (current.clone(), app.clone());
    let options = move || all.iter().map(|a| (a.2.to_string(), a.0 == c.get())).collect();
    choice(Some(icon), title, name, options, move |i| {
        current.set(all[i].0);
        app.save("energia", key, all[i].1);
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
        let icon = match id.as_str() {
            "power-saver" => "leaf",
            "performance" => "energy",
            _ => "gauge",
        };
        let line = gtk::Box::builder().spacing(px(9)).halign(gtk::Align::Center).build();
        line.append(&Icon::new(icon, px(18)));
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

    let show = {
        let (buttons, note) = (buttons.clone(), note.clone());
        move |active: &str| {
            for (id, b) in &buttons {
                b.set_active(id == active);
            }
            note.set_label(match active {
                "performance" => "O máximo do computador. Esquenta e gasta mais.",
                "power-saver" => "Gasta menos, com desempenho menor.",
                _ => "Bom para o dia a dia. Em jogos, use o Desempenho.",
            });
        }
    };
    show(&p.active);
    for (id, b) in &buttons {
        let (id, c, show, note) = (id.clone(), c.clone(), show.clone(), note.clone());
        b.connect_clicked(move |_| {
            show(&id);
            let (id, c, note) = (id.clone(), c.clone(), note.clone());
            glib::spawn_future_local(async move {
                if power::set_profile(&c, &id).await.is_err() {
                    note.set_label("O sistema não aceitou o pedido.");
                }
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
