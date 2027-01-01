//! Página Janelas e áreas: encaixe, espaço, áreas de trabalho e ícones no fundo.

use super::{App, Card, head, more, page, pick, range, switch_with, toggle};
use crate::config::{IconSize, Windows};
use crate::i18n::tr;
use gtk::prelude::*;
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let w = app.config.get().windows;

    root.append(&head(tr("Organizar")));
    let card = Card::new();
    card.add(&toggle(app, "split", tr("Encaixar ao arrastar para o canto"), "", w.snap, "janelas", "encaixar"));
    card.add(&toggle(app, "expand", tr("Maximizar ao arrastar para cima"), "", w.maximize, "janelas", "maximizar"));
    let hint = tr("Ao soltar uma janela na borda de cima, aparece uma lingueta com os jeitos de dividir a tela.");
    card.add(&toggle(app, "layers", tr("Oferecer os layouts no alto"), hint, w.offer, "janelas", "oferecer_layouts"));
    card.add(&range(app, "gap", tr("Espaço entre janelas"), w.gap, Windows::GAP, 2, |v| format!("{v} px"), "janelas", "espaco"));
    let sides = &[(false, "false", "Direita"), (true, "true", "Esquerda")];
    card.add(&pick(app, "window", tr("Lado dos botões"), sides, w.left_buttons, "janelas", "botoes_a_esquerda"));
    card.add(&toggle(app, "contrast", tr("Sombra nas janelas"), "", app.config.get().look.shadows, "janelas", "sombra"));
    root.append(&card.0);

    root.append(&head(tr("Áreas de trabalho")));
    let card = Card::new();
    let a = app.clone();
    let keys = &app.config.get().keys;
    let hint = match (keys.shown("areas"), keys.is_changed("anterior") || keys.is_changed("proxima")) {
        (Some(k), false) => tf!("{} mostra todas. Super + Ctrl + setas troca de área.", k),
        (Some(k), true) => tf!("{} mostra todas.", k),
        _ => String::new(),
    };
    card.add(&switch_with(Some("layers"), tr("Usar áreas de trabalho"), &hint, w.use_areas, move |on| {
        a.save("areas", "usar", if on { "true" } else { "false" });
    }));
    root.append(&card.0);
    root.append(&crate::ui::note(tr("Começa com uma. Ao usar a última, aparece outra vazia depois dela, e a que ficar vazia some.")));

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
