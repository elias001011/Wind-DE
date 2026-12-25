//! Página Acessibilidade.

use super::{App, Card, head, page, switch_with};
use crate::i18n::tr;
use gtk::prelude::*;
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    root.append(&head(tr("Enxergar")));
    let card = Card::new();
    let a = app.clone();
    let hint = tr("Super com + aproxima, com - afasta e com 0 fecha.");
    card.add(&switch_with(Some("search"), tr("Lupa"), hint, app.config.get().magnifier, move |on| {
        a.save("acessibilidade", "lupa", if on { "true" } else { "false" });
    }));
    root.append(&card.0);
    root.upcast()
}
