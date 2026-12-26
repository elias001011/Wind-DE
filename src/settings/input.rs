//! Página Teclado e mouse. Os atalhos ficam em `keys`.

use super::{App, Card, choice, head, keys, more, page, parts_from, pick, range, slider, switch};
use crate::config::{self, Input, Swap};
use crate::i18n::{portuguese, tr};
use crate::session;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

const GROUP: &str = "teclado e mouse";

/// Teclados mais usados por quem fala português e os que os programadores costumam escolher.
const LAYOUTS: [(&str, &str); 14] = [
    ("br", "Português (Brasil, ABNT2)"),
    ("br(nodeadkeys)", "Português (Brasil, sem teclas mortas)"),
    ("br(thinkpad)", "Português (Brasil, ThinkPad)"),
    ("pt", "Português (Portugal)"),
    ("us", "Inglês (EUA)"),
    ("us(intl)", "Inglês (EUA, internacional)"),
    ("us(altgr-intl)", "Inglês (EUA, internacional com AltGr)"),
    ("us(dvorak)", "Inglês (Dvorak)"),
    ("us(colemak)", "Inglês (Colemak)"),
    ("gb", "Inglês (Reino Unido)"),
    ("latam", "Espanhol (América Latina)"),
    ("es", "Espanhol (Espanha)"),
    ("fr", "Francês"),
    ("de", "Alemão"),
];

fn name(id: &str) -> String {
    LAYOUTS.iter().find(|l| l.0 == id).map_or_else(|| id.to_string(), |l| tr(l.1).to_string())
}

/// O computador tem touchpad? O núcleo do sistema lista os aparelhos de entrada pelo nome.
fn has_touchpad(devices: &str) -> bool {
    devices.lines().filter(|l| l.starts_with("N: Name=")).any(|l| {
        let l = l.to_lowercase();
        l.contains("touchpad") || l.contains("trackpad") || l.contains("glidepoint")
    })
}

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let touchpad = has_touchpad(&std::fs::read_to_string("/proc/bus/input/devices").unwrap_or_default());
    let (k, m, s) = (app.clone(), app.clone(), app.clone());
    let first = if app.to_keys.take() { 2 } else { 0 };
    parts_from(
        first,
        vec![
            (tr("Teclado"), Box::new(move || keyboard(&k))),
            (if touchpad { tr("Mouse e touchpad") } else { tr("Mouse") }, Box::new(move || mouse(&m, touchpad))),
            (tr("Atalhos"), Box::new(move || keys::build(&s))),
        ],
    )
    .upcast()
}

/// Linha que escolhe um teclado. `none` é o que aparece quando não há nenhum escolhido.
fn layout(
    app: &Rc<App>,
    title: &str,
    none: String,
    now: &Option<String>,
    key: &'static str,
    changed: impl Fn(bool) + 'static,
) -> gtk::Button {
    let mut ids: Vec<Option<String>> = vec![None];
    ids.extend(LAYOUTS.iter().map(|l| Some(l.0.to_string())));
    if now.is_some() && !ids.contains(now) {
        ids.push(now.clone());
    }
    let shown = move |l: &Option<String>| l.as_deref().map_or_else(|| none.clone(), name);
    let current = Rc::new(RefCell::new(now.clone()));
    let first = shown(now);
    let (list, c) = (ids.clone(), current.clone());
    let options = move || list.iter().map(|l| (shown(l), *l == *c.borrow())).collect();
    let a = app.clone();
    choice(Some("keyboard"), title, &first, options, move |n| {
        *current.borrow_mut() = ids[n].clone();
        a.save(GROUP, key, ids[n].as_deref().unwrap_or_default());
        changed(ids[n].is_some());
    })
}

fn keyboard(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let i = app.config.get().input.clone();

    root.append(&head(tr("Tipo de teclado")));
    let card = Card::new();
    let system = match session::system_layout() {
        Some(s) => tf!("O do sistema: {}", name(&s)),
        None => tr("O do sistema").into(),
    };
    card.add(&layout(app, tr("Principal"), system, &i.layout, "teclado", |_| {}));
    let swap = pick(app, "restart", tr("Para trocar entre os dois"), &Swap::ALL, i.swap, GROUP, "trocar_teclado");
    swap.set_visible(i.second.is_some());
    let s = swap.clone();
    card.add(&layout(app, tr("Segundo"), tr("Nenhum").into(), &i.second, "segundo_teclado", move |on| s.set_visible(on)));
    card.add(&swap);
    root.append(&card.0);

    root.append(&head(tr("Copiar e colar")));
    let card = Card::new();
    let d = app.config.get();
    let hint = match d.keys.shown("copiar") {
        Some(keys) => tf!("{} mostra o que você copiou. Fica só na memória, e senhas não entram.", keys),
        None => tr("Fica só na memória, e senhas não entram.").into(),
    };
    card.add(&super::toggle(app, "text", tr("Guardar o histórico"), &hint, d.clips, "copiar", "historico"));
    root.append(&card.0);

    let rate =
        range(app, "", tr("Velocidade da repetição"), i.repeat_rate, Input::RATE, 5, |v| tf!("{} por s", v), GROUP, "repeticao_velocidade");
    let delay = range(app, "", tr("Espera até repetir"), i.repeat_delay, Input::DELAY, 50, millis, GROUP, "repeticao_espera");
    let hint = tr("Segure uma tecla aqui para testar");
    let test = gtk::Entry::builder().placeholder_text(hint).css_classes(["set-entry"]).hexpand(true).valign(gtk::Align::Center).build();
    test.update_property(&[gtk::accessible::Property::Label(hint)]);
    let line = gtk::Box::builder().css_classes(["set-row"]).build();
    line.append(&test);
    root.append(&more(vec![rate.upcast(), delay.upcast(), line.upcast()]));
    root.upcast()
}

/// Milésimos em segundos: "0,6 s".
fn millis(v: i32) -> String {
    let text = format!("{:.2}", v as f64 / 1000.0);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if portuguese() { format!("{} s", text.replace('.', ",")) } else { format!("{text} s") }
}

fn mouse(app: &Rc<App>, touchpad: bool) -> gtk::Widget {
    let root = page();
    let i = app.config.get().input.clone();
    let save = |key: &'static str| {
        let app = app.clone();
        move |on: bool| app.save(GROUP, key, if on { "true" } else { "false" })
    };
    let speed = |key: &'static str| {
        let app = app.clone();
        move |v: f64| app.save(GROUP, key, &format!("{v:.2}"))
    };

    root.append(&head(tr("Mouse")));
    let card = Card::new();
    card.add(&slider(tr("Velocidade do ponteiro"), i.mouse_speed, speed("mouse_velocidade")));
    card.add(&pick(app, "", tr("Tamanho do ponteiro"), &config::POINTER, i.pointer, GROUP, "ponteiro_tamanho"));
    card.add(&switch(tr("Aceleração"), tr("Desligue para jogos de mira."), i.mouse_acceleration, save("mouse_aceleracao")));
    card.add(&switch(tr("Rolagem natural"), tr("A página segue o movimento da mão."), i.natural_mouse, save("mouse_rolagem_natural")));
    card.add(&switch(tr("Canhoto"), tr("Troca o botão esquerdo pelo direito."), i.left_handed, save("canhoto")));
    root.append(&card.0);

    if touchpad {
        root.append(&head(tr("Touchpad")));
        let card = Card::new();
        card.add(&slider(tr("Velocidade do ponteiro"), i.touchpad_speed, speed("touchpad_velocidade")));
        let percent = |v: i32| format!("{v}%");
        card.add(&range(app, "", tr("Velocidade da rolagem"), i.scroll, Input::SCROLL, 25, percent, GROUP, "touchpad_rolagem_velocidade"));
        card.add(&switch(
            tr("Rolagem natural"),
            tr("A página segue o movimento dos dedos."),
            i.natural_touchpad,
            save("touchpad_rolagem_natural"),
        ));
        card.add(&switch(tr("Tocar para clicar"), "", i.tap, save("touchpad_toque")));
        let hint = tr("Em vez de apertar o canto de baixo.");
        card.add(&switch(tr("Clicar com dois dedos é o botão direito"), hint, i.two_fingers, save("touchpad_dois_dedos")));
        root.append(&card.0);
    }

    let mut rare: Vec<gtk::Widget> = vec![
        range(app, "", tr("Tempo do clique duplo"), i.double_click, Input::DOUBLE, 50, millis, GROUP, "clique_duplo").upcast(),
        switch(tr("Colar com o botão do meio"), tr("Cola o último texto selecionado."), i.middle_paste, save("colar_botao_do_meio"))
            .upcast(),
    ];
    if touchpad {
        rare.push(switch(tr("Parar o touchpad ao digitar"), "", i.typing_guard, save("touchpad_para_ao_digitar")).upcast());
        rare.push(switch(tr("Parar o touchpad com um mouse ligado"), "", i.mouse_guard, save("touchpad_para_com_mouse")).upcast());
    }
    root.append(&more(rare));
    root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acha_o_touchpad() {
        assert!(has_touchpad("I: Bus=0018\nN: Name=\"ELAN1200:00 04F3:3090 Touchpad\"\n"));
        assert!(!has_touchpad("N: Name=\"Logitech G203\"\nP: Phys=touchpad\n"));
    }

    #[test]
    fn teclado_desconhecido_mostra_o_codigo() {
        assert_eq!(name("br"), "Português (Brasil, ABNT2)");
        assert_eq!(name("jp"), "jp");
    }
}
