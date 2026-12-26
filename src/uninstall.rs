//! Janela de desinstalar, a mesma no menu iniciar e na página Aplicativos.

use crate::i18n::tr;
use crate::programs::{self, Extra, Installed, Origin, Plan};
use crate::ui::{self, px};
use crate::{desk, space};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wind_ui::dialog::{self, Dialog};
use wind_ui::pieces;

/// O que a conta achou, com as caixas que ela pôs na janela.
struct Ready {
    origin: Origin,
    plan: Plan,
    spare: Option<gtk::CheckButton>,
    settings: Option<gtk::CheckButton>,
}

/// Pergunta e desinstala. `file` é o atalho do aplicativo, e `going` roda quando a pessoa confirma.
/// Devolve se saiu, ou o motivo de não ter saído.
pub async fn run(name: &str, file: PathBuf, known: Option<Installed>, going: impl Fn()) -> Result<bool, String> {
    let middle = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(12)).build();
    let wait = [tr("Vendo o que sai junto…").to_string()];
    let d = Dialog::new("wind-desinstalar", "trash", &tf!("Desinstalar {}?", name), &wait, Some(middle.upcast_ref()), tr("Desinstalar"));
    d.yes.set_sensitive(false);
    d.note.set_visible(false);
    let ready: Rc<RefCell<Option<Ready>>> = Rc::default();
    // A janela abre na hora, e a conta chega um pouco depois.
    let (line, yes, no, out, f) = (d.lines[0].clone(), d.yes.clone(), d.no.clone(), ready.clone(), file.clone());
    let job = glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(move || {
            let known = known.unwrap_or_else(Installed::read);
            let origin = known.origin(&f);
            programs::plan(&known, &origin, &f).map(|p| (origin, p))
        });
        match r.await.unwrap_or_else(|_| Err(tr("A conta falhou.").into())) {
            Ok((origin, plan)) => {
                *out.borrow_mut() = Some(fill(&middle, &line, origin, plan));
                yes.set_sensitive(true);
            }
            Err(e) => {
                line.set_label(&e);
                yes.set_visible(false);
                no.set_label(tr("Fechar"));
            }
        }
    });
    let sure = d.answer().await;
    job.abort();
    let Some(r) = ready.take().filter(|_| sure) else { return Ok(false) };
    going();
    let on = |c: &Option<gtk::CheckButton>| c.as_ref().is_some_and(|c| c.is_active());
    programs::remove(&r.origin, &r.plan, Extra { spare: on(&r.spare), settings: on(&r.settings) }).await?;
    desk::forget(&file);
    Ok(true)
}

fn fill(middle: &gtk::Box, line: &gtk::Label, origin: Origin, plan: Plan) -> Ready {
    if !plan.others.is_empty() {
        middle.append(&ui::label(tr("Junto com ele saem:"), "set-text"));
        middle.append(&dialog::list(&plan.others, 110));
    }
    let spare = (!plan.spare.is_empty()).then(|| {
        let n = plan.spare.len();
        let size = space::size(plan.spare_bytes);
        let detail = match (&origin, n) {
            (Origin::Flatpak { .. }, _) => tf!("A base dele, {}. Nenhum outro aplicativo usa.", size),
            (_, 1) => tf!("1 pacote, {}. Nenhum outro programa precisa dele.", size),
            _ => tf!("{} pacotes, {}. Nenhum outro programa precisa deles.", n, size),
        };
        option(middle, tr("Remover o que só ele usava"), &detail, true, &plan.spare)
    });
    let paths: Vec<String> = plan.folders.iter().map(|(p, n)| join(&short(p), &space::size(*n))).collect();
    let settings = (!paths.is_empty() || matches!(origin, Origin::Apt(_))).then(|| {
        let what = if paths.is_empty() { tr("As que ele tem no sistema.") } else { tr("As preferências e os dados que ele guardou.") };
        let c = option(middle, tr("Apagar também as configurações"), &format!("{what} {}", tr("Não dá para desfazer.")), false, &paths);
        if !plan.unsure.is_empty() {
            let left = plan.unsure.iter().take(3).map(|p| short(p)).collect::<Vec<_>>().join(", ");
            let l = pieces::note(&tf!("Não tenho certeza se é só dele, então fica: {}.", left));
            l.set_visible(false);
            c.bind_property("active", &l, "visible").build();
            middle.append(&l);
        }
        c
    });
    if middle.first_child().is_some() {
        middle.set_margin_bottom(px(20));
    }
    // O espaço muda com o que está marcado.
    let (l, s, c) = (line.clone(), spare.clone(), settings.clone());
    let erased: u64 = plan.folders.iter().map(|f| f.1).sum();
    let (base, more) = (plan.bytes, plan.spare_bytes);
    let count = move || {
        let on = |b: &Option<gtk::CheckButton>| b.as_ref().is_some_and(|b| b.is_active());
        let settings = on(&c);
        let freed = space::size(base + if on(&s) { more } else { 0 } + if settings { erased } else { 0 });
        let kept = if settings { "" } else { tr("Suas preferências nele ficam guardadas.") };
        l.set_label(&match (freed.is_empty(), settings) {
            (true, _) => kept.to_string(),
            (_, true) => tf!("Libera {}.", freed),
            _ => format!("{} {kept}", tf!("Libera {}.", freed)),
        });
    };
    count();
    for b in spare.iter().chain(&settings) {
        let count = count.clone();
        b.connect_toggled(move |_| count());
    }
    Ready { origin, plan, spare, settings }
}

/// Caixa de marcar com a lista do que ela tira, que aparece com a caixa marcada.
fn option(middle: &gtk::Box, title: &str, detail: &str, on: bool, items: &[String]) -> gtk::CheckButton {
    let c = pieces::check(title, detail, on);
    middle.append(&c);
    if !items.is_empty() {
        let list = dialog::list(items, 96);
        c.bind_property("active", &list, "visible").sync_create().build();
        middle.append(&list);
    }
    c
}

fn join(a: &str, b: &str) -> String {
    if b.is_empty() { a.into() } else { format!("{a}, {b}") }
}

/// O caminho como a pessoa conhece: "~/.config/gimp".
fn short(p: &Path) -> String {
    match p.strip_prefix(glib::home_dir()) {
        Ok(p) => format!("~/{}", p.display()),
        Err(_) => p.display().to_string(),
    }
}
