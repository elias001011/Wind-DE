//! Página Tela: cada monitor (resolução, taxa, tamanho, giro e lugar) e a luz noturna.

use super::{App, Card, choice, choice_with, head, page};
use crate::capture::usual_folder;
use crate::config::Night;
use crate::dialog::Dialog;
use crate::i18n::tr;
use crate::outputs::{self, Mode, Monitor, Turn, Wish};
use crate::ui::{self, px};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

/// Segundos para a pessoa dizer que está enxergando.
const PATIENCE: u32 = 15;
const SCALES: [f64; 6] = [1.0, 1.25, 1.5, 1.75, 2.0, 3.0];

thread_local! {
    // Uma transação por vez, inclusive no intervalo antes da pergunta.
    static CHANGING: Cell<bool> = const { Cell::new(false) };
    // Uma leitura cujo resultado chegou atrasado não remonta uma página mais nova.
    static FILL_ROUND: Cell<u64> = const { Cell::new(0) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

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
    // O fim da transação lê os monitores de novo, mesmo se houve hotplug no meio.
    if CHANGING.get() {
        return;
    }
    let round = FILL_ROUND.get().wrapping_add(1);
    FILL_ROUND.set(round);
    root.set_sensitive(false);
    glib::spawn_future_local(async move {
        let found = gio::spawn_blocking(outputs::list).await.unwrap_or_else(|_| Err(tr("falha ao ler os monitores").into()));
        if CHANGING.get() || FILL_ROUND.get() != round {
            return;
        }
        ui::clear(&root);
        // Não apaga o erro ao montar de novo a lista de telas.
        LAST_ERROR.with_borrow(|error| {
            if let Some(error) = error {
                let note = ui::label(error, "set-note");
                note.add_css_class("set-warn");
                note.set_wrap(true);
                note.set_ellipsize(gtk::pango::EllipsizeMode::None);
                root.append(&note);
            }
        });
        match found {
            Ok(all) => {
                let all = Rc::new(all);
                if all.len() > 1 {
                    root.append(&head(tr("Monitores")));
                    root.append(&arrangement(&root, &app, &all));
                }
                for (i, m) in all.iter().enumerate() {
                    root.append(&head(&if all.len() > 1 { format!("{}. {}", i + 1, m.title) } else { m.title.clone() }));
                    root.append(&monitor(&root, &app, &all, m));
                }
            }
            Err(e) => {
                let n = ui::label(&tf!("Não consegui ler os monitores: {}", e), "set-note");
                n.set_wrap(true);
                root.append(&n);
            }
        }
        root.append(&head(tr("Luz noturna")));
        root.append(&night(&app));
        root.append(&head(tr("Captura de tela")));
        let place = gtk::Box::builder().build();
        shots(&place, &app);
        root.append(&place);
        root.set_sensitive(true);
    });
}

/// Desenho dos monitores lado a lado e a escolha do principal.
fn arrangement(root: &gtk::Box, app: &Rc<App>, all: &Rc<Vec<Monitor>>) -> gtk::Box {
    let card = Card::new();
    let line = gtk::Box::builder().spacing(px(8)).halign(gtk::Align::Center).css_classes(["set-monitors"]).build();
    let k = px(150) as f64 / all.iter().map(|m| m.mode.w.max(m.mode.h)).max().unwrap_or(1).max(1) as f64;
    for (i, m) in all.iter().enumerate() {
        let (mut w, mut h) = (m.mode.w as f64 * k, m.mode.h as f64 * k);
        if matches!(m.turn, Turn::Left | Turn::Right) {
            (w, h) = (h, w);
        }
        let b = gtk::CenterBox::builder().css_classes(["set-screen"]).valign(gtk::Align::End).build();
        b.set_size_request((w as i32).max(px(40)), (h as i32).max(px(30)));
        b.set_center_widget(Some(&ui::label(&(i + 1).to_string(), "set-screen-number")));
        b.set_opacity(if m.enabled { 1.0 } else { 0.4 });
        line.append(&b);
    }
    card.add(&line);
    let names: Vec<(String, String)> = all.iter().filter(|m| m.enabled).map(|m| (m.name.clone(), m.title.clone())).collect();
    let now = app.config.get().main_monitor.clone();
    let shown = names.iter().find(|n| n.0 == now).or(names.first()).map(|n| n.1.clone()).unwrap_or_default();
    let (list, s) = (names.clone(), shown.clone());
    let (a, r) = (app.clone(), root.clone());
    let options = move || list.iter().map(|n| (n.1.clone(), n.1 == s)).collect();
    card.add(&choice(Some("dock"), tr("Dock e ilha neste monitor"), &shown, options, move |i| {
        a.save("monitores", "principal", &names[i].0);
        fill(r.clone(), a.clone());
    }));
    card.0
}

fn monitor(root: &gtk::Box, app: &Rc<App>, all: &Rc<Vec<Monitor>>, m: &Monitor) -> gtk::Box {
    let card = Card::new();
    let ask = {
        let (root, app, all, m) = (root.clone(), app.clone(), all.clone(), m.clone());
        Rc::new(move |change_it: &dyn Fn(&mut Wish)| {
            let mut w = m.wish();
            change_it(&mut w);
            change(root.clone(), app.clone(), all.clone(), vec![w], None);
        })
    };
    if all.len() > 1 {
        let on = all.iter().filter(|m| m.enabled).count();
        let f = ask.clone();
        let line = super::switch_with(Some("monitor"), tr("Usar este monitor"), "", m.enabled, move |on| f(&move |w| w.on = on));
        // O último ligado não pode ser desligado.
        line.set_sensitive(!m.enabled || on > 1);
        card.add(&line);
        if !m.enabled {
            return card.0;
        }
        let at = all.iter().position(|o| o.key == m.key).unwrap_or(0);
        let place = |i: usize| tf!("{}º da esquerda para a direita", i + 1);
        let (root, app, all2, count) = (root.clone(), app.clone(), all.clone(), all.len());
        card.add(&choice(
            Some("split"),
            tr("Lugar na mesa"),
            &place(at),
            move || (0..count).map(|i| (place(i), i == at)).collect(),
            move |i| {
                let mut order: Vec<String> = all2.iter().map(|m| m.key.clone()).collect();
                let k = order.remove(at);
                order.insert(i, k);
                change(root.clone(), app.clone(), all2.clone(), Vec::new(), Some(order));
            },
        ));
    }
    if m.modes.is_empty() {
        let (w, h) = (m.mode.w, m.mode.h);
        let text = if w > 0 { format!("{w} × {h}") } else { tr("Só um modo").into() };
        card.add(&super::row(Some("monitor"), tr("Resolução"), "", Some(ui::label(&text, "set-keys").upcast_ref())));
    } else {
        let sizes = sizes(&m.modes);
        let now = (m.mode.w, m.mode.h);
        let (list, s, m2, f) = (sizes.clone(), sizes, m.clone(), ask.clone());
        let options = move || list.iter().map(|z| (size(*z), *z == now)).collect();
        card.add(&choice(Some("monitor"), tr("Resolução"), &size(now), options, move |i| {
            // A maior taxa que a nova resolução aceita, sem passar da atual se der.
            let rates = rates(&m2.modes, s[i]);
            let best = rates.iter().find(|r| **r <= m2.mode.refresh).or(rates.last()).copied().unwrap_or(m2.mode.refresh);
            f(&|w| w.mode = Mode { w: s[i].0, h: s[i].1, refresh: best });
        }));
        let rates = rates(&m.modes, now);
        let texts = hertz(&rates);
        let at = rates.iter().position(|r| *r == m.mode.refresh);
        let shown = at.map_or_else(|| hertz(&[m.mode.refresh]).remove(0), |i| texts[i].clone());
        let f = ask.clone();
        let options = move || texts.iter().enumerate().map(|(i, t)| (t.clone(), Some(i) == at)).collect();
        card.add(&choice(Some("gauge"), tr("Taxa de atualização"), &shown, options, move |i| f(&|w| w.mode.refresh = rates[i])));
    }
    let mut scales: Vec<f64> = SCALES.into_iter().filter(|s| fits(m, *s)).collect();
    if !scales.iter().any(|s| (s - m.scale).abs() < 0.01) {
        scales.push(m.scale);
        scales.sort_by(f64::total_cmp);
    }
    let (list, now, f) = (scales.clone(), m.scale, ask.clone());
    let options = move || list.iter().map(|s| (percent(*s), (s - now).abs() < 0.01)).collect();
    card.add(&choice(Some("scale"), tr("Tamanho de tudo"), &percent(m.scale), options, move |i| f(&|w| w.scale = scales[i])));
    let now = m.turn;
    let shown = Turn::ALL.iter().find(|t| t.0 == now).map_or("", |t| tr(t.2));
    let options = move || Turn::ALL.iter().map(|t| (tr(t.2).to_string(), t.0 == now)).collect();
    card.add(&choice(Some("restart"), tr("Rotação"), shown, options, move |i| ask(&|w| w.turn = Turn::ALL[i].0)));
    card.0
}

/// Troca, espera a pessoa confirmar e volta sozinha se ela não responder: pode não estar vendo nada.
fn change(root: gtk::Box, app: Rc<App>, before: Rc<Vec<Monitor>>, wishes: Vec<Wish>, order: Option<Vec<String>>) {
    if CHANGING.replace(true) {
        return;
    }
    LAST_ERROR.replace(None);
    root.set_sensitive(false);
    // Mesmo se a pessoa fechar as Configurações durante a troca, não saia do
    // processo antes de confirmar ou devolver a configuração anterior.
    let hold = app.window.application().map(|application| application.hold());
    glib::spawn_future_local(async move {
        let old: Vec<String> = before.iter().map(|m| m.key.clone()).collect();
        let (w, o) = (wishes.clone(), order.clone().unwrap_or_else(|| old.clone()));
        let done = gio::spawn_blocking(move || outputs::apply(&w, &o)).await.unwrap_or_else(|_| Err(tr("O monitor não aceitou.").into()));
        let error = if let Err(e) = done {
            Some(tf!("Não consegui mudar a tela: {}", e))
        } else {
            // Espera o compositor assentar antes de medir a tela para a pergunta.
            glib::timeout_future(std::time::Duration::from_millis(400)).await;
            if keep().await {
                wishes.iter().for_each(outputs::remember);
                if let Some(o) = &order {
                    outputs::remember_order(o);
                }
                None
            } else {
                let back: Vec<Wish> = before.iter().map(Monitor::wish).collect();
                let rolled_back = gio::spawn_blocking(move || outputs::apply(&back, &old))
                    .await
                    .unwrap_or_else(|_| Err(tr("O monitor não aceitou.").into()));
                rolled_back.err().map(|e| tf!("Não consegui restaurar a tela anterior: {}", e))
            }
        };
        if let Some(e) = &error {
            eprintln!("wind-shell: {e}");
        }
        LAST_ERROR.replace(error);
        CHANGING.set(false);
        fill(root, app);
        drop(hold);
    });
}

/// Luz noturna: o programa que muda a cor é baixado na primeira vez.
/// O que a tecla Print faz e para onde vai a foto. Monta de novo quando a pasta muda.
fn shots(root: &gtk::Box, app: &Rc<App>) {
    ui::clear(root);
    let card = Card::new();
    let d = app.config.get();
    let now = Rc::new(Cell::new(d.keys.print_shoots()));
    let second = ["tela", "agora"].iter().any(|id| d.keys.of(id).contains(&"C-Print"));
    let does = [(false, tr("Abre a barra de captura")), (true, tr("Tira a foto na hora"))];
    let value = does.iter().find(|(v, _)| Some(*v) == now.get()).map_or(tr("Escolhida em Atalhos"), |(_, t)| t);
    let (n, a) = (now.clone(), app.clone());
    card.add(&choice_with(
        Some("keyboard"),
        tr("Tecla Print"),
        if second { tr("A outra opção fica em Ctrl + Print.") } else { "" },
        value,
        move || does.iter().map(|(v, t)| (t.to_string(), Some(*v) == n.get())).collect(),
        move |i| {
            if a.edit_local("tela", |file| {
                let plan = crate::keys::Keys::read(file).print_plan(does[i].0);
                for (group, key, value) in plan {
                    match value {
                        Some(v) => file.set_string(&group, key, v),
                        None => {
                            let _ = file.remove_key(&group, key);
                        }
                    }
                }
            }) {
                now.set(Some(does[i].0));
            }
        },
    ));

    let usual = usual_folder(glib::UserDirectory::Pictures, tr("Capturas de tela"));
    let folder = d.shots.folder.clone().filter(|f| *f != usual);
    let full = folder.as_ref().unwrap_or(&usual).display().to_string();
    let title = |p: &Path| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned();
    let mut names = vec![title(&usual)];
    names.extend(folder.as_deref().map(title));
    let shown = names.last().cloned().unwrap_or_default();
    let (custom, other) = (folder.is_some(), names.len());
    names.push(tr("Escolher outra").into());
    let (r, a) = (root.downgrade(), app.clone());
    let place = choice(
        Some("folder"),
        tr("Pasta das fotos"),
        &shown,
        move || names.iter().enumerate().map(|(i, t)| (t.clone(), i == usize::from(custom))).collect(),
        move |i| {
            if i == 0 {
                a.save("captura", "pasta", "");
            }
            let (r, a, start) = (r.clone(), a.clone(), folder.clone().unwrap_or_else(|| usual.clone()));
            glib::spawn_future_local(async move {
                if i == other
                    && let Some(new) = other_folder(&a, &start).await
                {
                    a.save("captura", "pasta", &new);
                }
                if let Some(r) = r.upgrade() {
                    shots(&r, &a);
                }
            });
        },
    );
    place.set_tooltip_text(Some(&full));
    place.set_visible(d.shots.save);
    let saves = Rc::new(Cell::new(d.shots.save));
    let after = [(true, tr("Salvar e copiar")), (false, tr("Só copiar"))];
    let (s, a, p) = (saves.clone(), app.clone(), place.clone());
    card.add(&choice(
        Some("camera"),
        tr("Depois da foto"),
        after[usize::from(!d.shots.save)].1,
        move || after.iter().map(|(v, t)| (t.to_string(), *v == s.get())).collect(),
        move |i| {
            saves.set(after[i].0);
            p.set_visible(after[i].0);
            a.save("captura", "salvar", if after[i].0 { "true" } else { "false" });
        },
    ));
    card.add(&place);
    root.append(&card.0);
}

async fn other_folder(app: &Rc<App>, start: &Path) -> Option<String> {
    let d = gtk::FileDialog::builder().title(tr("Escolher a pasta das fotos")).accept_label(tr("Escolher")).modal(true).build();
    // A pasta de sempre só nasce com a primeira foto.
    let start = start.ancestors().find(|p| p.is_dir()).unwrap_or(start);
    d.set_initial_folder(Some(&gio::File::for_path(start)));
    d.select_folder_future(Some(&app.window)).await.ok()?.path()?.to_str().map(str::to_string)
}

fn night(app: &Rc<App>) -> gtk::Box {
    let card = Card::new();
    let n = app.config.get().night;
    let half_hours: Vec<i32> = (0..48).map(|i| i * 30).collect();
    let clock = |m: i32| format!("{:02}:{:02}", m / 60, m % 60);
    let time = |title: &str, now: i32, key: &'static str| {
        let (list, a, current) = (half_hours.clone(), app.clone(), Rc::new(Cell::new(now)));
        let c = current.clone();
        choice(
            Some("clock"),
            title,
            &clock(now),
            move || half_hours_options(c.get()),
            move |i| {
                current.set(list[i]);
                a.save("luz_noturna", key, &list[i].to_string());
            },
        )
    };
    let from = time(tr("Começa às"), n.from, "comeco");
    let to = time(tr("Termina às"), n.to, "fim");
    let show = |v: i32| format!("{v} K");
    let warm = super::range(app, "sun", tr("Cor"), n.warmth, Night::WARMTH, 100, show, "luz_noturna", "cor");
    let more: [gtk::Widget; 3] = [from.upcast(), to.upcast(), warm.upcast()];
    more.iter().for_each(|w| w.set_visible(n.on));

    let shown = more.clone();
    let hint = tr("Deixa a tela mais quente à noite.");
    card.add(&super::extra(app, "moon", tr("Luz noturna"), hint, n.on, crate::night::PROGRAM, "luz", "luz_noturna", "ligada", move |on| {
        shown.iter().for_each(|w| w.set_visible(on));
    }));
    more.iter().for_each(|w| card.add(w));
    card.0
}

fn half_hours_options(now: i32) -> super::Options {
    (0..48).map(|i| i * 30).map(|m| (format!("{:02}:{:02}", m / 60, m % 60), m == now)).collect()
}

async fn keep() -> bool {
    let (tx, rx) = async_channel::bounded(1);
    let line = |n: u32| tf!("Volta como estava em {} {}.", n, if n == 1 { tr("segundo") } else { tr("segundos") });
    let d = Dialog::new("wind-tela", "monitor", tr("Manter a tela assim?"), &[line(PATIENCE)], None, tr("Manter"));
    d.no.set_label(tr("Voltar"));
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
    d.leave();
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
                return tr("Automática").into();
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
