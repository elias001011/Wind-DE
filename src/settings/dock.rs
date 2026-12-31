//! Página Dock: estilo, lugar, tamanho e quando aparece.

use super::{App, Card, card_choice, head, look, page, pick, range, toggle};
use crate::config::{Bar, Side};
use crate::i18n::tr;
use crate::ui::px;
use gtk::prelude::*;
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let bar = app.config.get().bar;

    root.append(&head(tr("Estilo")));
    let styles = gtk::Box::builder().spacing(px(14)).homogeneous(true).build();
    let loose = card_choice(tr("Flutuante"), &look::wallpaper(app, 200, 76), &mock(false, false));
    let full = card_choice(tr("Largura toda"), &look::wallpaper(app, 200, 76), &mock(true, false));
    let floating = card_choice(tr("Largura toda flutuante"), &look::wallpaper(app, 200, 76), &mock(true, true));
    full.set_group(Some(&loose));
    floating.set_group(Some(&loose));
    if bar.floating_full {
        floating.set_active(true);
    } else if bar.full {
        full.set_active(true);
    } else {
        loose.set_active(true);
    }
    for (button, id) in [(&loose, "flutuante"), (&full, "largura"), (&floating, "largura_flutuante")] {
        styles.append(button);
        let a = app.clone();
        button.connect_toggled(move |b| {
            if b.is_active() {
                a.save("dock", "estilo", id);
            }
        });
    }
    root.append(&styles);

    root.append(&head(tr("Tamanho e lugar")));
    let card = Card::new();
    card.add(&pick(app, "dock", tr("Posição"), &Side::ALL, bar.side, "dock", "posicao"));
    card.add(&range(app, "scale", tr("Tamanho"), bar.size, Bar::SIZES, 4, |v| v.to_string(), "dock", "tamanho"));
    card.add(&range(app, "layers", tr("Transparência"), bar.clear, Bar::CLEAR, 5, |v| format!("{v}%"), "dock", "transparencia"));
    root.append(&card.0);

    root.append(&head(tr("Comportamento")));
    let card = Card::new();
    card.add(&toggle(
        app,
        "hide",
        tr("Ocultar sozinha"),
        tr("Some quando uma janela chega nela e volta com o mouse na borda da tela."),
        bar.hide,
        "dock",
        "ocultar",
    ));
    card.add(&toggle(app, "wind", tr("Mostrar o botão da Wind"), "", bar.start, "dock", "botao_wind"));
    if app.config.get().windows.use_areas {
        let hint = tr("Abre todas as áreas e as janelas de cada uma.");
        card.add(&toggle(app, "layers", tr("Botão das áreas de trabalho"), hint, bar.areas, "dock", "botao_areas"));
    }
    let always = app.config.get().open_always;
    card.add(&toggle(
        app,
        "play",
        tr("Abrir com animação ao entrar"),
        tr("A dock e a ilha aparecem juntas, depois de um instante."),
        always,
        "dock",
        "abrir_sempre",
    ));
    root.append(&card.0);
    root.upcast()
}

/// Desenho das barras no lugar delas.
fn mock(full: bool, floating: bool) -> gtk::Box {
    let line = gtk::CenterBox::new();
    line.set_hexpand(true);
    let bar = |class: &str| gtk::Box::builder().css_classes(["mock-dock-bar", class]).valign(gtk::Align::End).build();
    if full {
        let b = bar(if floating { "floating-full" } else { "full" });
        b.set_hexpand(true);
        line.set_center_widget(Some(&b));
    } else {
        line.set_center_widget(Some(&bar("dock")));
        line.set_end_widget(Some(&bar("island")));
    }
    let out = gtk::Box::builder().valign(gtk::Align::End).css_classes([if full && !floating { "mock-full" } else { "mock-loose" }]).build();
    out.append(&line);
    out
}
