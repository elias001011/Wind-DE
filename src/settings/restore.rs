//! Página Restauração: pontos do sistema feitos pelo Timeshift, que só é baixado quando a pessoa liga isto.
//! Voltar a um ponto troca o sistema inteiro e reinicia, então quem faz isso é a janela do próprio Timeshift.

use super::{App, Card, head, page, row, say, switch_with};
use crate::i18n::tr;
use crate::ui::{self, px};
use crate::{clock, dialog, system};
use gtk::glib;
use gtk::prelude::*;
use std::cell::Cell;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;

const PROGRAM: &str = "timeshift";
/// Existe quando é para criar um ponto antes de atualizar. Quem lê é o atualizador.
const BEFORE: &str = "/etc/wind/ponto-antes-de-atualizar";
/// A lista, copiada pelo ajudante, porque só o administrador fala com o Timeshift.
const LIST: &str = "/var/lib/wind/pontos";

#[derive(Debug, PartialEq, Clone)]
struct Point {
    /// "2026-12-25_07-10-59", o nome que o Timeshift usa.
    id: String,
    comment: String,
}

/// Linhas "0    >  2026-12-25_07-10-59  O  Antes de atualizar", do mais novo para o mais velho.
fn read(text: &str) -> Vec<Point> {
    let line = |l: &str| {
        let mut words = l.split_whitespace();
        words.next()?.parse::<u32>().ok()?;
        let id = words.find(|w| w.len() == 19 && w.as_bytes()[10] == b'_')?;
        let rest = l.split_once(id)?.1.trim();
        // Depois da data vêm as letras das etiquetas e o comentário.
        let comment = rest.split_once("  ").map_or("", |r| r.1.trim());
        Some(Point { id: id.into(), comment: comment.into() })
    };
    let mut all: Vec<Point> = text.lines().filter_map(line).collect();
    all.sort_by(|a, b| b.id.cmp(&a.id));
    all
}

/// "25 de dezembro, 07:10".
fn when(id: &str) -> String {
    let n = |r: std::ops::Range<usize>| id.get(r).and_then(|t| t.parse::<i32>().ok()).unwrap_or(1);
    glib::DateTime::from_local(n(0..4), n(5..7), n(8..10), n(11..13), n(14..16), 0.0)
        .map_or_else(|_| id.to_string(), |d| clock::day_and_time(&d))
}

struct Page {
    root: gtk::Box,
    busy: Cell<bool>,
}

pub fn build(_: &Rc<App>) -> gtk::Widget {
    let me = Rc::new(Page { root: page(), busy: Cell::default() });
    me.fill();
    me.root.clone().upcast()
}

impl Page {
    fn fill(self: &Rc<Self>) {
        ui::clear(&self.root);
        let have = system::has(PROGRAM);
        let card = Card::new();
        let line: Rc<glib::WeakRef<gtk::Box>> = Rc::default();
        let quiet = Rc::new(Cell::new(false));
        let on = have && Path::new(BEFORE).exists();
        let (me, l) = (self.clone(), line.clone());
        let text = tr("Se uma atualização quebrar algo, você volta ao que era.");
        let s = switch_with(Some("history"), tr("Criar um ponto antes de atualizar"), text, on, move |on| {
            let Some(line) = l.upgrade().filter(|_| !quiet.get()) else { return };
            let (me, quiet) = (me.clone(), quiet.clone());
            glib::spawn_future_local(async move {
                line.set_sensitive(false);
                let (busy, args): (&str, &[&str]) = match (on, have) {
                    (true, false) => (tr("Baixando o Timeshift. A senha é pedida uma vez."), &["instalar", "restauracao"]),
                    (true, true) => (tr("Ligando."), &["restauracao", "antes", "sim"]),
                    (false, _) => (tr("Desligando."), &["restauracao", "antes", "nao"]),
                };
                say(&line, busy);
                match system::run(args).await {
                    Ok(()) => me.fill(),
                    Err(e) => {
                        line.set_sensitive(true);
                        say(&line, if e.is_empty() { text } else { &e });
                        quiet.set(true);
                        if let Some(s) = super::find::<gtk::Switch>(line.upcast_ref()) {
                            s.set_active(!on);
                        }
                        quiet.set(false);
                    }
                }
            });
        });
        line.set(Some(&s));
        card.add(&s);
        if have {
            let b = button(tr("Criar"));
            let line =
                row(Some("plus"), tr("Criar um ponto agora"), tr("Pode levar alguns minutos na primeira vez."), Some(b.upcast_ref()));
            let (me, l) = (self.clone(), line.clone());
            b.connect_clicked(move |b| {
                me.work(b, &l, tr("Criando. Você pode continuar usando o computador."), vec!["restauracao".into(), "criar".into()])
            });
            card.add(&line);
        }
        self.root.append(&card.0);
        self.root.append(&ui::note(tr(
            "Guarda o sistema e os programas, não os seus arquivos. Fica no mesmo disco, então não substitui um backup.",
        )));
        if have {
            self.points();
        }
    }

    fn points(self: &Rc<Self>) {
        self.root.append(&head(tr("Pontos guardados")));
        let all = read(&std::fs::read_to_string(LIST).unwrap_or_default());
        if all.is_empty() {
            return self.root.append(&ui::note(tr("Nenhum ainda.")));
        }
        let card = Card::new();
        for p in all {
            let end = gtk::Box::builder().spacing(px(8)).build();
            let back = button(tr("Restaurar"));
            let trash = ui::icon_button("trash", px(18), &tf!("Apagar o ponto de {}", when(&p.id)), "round");
            end.append(&back);
            end.append(&trash);
            let line =
                row(None, &when(&p.id), if p.comment.is_empty() { " " } else { crate::i18n::known(&p.comment) }, Some(end.upcast_ref()));
            card.add(&line);
            back.connect_clicked(|_| open());
            let (me, l) = (self.clone(), line.clone());
            trash.connect_clicked(move |b| {
                let (me, l, p, b) = (me.clone(), l.clone(), p.clone(), b.clone());
                glib::spawn_future_local(async move {
                    let title = tr("Apagar este ponto?");
                    let lines = [tf!("{}. Depois disso não dá para voltar a ele.", when(&p.id))];
                    if dialog::ask("wind-restauracao", "trash", title, &lines, &[], tr("Apagar")).await {
                        me.work(&b, &l, tr("Apagando…"), vec!["restauracao".into(), "apagar".into(), p.id]);
                    }
                });
            });
        }
        self.root.append(&card.0);
        self.root.append(&ui::note(tr("Restaurar abre o Timeshift, onde você escolhe o ponto e confirma. O computador reinicia no fim.")));
    }

    /// Pede algo ao administrador e mostra o andamento na própria linha.
    fn work(self: &Rc<Self>, b: &impl IsA<gtk::Widget>, line: &gtk::Box, text: &str, args: Vec<String>) {
        if self.busy.replace(true) {
            return;
        }
        b.set_sensitive(false);
        say(line, text);
        let (me, b, line) = (self.clone(), b.clone().upcast::<gtk::Widget>(), line.clone());
        glib::spawn_future_local(async move {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let done = system::run(&args).await;
            me.busy.set(false);
            match done {
                Ok(()) => me.fill(),
                Err(e) => {
                    b.set_sensitive(true);
                    say(&line, if e.is_empty() { tr("Nada mudou.") } else { &e });
                }
            }
        });
    }
}

fn button(text: &str) -> gtk::Button {
    gtk::Button::builder().label(text).css_classes(["pill-button"]).valign(gtk::Align::Center).build()
}

fn open() {
    if let Err(e) = Command::new("timeshift-launcher").stdin(Stdio::null()).stdout(Stdio::null()).spawn() {
        eprintln!("wind-shell: timeshift: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_timeshift_list() {
        let text = "Mounted '/dev/sda2' at '/run/timeshift/1/backup'\nDevice : /dev/sda2\nNum     Name                 Tags  Description  \n\
            ------------------------------------------------------------------------------\n\
            0    >  2026-12-24_10-00-01  O     Criado por você\n1    >  2026-12-25_07-10-59  O  Antes de atualizar\n2    >  2026-12-20_01-02-03  O D  \n";
        let p = read(text);
        assert_eq!(p.iter().map(|p| p.comment.as_str()).collect::<Vec<_>>(), ["Antes de atualizar", "Criado por você", ""]);
        assert_eq!(p[0].id, "2026-12-25_07-10-59");
        assert!(read("No snapshots found\n").is_empty());
    }
}
