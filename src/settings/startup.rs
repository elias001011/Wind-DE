//! Página Ao iniciar: tudo o que abre junto com a sessão, com uma chave para cada programa.

use super::{App, Card, head, page, switch};
use crate::i18n::tr;
use crate::ui::{self, px};
use crate::{autostart, icon::Icon};
use gtk::prelude::*;
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let all = autostart::all(&app.config);
    let (system, own): (Vec<_>, Vec<_>) = all.into_iter().partition(|p| p.system);
    if own.is_empty() && system.is_empty() {
        let empty = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["set-empty"]).spacing(px(14)).build();
        empty.append(&Icon::new("startup", px(34)));
        empty.append(&gtk::Label::new(Some(tr("Nada abre junto com a sessão."))));
        root.append(&empty);
        return root.upcast();
    }
    for (title, note, list) in [
        (tr("Seus aplicativos"), tr("Eles mesmos pediram para abrir, ou você os colocou aqui."), own),
        (tr("Do sistema"), tr("Vieram com algum pacote. A Wind não precisa deles."), system),
    ] {
        if list.is_empty() {
            continue;
        }
        root.append(&head(title));
        let card = Card::new();
        for p in list {
            let (app, icon, name, on) = (app.clone(), p.info.icon(), p.name.clone(), p.on);
            let detail = p.info.description().map(|d| d.to_string()).unwrap_or_default();
            let line = switch(&name, &detail, on, move |on| {
                autostart::set(&app.config, &p, on);
                app.reload();
            });
            line.prepend(&ui::app_image(icon.as_ref(), px(32)));
            card.add(&line);
        }
        root.append(&card.0);
        let n = ui::label(note, "set-note");
        n.set_wrap(true);
        root.append(&n);
    }
    root.upcast()
}
