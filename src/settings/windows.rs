//! Página Janelas e áreas: encaixe, espaço, áreas de trabalho e ícones no fundo.

use super::{App, Card, choice, head, more, page, pick, range, switch_with, toggle};
use crate::config::{IconSize, Windows};
use crate::i18n::tr;
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let w = app.config.get().windows;

    root.append(&head(tr("Organizar")));
    let card = Card::new();
    card.add(&toggle(app, "split", tr("Encaixar ao arrastar para o canto"), "", w.snap, "janelas", "encaixar"));
    card.add(&toggle(app, "expand", tr("Maximizar ao arrastar para cima"), "", w.maximize, "janelas", "maximizar"));
    card.add(&range(app, "gap", tr("Espaço entre janelas"), w.gap, Windows::GAP, 2, |v| format!("{v} px"), "janelas", "espaco"));
    let sides = &[(false, "false", "Direita"), (true, "true", "Esquerda")];
    card.add(&pick(app, "window", tr("Lado dos botões"), sides, w.left_buttons, "janelas", "botoes_a_esquerda"));
    card.add(&toggle(app, "contrast", tr("Sombra nas janelas"), "", app.config.get().look.shadows, "janelas", "sombra"));
    root.append(&card.0);

    root.append(&head(tr("Áreas de trabalho")));
    let card = Card::new();
    let count = Rc::new(Cell::new(w.areas));
    let (a, c) = (app.clone(), count.clone());
    let many = choice(
        Some("hash"),
        tr("Quantidade"),
        &w.areas.to_string(),
        move || Windows::AREAS.map(|n| (n.to_string(), n == count.get())).collect(),
        move |i| {
            let n = Windows::AREAS.start() + i as i32;
            c.set(n);
            a.save("areas", "quantidade", &n.to_string());
        },
    );
    many.set_visible(w.use_areas);
    let (a, m) = (app.clone(), many.clone());
    let keys = &app.config.get().keys;
    let hint = match (keys.shown("areas"), keys.is_changed("anterior") || keys.is_changed("proxima")) {
        (Some(k), false) => tf!("{} mostra todas. Super + Ctrl + setas troca de área.", k),
        (Some(k), true) => tf!("{} mostra todas.", k),
        _ => String::new(),
    };
    card.add(&switch_with(Some("layers"), tr("Usar áreas de trabalho"), &hint, w.use_areas, move |on| {
        m.set_visible(on);
        a.save("areas", "usar", if on { "true" } else { "false" });
    }));
    card.add(&many);
    root.append(&card.0);

    root.append(&head(tr("Área de trabalho")));
    let card = Card::new();
    let size = pick(app, "scale", tr("Tamanho dos ícones"), &IconSize::ALL, w.icon_size, "area_de_trabalho", "tamanho");
    size.set_visible(w.icons);
    let (a, s) = (app.clone(), size.clone());
    let hint = tr("Arquivos da pasta Área de Trabalho e a lixeira.");
    card.add(&switch_with(Some("monitor"), tr("Mostrar ícones"), hint, w.icons, move |on| {
        s.set_visible(on);
        a.save("area_de_trabalho", "icones", if on { "true" } else { "false" });
    }));
    card.add(&size);
    root.append(&card.0);

    let hint = tr("A janela embaixo do ponteiro recebe o teclado, sem clicar.");
    let follow = toggle(app, "mouse", tr("Foco segue o mouse"), hint, w.follow, "janelas", "foco_segue_o_mouse");
    root.append(&more(vec![follow.upcast()]));
    root.upcast()
}
