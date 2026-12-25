//! Página Teclado e mouse, com a lista de atalhos.

use super::{App, Card, choice, head, page, slider, switch};
use crate::i18n::tr;
use crate::session;
use crate::ui;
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

const SHORTCUTS: [(&str, &str); 28] = [
    ("Super", "Menu iniciar"),
    ("Super + 1 a 9", "Aplicativo daquele lugar da dock"),
    ("Super + T", "Dock pelo teclado"),
    ("Super + B", "Ilha e bandeja pelo teclado"),
    ("Super + A", "Painel do sistema"),
    ("Super + N", "Notificações"),
    ("Super + I", "Configurações"),
    ("Super + L", "Bloquear a tela"),
    ("Super + E", "Arquivos"),
    ("Alt + Tab", "Trocar de janela"),
    ("Super + setas", "Encaixar, maximizar e restaurar"),
    ("Super + Tab", "Áreas de trabalho"),
    ("Ctrl + Super + setas", "Trocar de área"),
    ("Super + Shift + setas", "Levar a janela para outra área"),
    ("Super + D", "Mostrar a área de trabalho"),
    ("Super + V", "Histórico do copiar e colar"),
    ("Super + F", "Tela cheia"),
    ("Super + (+), (-) e 0", "Lupa"),
    ("Super + M", "Mouse pelo teclado"),
    ("Super + Alt + S", "Leitor de tela"),
    ("Super + Shift + S", "Capturar uma área"),
    ("Ctrl + Shift + Esc", "Monitor do sistema"),
    ("Super + Q ou Alt + F4", "Fechar a janela"),
    ("Print", "Capturar a tela"),
    ("Shift + Print", "Capturar uma área"),
    ("Tecla de menu", "Opções do item em foco"),
    ("Tab e setas", "Andar pelos itens"),
    ("Esc", "Fechar ou voltar"),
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

    root.append(&head(tr("Teclado")));
    let card = Card::new();
    let system = session::system_layout();
    let mut ids: Vec<Option<String>> = vec![None];
    ids.extend(LAYOUTS.iter().map(|l| Some(l.0.to_string())));
    if i.layout.is_some() && !ids.contains(&i.layout) {
        ids.push(i.layout.clone());
    }
    let shown = move |l: &Option<String>| match (l, &system) {
        (Some(l), _) => name(l),
        (None, Some(s)) => tf!("O do sistema: {}", name(s)),
        (None, None) => tr("O do sistema").into(),
    };
    let current = Rc::new(RefCell::new(i.layout.clone()));
    let first = shown(&i.layout);
    let (list, c) = (ids.clone(), current.clone());
    let options = move || list.iter().map(|l| (shown(l), *l == *c.borrow())).collect();
    let a = app.clone();
    let layout = choice(Some("keyboard"), tr("Tipo de teclado"), &first, options, move |n| {
        *current.borrow_mut() = ids[n].clone();
        a.save(GROUP, "teclado", ids[n].as_deref().unwrap_or_default());
    });
    card.add(&layout);
    root.append(&card.0);

    root.append(&head(tr("Mouse")));
    let card = Card::new();
    card.add(&slider(tr("Velocidade do ponteiro"), i.mouse_speed, speed("mouse_velocidade")));
    card.add(&switch(tr("Aceleração"), tr("Desligue para jogos de mira."), i.mouse_acceleration, save("mouse_aceleracao")));
    card.add(&switch(tr("Rolagem natural"), tr("A página segue o movimento da mão."), i.natural_mouse, save("mouse_rolagem_natural")));
    card.add(&switch(tr("Canhoto"), tr("Troca o botão esquerdo pelo direito."), i.left_handed, save("canhoto")));
    root.append(&card.0);

    if has_touchpad(&std::fs::read_to_string("/proc/bus/input/devices").unwrap_or_default()) {
        root.append(&head(tr("Touchpad")));
        let card = Card::new();
        card.add(&slider(tr("Velocidade do ponteiro"), i.touchpad_speed, speed("touchpad_velocidade")));
        card.add(&switch(tr("Tocar para clicar"), "", i.tap, save("touchpad_toque")));
        card.add(&switch(
            tr("Rolagem natural"),
            tr("A página segue o movimento dos dedos."),
            i.natural_touchpad,
            save("touchpad_rolagem_natural"),
        ));
        root.append(&card.0);
    }

    root.append(&head(tr("Copiar e colar")));
    let card = Card::new();
    let hint = tr("Super + V mostra o que você copiou. Fica só na memória, e senhas não entram.");
    let clips = app.config.get().clips;
    card.add(&super::toggle(app, "text", tr("Guardar o histórico"), hint, clips, "copiar", "historico"));
    root.append(&card.0);

    root.append(&head(tr("Atalhos")));
    let card = Card::new();
    for (keys, what) in SHORTCUTS {
        card.add(&super::row(None, tr(what), "", Some(ui::label(tr(keys), "set-keys").upcast_ref())));
    }
    card.0.add_css_class("set-tight");
    root.append(&card.0);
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
