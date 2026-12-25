//! Página Acessibilidade.

use super::{App, Card, extra, head, page, switch_with, toggle};
use crate::i18n::tr;
use crate::support;
use gtk::prelude::*;
use std::rc::Rc;

/// Uma frase que fala do atalho de uma função, ou `plain` se ela estiver sem nenhum.
fn with_key(app: &App, id: &str, text: impl Fn(String) -> String, plain: &str) -> String {
    app.config.get().keys.shown(id).map_or_else(|| plain.to_string(), text)
}

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let (look, d) = (app.config.get().look.clone(), app.config.get());
    root.append(&head(tr("Enxergar")));
    let card = Card::new();
    let a = app.clone();
    let hint = tr("Super com + aproxima, com - afasta e com 0 fecha.");
    card.add(&switch_with(Some("search"), tr("Lupa"), hint, d.magnifier, move |on| {
        a.save("acessibilidade", "lupa", if on { "true" } else { "false" });
    }));
    let hint = tr("Textos e linhas mais fortes, também nos aplicativos.");
    card.add(&toggle(app, "contrast", tr("Alto contraste"), hint, look.contrast, "acessibilidade", "contraste"));
    card.add(&toggle(app, "pause", tr("Reduzir animações"), "", look.still, "acessibilidade", "sem_animacoes"));
    root.append(&card.0);

    root.append(&head(tr("Ouvir")));
    let card = Card::new();
    card.add(&extra(
        app,
        "volume",
        tr("Leitor de tela"),
        &with_key(
            app,
            "leitor",
            |k| tf!("Lê em voz alta o que está em foco. {} liga e desliga.", k),
            tr("Lê em voz alta o que está em foco."),
        ),
        d.reader,
        support::READER,
        "leitor",
        "acessibilidade",
        "leitor",
        |_| {},
    ));
    root.append(&card.0);

    root.append(&head(tr("Digitar e apontar")));
    let card = Card::new();
    card.add(&extra(
        app,
        "keyboard",
        tr("Teclado na tela"),
        tr("O botão ao lado do sino mostra e esconde. Na tela de bloqueio ele ainda não aparece."),
        d.touch_keys,
        support::KEYBOARD,
        "teclado",
        "acessibilidade",
        "teclado_na_tela",
        |_| {},
    ));
    let plain = tr("As setas movem o ponteiro e o espaço clica.");
    let hint = with_key(app, "mouse", |k| tf!("{} liga o modo em que as setas movem o ponteiro e o espaço clica.", k), plain);
    card.add(&toggle(app, "mouse", tr("Mouse pelo teclado"), &hint, d.mouse_keys, "acessibilidade", "mouse_pelo_teclado"));
    root.append(&card.0);
    root.upcast()
}
