//! Página Menu iniciar: o que aparece, onde a busca procura, o clima e o que abre o menu.

use super::{App, Card, choice, head, page, pick, row, switch_with, toggle};
use crate::config::{self, Opens};
use crate::ui::{self, px};
use crate::weather::{self, Place};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let (m, by_category) = (app.config.get().menu.clone(), app.config.get().by_category);

    root.append(&head("O que mostrar"));
    let card = Card::new();
    let two = |names: [&'static str; 2], now: Rc<std::cell::Cell<bool>>| {
        move || names.iter().enumerate().map(|(i, n)| (n.to_string(), now.get() == (i == 1))).collect()
    };
    let clock = toggle(app, "clock", "Relógio e data", "", m.clock, "menu", "relogio");
    clock.set_sensitive(m.side_panel);

    let names = ["Favoritos e lista", "Só a lista"];
    let now = Rc::new(std::cell::Cell::new(!m.side_panel));
    let (a, n, c) = (app.clone(), now.clone(), clock.clone());
    card.add(&choice(Some("grid"), "Formato", names[now.get() as usize], two(names, now), move |i| {
        n.set(i == 1);
        c.set_sensitive(i == 0);
        a.save("menu", "painel_favoritos", if i == 0 { "true" } else { "false" });
    }));
    let names = ["A a Z", "Categorias"];
    let now = Rc::new(std::cell::Cell::new(by_category));
    let (a, n) = (app.clone(), now.clone());
    card.add(&choice(Some("sort"), "Ordem dos aplicativos", names[now.get() as usize], two(names, now), move |i| {
        n.set(i == 1);
        a.save("menu", "ordem", if i == 1 { "categoria" } else { "alfabetica" });
    }));
    card.add(&clock);
    root.append(&card.0);

    root.append(&head("A pesquisa procura em"));
    let card = Card::new();
    card.add(&toggle(app, "grid", "Aplicativos", "", m.find_apps, "busca", "aplicativos"));
    card.add(&toggle(app, "folder", "Arquivos", "", m.find_files, "busca", "arquivos"));
    card.add(&toggle(app, "globe", "Web", "", m.find_web, "busca", "internet"));
    root.append(&card.0);

    root.append(&head("O que abre"));
    let card = Card::new();
    card.add(&pick(app, "wind", "Botão da Wind", &Opens::ALL, m.button, "menu", "botao"));
    card.add(&pick(app, "super", "Tecla Super", &Opens::ALL, m.super_key, "menu", "tecla_super"));
    root.append(&card.0);

    root.append(&head("Clima"));
    root.append(&sky(app, m.weather, m.place));
    let note = ui::label("Só busca quando o menu abre. A Wind não descobre onde você está. Dados de Open-Meteo.com.", "set-note");
    note.set_wrap(true);
    note.set_ellipsize(gtk::pango::EllipsizeMode::None);
    root.append(&note);
    root.upcast()
}

/// Chave do clima e a cidade, que a pessoa digita.
fn sky(app: &Rc<App>, on: bool, place: Option<Place>) -> gtk::Box {
    let card = Card::new();
    let entry = gtk::Entry::builder().placeholder_text("Digite e aperte Enter").css_classes(["set-entry"]).width_request(px(250)).build();
    entry.set_valign(gtk::Align::Center);
    if let Some(p) = &place {
        entry.set_text(&p.name);
    }
    entry.update_property(&[gtk::accessible::Property::Label("Cidade")]);
    let city = row(Some("pin"), "Cidade", "", Some(entry.upcast_ref()));
    city.set_visible(on);
    let results = gtk::Box::builder().orientation(gtk::Orientation::Vertical).visible(false).build();

    let (a, c, e, r) = (app.clone(), city.clone(), entry.clone(), results.clone());
    card.add(&switch_with(Some("cloud-sun"), "Mostrar ao lado do relógio", "", on, move |on| {
        a.save("clima", "mostrar", if on { "true" } else { "false" });
        c.set_visible(on);
        r.set_visible(false);
        if on && e.text().is_empty() {
            e.grab_focus();
        }
    }));
    card.0.append(&city);
    card.0.append(&results);

    let (a, r) = (app.clone(), results);
    let round = Rc::new(RefCell::new(0u32));
    entry.connect_activate(move |e| {
        let name = e.text().trim().to_string();
        if name.chars().count() < 2 {
            return;
        }
        *round.borrow_mut() += 1;
        let (mine, round, a, r, e) = (*round.borrow(), round.clone(), a.clone(), r.clone(), e.clone());
        say(&r, "Procurando…");
        glib::spawn_future_local(async move {
            // O serviço procura pelo nome da cidade, sem o estado e o país.
            let q = name.split(',').next().unwrap_or(&name).to_string();
            let found = gio::spawn_blocking(move || weather::find(&q)).await.unwrap_or_else(|_| Err("A busca falhou.".into()));
            if *round.borrow() != mine {
                return;
            }
            match found {
                Err(e) => say(&r, &e),
                Ok(all) if all.is_empty() => say(&r, "Nenhuma cidade com esse nome."),
                Ok(all) => {
                    ui::clear(&r);
                    r.set_visible(true);
                    for p in all {
                        let b = gtk::Button::builder().child(&row(None, &p.name, "", None)).css_classes(["set-choice"]).build();
                        let (a, list, e) = (a.clone(), r.clone(), e.clone());
                        b.connect_clicked(move |_| {
                            config::save("clima", "cidade", &p.name);
                            config::save("clima", "latitude", &p.lat.to_string());
                            a.save("clima", "longitude", &p.lon.to_string());
                            e.set_text(&p.name);
                            e.grab_focus();
                            let r = list.clone();
                            glib::idle_add_local_once(move || r.set_visible(false));
                        });
                        r.append(&b);
                    }
                }
            }
        });
    });
    card.0
}

fn say(list: &gtk::Box, text: &str) {
    ui::clear(list);
    let l = ui::label(text, "set-note");
    l.set_margin_bottom(px(14));
    list.append(&l);
    list.set_visible(true);
}
