//! Página Tela: resolução, taxa de atualização e escala de cada monitor.

use super::{App, Card, choice, head, page};
use crate::dialog::Dialog;
use crate::outputs::{self, Mode, Monitor, Wish};
use crate::ui;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;
use std::rc::Rc;

/// Segundos para a pessoa dizer que está enxergando.
const PATIENCE: u32 = 15;
const SCALES: [f64; 6] = [1.0, 1.25, 1.5, 1.75, 2.0, 3.0];

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    fill(root.clone(), app.clone());
    // Monitor ligado ou desligado com a página aberta.
    if let Some(d) = gtk::gdk::Display::default() {
        let (r, a) = (root.downgrade(), Rc::downgrade(app));
        d.monitors().connect_items_changed(move |_, _, _, _| {
            if let (Some(r), Some(a)) = (r.upgrade(), a.upgrade()) {
                fill(r, a);
            }
        });
    }
    root.upcast()
}

fn fill(root: gtk::Box, app: Rc<App>) {
    glib::spawn_future_local(async move {
        let found = gio::spawn_blocking(outputs::list).await.unwrap_or_else(|_| Err("falha ao ler os monitores".into()));
        ui::clear(&root);
        let all = match found {
            Ok(all) => all,
            Err(e) => {
                let n = ui::label(&format!("Não consegui ler os monitores: {e}"), "set-note");
                n.set_wrap(true);
                return root.append(&n);
            }
        };
        for m in all.into_iter().filter(|m| m.enabled) {
            root.append(&head(&m.title));
            root.append(&monitor(&root, &app, m));
        }
    });
}

fn monitor(root: &gtk::Box, app: &Rc<App>, m: Monitor) -> gtk::Box {
    let card = Card::new();
    let ask = {
        let (root, app, m) = (root.clone(), app.clone(), m.clone());
        Rc::new(move |mode: Mode, scale: f64| {
            change(root.clone(), app.clone(), m.clone(), Wish { key: m.key.clone(), mode, scale });
        })
    };
    if m.modes.is_empty() {
        let (w, h) = (m.mode.w, m.mode.h);
        let text = if w > 0 { format!("{w} × {h}") } else { "Só um modo".into() };
        card.add(&super::row(Some("monitor"), "Resolução", "", Some(ui::label(&text, "set-keys").upcast_ref())));
    } else {
        let sizes = sizes(&m.modes);
        let now = (m.mode.w, m.mode.h);
        let (list, s, m2, f) = (sizes.clone(), sizes, m.clone(), ask.clone());
        let options = move || list.iter().map(|z| (size(*z), *z == now)).collect();
        card.add(&choice(Some("monitor"), "Resolução", &size(now), options, move |i| {
            // A maior taxa que a nova resolução aceita, sem passar da atual se der.
            let rates = rates(&m2.modes, s[i]);
            let best = rates.iter().find(|r| **r <= m2.mode.refresh).or(rates.last()).copied().unwrap_or(m2.mode.refresh);
            f(Mode { w: s[i].0, h: s[i].1, refresh: best }, m2.scale);
        }));
        let rates = rates(&m.modes, now);
        let texts = hertz(&rates);
        let at = rates.iter().position(|r| *r == m.mode.refresh);
        let shown = at.map_or_else(|| hertz(&[m.mode.refresh]).remove(0), |i| texts[i].clone());
        let (m2, f) = (m.clone(), ask.clone());
        let options = move || texts.iter().enumerate().map(|(i, t)| (t.clone(), Some(i) == at)).collect();
        card.add(&choice(Some("gauge"), "Taxa de atualização", &shown, options, move |i| {
            f(Mode { refresh: rates[i], ..m2.mode }, m2.scale);
        }));
    }
    let mut scales: Vec<f64> = SCALES.into_iter().filter(|s| fits(&m, *s)).collect();
    if !scales.iter().any(|s| (s - m.scale).abs() < 0.01) {
        scales.push(m.scale);
        scales.sort_by(f64::total_cmp);
    }
    let (list, now) = (scales.clone(), m.scale);
    let options = move || list.iter().map(|s| (percent(*s), (s - now).abs() < 0.01)).collect();
    card.add(&choice(Some("scale"), "Tamanho de tudo", &percent(m.scale), options, move |i| ask(m.mode, scales[i])));
    card.0
}

/// Troca, espera a pessoa confirmar e volta sozinha se ela não responder: pode não estar vendo nada.
fn change(root: gtk::Box, app: Rc<App>, before: Monitor, wish: Wish) {
    glib::spawn_future_local(async move {
        let w = wish.clone();
        let done = gio::spawn_blocking(move || outputs::apply(&[w])).await.unwrap_or_else(|_| Err("falhou".into()));
        if let Err(e) = done {
            fill(root.clone(), app);
            let n = ui::label(&e, "set-note");
            return root.append(&n);
        }
        // Espera o compositor assentar antes de medir a tela para a pergunta.
        glib::timeout_future(std::time::Duration::from_millis(400)).await;
        if keep().await {
            outputs::remember(&wish);
        } else {
            let back = Wish { key: before.key, mode: before.mode, scale: before.scale };
            let _ = gio::spawn_blocking(move || outputs::apply(&[back])).await;
        }
        fill(root, app);
    });
}

async fn keep() -> bool {
    let (tx, rx) = async_channel::bounded(1);
    let line = |n: u32| format!("Volta como estava em {n} {}.", if n == 1 { "segundo" } else { "segundos" });
    let d = Dialog::new("wind-tela", "monitor", "Manter a tela assim?", &[line(PATIENCE)], None, "Manter");
    d.no.set_label("Voltar");
    let t = tx.clone();
    d.yes.connect_clicked(move |_| {
        let _ = t.try_send(true);
    });
    let t = tx.clone();
    d.on_cancel(move || {
        let _ = t.try_send(false);
    });
    let (left, note) = (Cell::new(PATIENCE), d.lines[0].downgrade());
    glib::timeout_add_seconds_local(1, move || {
        left.set(left.get() - 1);
        let Some(n) = note.upgrade().filter(|_| left.get() > 0) else {
            let _ = tx.try_send(false);
            return glib::ControlFlow::Break;
        };
        n.set_label(&line(left.get()));
        glib::ControlFlow::Continue
    });
    d.window.present();
    // O foco começa em Voltar: um Enter apertado sem querer não mantém uma tela ruim.
    d.no.grab_focus();
    let r = rx.recv().await.unwrap_or(false);
    d.window.destroy();
    r
}

type Size = (i32, i32);

fn sizes(modes: &[Mode]) -> Vec<Size> {
    let mut out: Vec<Size> = modes.iter().map(|m| (m.w, m.h)).collect();
    out.dedup();
    out
}

fn size(s: Size) -> String {
    format!("{} × {}", s.0, s.1)
}

/// Da maior para a menor.
fn rates(modes: &[Mode], s: Size) -> Vec<i32> {
    modes.iter().filter(|m| (m.w, m.h) == s).map(|m| m.refresh).collect()
}

/// "144 Hz", com casas decimais só quando duas ficariam iguais (60 e 59,94).
fn hertz(rates: &[i32]) -> Vec<String> {
    let round = |r: i32| (r as f64 / 1000.0).round() as i32;
    rates
        .iter()
        .map(|r| {
            let twin = rates.iter().filter(|o| round(**o) == round(*r)).count() > 1;
            if *r == 0 {
                return "Automática".into();
            }
            if twin { format!("{:.2} Hz", *r as f64 / 1000.0).replace('.', ",") } else { format!("{} Hz", round(*r)) }
        })
        .collect()
}

fn percent(s: f64) -> String {
    format!("{:.0}%", s * 100.0)
}

/// Nesta escala ainda sobra espaço para a interface?
fn fits(m: &Monitor, s: f64) -> bool {
    let (w, h) = (m.mode.w as f64 / s, m.mode.h as f64 / s);
    s == 1.0 || (w >= 1024.0 && h >= 600.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taxas_sem_repetir_texto() {
        assert_eq!(hertz(&[143_981, 60_000, 59_940]), ["144 Hz", "60,00 Hz", "59,94 Hz"]);
        assert_eq!(hertz(&[0]), ["Automática"]);
        assert_eq!(hertz(&[165_000, 60_008]), ["165 Hz", "60 Hz"]);
    }

    #[test]
    fn escalas_que_cabem() {
        let m = |w, h| {
            let mut m = Monitor::default();
            m.mode = Mode { w, h, refresh: 0 };
            m
        };
        let ok = |m: Monitor| SCALES.into_iter().filter(|s| fits(&m, *s)).collect::<Vec<_>>();
        assert_eq!(ok(m(1366, 768)), [1.0, 1.25]);
        assert_eq!(ok(m(1920, 1080)), [1.0, 1.25, 1.5, 1.75]);
        assert_eq!(ok(m(3840, 2160)), SCALES);
    }
}
