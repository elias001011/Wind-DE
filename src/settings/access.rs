//! Página Acessibilidade.

use super::{App, Card, head, page, switch_with};
use gtk::prelude::*;
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    root.append(&head("Enxergar"));
    let card = Card::new();
    let a = app.clone();
    let hint = "Super com + aproxima, com - afasta e com 0 fecha.";
    card.add(&switch_with(Some("search"), "Lupa", hint, app.config.get().magnifier, move |on| {
        a.save("acessibilidade", "lupa", if on { "true" } else { "false" });
    }));
    root.append(&card.0);
    root.upcast()
}
