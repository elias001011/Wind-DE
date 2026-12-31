//! Página Menu iniciar: o que aparece, onde a busca procura, o clima e o que abre o menu.

use super::{App, Card, choice, head, page, pick, row, toggle};
use crate::config::{self, Opens};
use crate::i18n::tr;
use crate::ui::{self, px};
use crate::weather::{self, Source, Style};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let (m, by_category) = (app.config.get().menu.clone(), app.config.get().by_category);

    root.append(&head(tr("O que mostrar")));
    let card = Card::new();
    let two = |names: [&'static str; 2], now: Rc<std::cell::Cell<bool>>| {
        move || names.iter().enumerate().map(|(i, n)| (n.to_string(), now.get() == (i == 1))).collect()
    };
    card.add(&toggle(
        app,
        "star",
        tr("Favoritos"),
        tr("Sem eles, a lista de aplicativos ocupa o lugar."),
        m.show_favorites,
        "menu",
        "mostrar_favoritos",
    ));
    card.add(&toggle(app, "clock", tr("Relógio e data"), "", m.clock, "menu", "relogio"));
    let names = [tr("A a Z"), tr("Categorias")];
    let now = Rc::new(std::cell::Cell::new(by_category));
    let (a, n) = (app.clone(), now.clone());
    card.add(&choice(Some("sort"), tr("Ordem dos aplicativos"), names[now.get() as usize], two(names, now), move |i| {
        n.set(i == 1);
        a.save("menu", "ordem", if i == 1 { "categoria" } else { "alfabetica" });
    }));
    root.append(&card.0);

    root.append(&head(tr("Clima")));
    root.append(&sky(app, &m));
    root.append(&ui::note(tr("Só busca quando você abre o menu, e guarda a resposta por meia hora. A Wind não descobre onde você está.")));

    root.append(&head(tr("A pesquisa procura em")));
    let card = Card::new();
    card.add(&toggle(app, "grid", tr("Aplicativos"), "", m.find_apps, "busca", "aplicativos"));
    card.add(&toggle(app, "settings", tr("Configurações"), "", m.find_settings, "busca", "configuracoes"));
    card.add(&toggle(app, "folder", tr("Arquivos"), "", m.find_files, "busca", "arquivos"));
    card.add(&toggle(app, "globe", tr("Web"), "", m.find_web, "busca", "internet"));
    root.append(&card.0);

    root.append(&head(tr("O que abre")));
    let card = Card::new();
    card.add(&pick(app, "wind", tr("Botão da Wind"), &Opens::ALL, m.button, "menu", "botao"));
    card.add(&pick(app, "super", tr("Tecla Super"), &Opens::ALL, m.super_key, "menu", "tecla_super"));
    root.append(&card.0);
    root.upcast()
}

/// O estilo do clima, a cidade, que a pessoa digita, e o que ele mostra.
fn sky(app: &Rc<App>, m: &config::Menu) -> gtk::Box {
    let (on, place, source) = (m.sky != Style::Off, m.place.clone(), m.source);
    let card = Card::new();
    let entry =
        gtk::Entry::builder().placeholder_text(tr("Digite e aperte Enter")).css_classes(["set-entry"]).width_request(px(250)).build();
    entry.set_valign(gtk::Align::Center);
    if let Some(p) = &place {
        entry.set_text(&p.name);
    }
    entry.update_property(&[gtk::accessible::Property::Label(tr("Cidade"))]);
    let city = row(Some("pin"), tr("Cidade"), "", Some(entry.upcast_ref()));
    city.set_visible(on);
    let results = gtk::Box::builder().orientation(gtk::Orientation::Vertical).visible(false).build();

    let key = key_row();
    key.set_visible(on && source.needs_key());
    let current = Rc::new(Cell::new(source));
    let name = Source::ALL.iter().find(|s| s.0 == source).map_or("", |s| tr(s.2));
    let (a, k, c) = (app.clone(), key.clone(), current.clone());
    let options = move || Source::ALL.iter().map(|s| (tr(s.2).to_string(), s.0 == c.get())).collect();
    let c = current.clone();
    let from = choice(Some("cloud"), tr("Fonte dos dados"), name, options, move |i| {
        c.set(Source::ALL[i].0);
        a.save("clima", "fonte", Source::ALL[i].1);
        k.set_visible(Source::ALL[i].0.needs_key());
    });
    from.set_visible(on);

    let shown = [
        toggle(app, "pin", tr("Mostrar a cidade"), "", m.sky_city, "clima", "mostrar_cidade"),
        toggle(app, "thermometer", tr("Mostrar a máxima e a mínima"), "", m.sky_range, "clima", "mostrar_maxima_minima"),
    ];
    for s in &shown {
        s.set_visible(on);
    }

    let (a, e, r) = (app.clone(), entry.clone(), results.clone());
    let (c, f, k, all) = (city.clone(), from.clone(), key.clone(), shown.clone());
    let style = Rc::new(Cell::new(m.sky));
    let name = Style::ALL.iter().find(|s| s.0 == m.sky).map_or("", |s| tr(s.2));
    let s = style.clone();
    let options = move || Style::ALL.iter().map(|o| (tr(o.2).to_string(), o.0 == s.get())).collect();
    card.add(&choice(Some("cloud-sun"), tr("Mostrar no menu"), name, options, move |i| {
        style.set(Style::ALL[i].0);
        let on = style.get() != Style::Off;
        a.save("clima", "estilo", Style::ALL[i].1);
        c.set_visible(on);
        f.set_visible(on);
        all.iter().for_each(|s| s.set_visible(on));
        k.set_visible(on && current.get().needs_key());
        r.set_visible(false);
        if on && e.text().is_empty() {
            e.grab_focus();
        }
    }));
    card.add(&city);
    card.0.append(&results);
    for s in &shown {
        card.add(s);
    }
    card.add(&from);
    card.add(&key);

    let (a, r) = (app.clone(), results);
    let round = Rc::new(RefCell::new(0u32));
    entry.connect_activate(move |e| {
        let name = e.text().trim().to_string();
        if name.chars().count() < 2 {
            return;
        }
        *round.borrow_mut() += 1;
        let (mine, round, a, r, e) = (*round.borrow(), round.clone(), a.clone(), r.clone(), e.clone());
        say(&r, tr("Procurando…"));
        glib::spawn_future_local(async move {
            // O serviço procura pelo nome da cidade, sem o estado e o país.
            let q = name.split(',').next().unwrap_or(&name).to_string();
            let found = gio::spawn_blocking(move || weather::find(&q)).await.unwrap_or_else(|_| Err(tr("A busca falhou.").into()));
            if *round.borrow() != mine {
                return;
            }
            match found {
                Err(e) => say(&r, &e),
                Ok(all) if all.is_empty() => say(&r, tr("Nenhuma cidade com esse nome.")),
                Ok(all) => {
                    ui::clear(&r);
                    r.set_visible(true);
                    for p in all {
                        let b = gtk::Button::builder().child(&row(None, &p.name, "", None)).css_classes(["set-choice"]).build();
                        let (a, list, e) = (a.clone(), r.clone(), e.clone());
                        b.connect_clicked(move |_| {
                            if !a.edit_local("menu", |file| {
                                file.set_string("clima", "cidade", &p.name);
                                file.set_string("clima", "latitude", &p.lat.to_string());
                                file.set_string("clima", "longitude", &p.lon.to_string());
                            }) {
                                return;
                            }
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

/// Campo da chave do OpenWeather. O que se digita vai direto para o chaveiro e nunca volta para a tela.
fn key_row() -> gtk::Box {
    let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    let entry = gtk::PasswordEntry::builder()
        .placeholder_text(tr("Cole a chave e aperte Enter"))
        .css_classes(["set-entry"])
        .width_request(px(250))
        .build();
    entry.set_valign(gtk::Align::Center);
    entry.update_property(&[gtk::accessible::Property::Label(tr("Chave do OpenWeather"))]);
    let clear = ui::icon_button("trash", px(18), tr("Apagar a chave guardada"), "round");
    clear.set_visible(false);
    let end = gtk::Box::builder().spacing(px(6)).build();
    end.append(&entry);
    end.append(&clear);
    let line = row(Some("lock"), tr("Chave do OpenWeather"), tr("Fica no chaveiro, com as senhas."), Some(end.upcast_ref()));
    col.append(&line);

    let have = {
        let (entry, clear) = (entry.downgrade(), clear.downgrade());
        Rc::new(move |yes: bool| {
            if let (Some(e), Some(c)) = (entry.upgrade(), clear.upgrade()) {
                e.set_placeholder_text(Some(if yes { tr("Chave guardada") } else { tr("Cole a chave e aperte Enter") }));
                c.set_visible(yes);
            }
        })
    };
    // Só pergunta ao chaveiro quando a linha aparece.
    let h = have.clone();
    col.connect_map(move |_| {
        let h = h.clone();
        glib::spawn_future_local(async move { h(gio::spawn_blocking(weather::has_key).await.unwrap_or(false)) });
    });
    let (h, l) = (have.clone(), line.clone());
    entry.connect_activate(move |e| {
        let key = e.text().to_string();
        e.set_text("");
        if key.trim().is_empty() {
            return;
        }
        let (h, l, e) = (h.clone(), l.clone(), e.clone());
        e.set_sensitive(false);
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || weather::save_key(&key)).await.unwrap_or_else(|_| Err(tr("Não deu certo.").into()));
            e.set_sensitive(true);
            match r {
                Ok(()) => {
                    super::say(&l, tr("Guardada. Abra o menu iniciar para ver o tempo."));
                    h(true);
                }
                Err(why) => super::say(&l, &why),
            }
        });
    });
    clear.connect_clicked(move |_| {
        let (h, l) = (have.clone(), line.clone());
        glib::spawn_future_local(async move {
            match gio::spawn_blocking(weather::remove_key).await.unwrap_or_else(|_| Err(tr("Não deu certo.").into())) {
                Ok(()) => {
                    super::say(&l, tr("Chave apagada."));
                    h(false);
                }
                Err(why) => super::say(&l, &why),
            }
        });
    });
    col
}

fn say(list: &gtk::Box, text: &str) {
    ui::clear(list);
    let l = ui::label(text, "set-note");
    l.set_margin_bottom(px(14));
    list.append(&l);
    list.set_visible(true);
}
