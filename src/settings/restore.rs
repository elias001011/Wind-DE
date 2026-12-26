//! Página Restauração: pontos do sistema feitos pelo Timeshift, que só é baixado quando a pessoa liga isto.
//! Voltar a um ponto troca o sistema inteiro e reinicia, então quem faz isso é a janela do próprio Timeshift.
//!
//! No Wind OS quem cuida disso é o sistema: ele guarda uma cópia antes de cada atualização, sempre, e apaga as
//! antigas sozinho. A página lê a lista dele e não oferece o Timeshift, que faria o mesmo duas vezes.

use super::{App, Card, head, page, row, say, switch_with};
use crate::i18n::tr;
use crate::ui::{self, px};
use crate::{clock, dialog, power, system};
use gtk::glib;
use gtk::prelude::*;
use serde::Deserialize;
use std::cell::Cell;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;

const PROGRAM: &str = "timeshift";
/// Existe quando é para criar um ponto antes de atualizar. Quem lê é o atualizador.
const BEFORE: &str = "/etc/wind/ponto-antes-de-atualizar";
/// A lista, copiada pelo ajudante, porque só o administrador fala com o Timeshift.
const LIST: &str = "/var/lib/wind/pontos";

/// As cópias do Wind OS, escritas pelo `windos-copia`.
const COPIES: &str = "/var/lib/windos/copias.json";

#[derive(Deserialize, Default)]
#[serde(default)]
struct Copies {
    /// Falso num disco que não permite cópias.
    disponivel: bool,
    /// Depois de quantos dias as automáticas saem. A mais nova delas fica.
    dias: i64,
    copias: Vec<Copy>,
    /// A cópia a que a pessoa voltou, até o computador ligar de novo.
    voltou: Option<String>,
    /// A cópia a que ela tentou voltar, sem conseguir.
    nao_voltou: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Copy {
    id: String,
    /// "atualizar", "voltar" ou "voce".
    tipo: String,
}

impl Copies {
    fn load() -> Option<Self> {
        let c: Self = serde_json::from_str(&std::fs::read_to_string(COPIES).ok()?).ok()?;
        c.disponivel.then_some(c)
    }

    /// Em quantos dias esta cópia sai sozinha. Nada para as que ficam.
    fn left(&self, c: &Copy, now: &glib::DateTime) -> Option<i64> {
        let newest = self.copias.iter().filter(|c| c.tipo != "voce").map(|c| &c.id).max();
        if c.tipo == "voce" || newest == Some(&c.id) {
            return None;
        }
        Some((self.dias - now.difference(&date(&c.id)?).as_days()).max(0))
    }
}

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

fn date(id: &str) -> Option<glib::DateTime> {
    let n = |r: std::ops::Range<usize>| id.get(r).and_then(|t| t.parse::<i32>().ok()).unwrap_or(1);
    glib::DateTime::from_local(n(0..4), n(5..7), n(8..10), n(11..13), n(14..16), 0.0).ok()
}

/// "25 de dezembro, 07:10".
pub fn when(id: &str) -> String {
    date(id).map_or_else(|| id.to_string(), |d| clock::day_and_time(&d))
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
        if let Some(c) = Copies::load() {
            return self.copies(&c);
        }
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

    /// A página no Wind OS.
    fn copies(self: &Rc<Self>, all: &Copies) {
        let card = Card::new();
        let last = all.copias.iter().filter(|c| c.tipo == "atualizar").max_by(|a, b| a.id.cmp(&b.id));
        let text = match (&all.voltou, last) {
            _ if all.nao_voltou.is_some() => {
                tf!(
                    "Não deu para voltar à cópia de {}. O sistema continua como estava.",
                    when(all.nao_voltou.as_deref().unwrap_or_default())
                )
            }
            (Some(id), _) => tf!("O sistema voltou à cópia de {}.", when(id)),
            (None, Some(c)) => tf!("A última é de {}.", when(&c.id)),
            (None, None) => tr("A primeira é feita na próxima atualização.").into(),
        };
        card.add(&row(Some("history"), tr("O sistema guarda uma cópia antes de atualizar"), &text, None));
        let b = button(tr("Criar"));
        let line = row(Some("plus"), tr("Criar uma cópia agora"), tr("Leva um instante e fica até você apagar."), Some(b.upcast_ref()));
        let (me, l) = (self.clone(), line.clone());
        b.connect_clicked(move |b| me.work(b, &l, tr("Criando…"), vec!["restauracao".into(), "criar".into()]));
        card.add(&line);
        self.root.append(&card.0);
        self.root.append(&ui::note(tr(
            "É sempre assim, sem precisar ligar nada: se uma atualização quebrar algo, você volta ao que era. Guarda o sistema e os programas, não os seus arquivos, e fica no mesmo disco: não substitui um backup.",
        )));
        if all.copias.is_empty() {
            return;
        }
        self.root.append(&head(tr("Cópias guardadas")));
        let card = Card::new();
        let now = clock::now();
        for c in &all.copias {
            let kind = match c.tipo.as_str() {
                "voce" => tr("Criada por você"),
                "voltar" => tr("Antes de voltar a outra cópia"),
                _ => tr("Antes de atualizar"),
            };
            let detail = match all.left(c, &now) {
                None => kind.to_string(),
                Some(0) => tf!("{}. Some hoje", kind),
                Some(1) => tf!("{}. Some amanhã", kind),
                Some(n) => tf!("{}. Some em {} dias", kind, n),
            };
            let ask = [
                tf!("O sistema e os programas voltam ao que eram em {}. Os seus arquivos não mudam.", when(&c.id)),
                tr("O computador reinicia, então salve o que estiver aberto. Dá para desfazer depois: o sistema de agora também fica guardado.").into(),
            ];
            let words = (tr("Apagar esta cópia?"), tf!("Apagar a cópia de {}", when(&c.id)));
            card.add(&self.stored(&c.id, &detail, tr("Voltar"), words, move |me, line, b, id| {
                let ask = ask.clone();
                glib::spawn_future_local(async move {
                    if dialog::ask("wind-restauracao", "history", tr("Voltar a esta cópia?"), &ask, &[], tr("Voltar e reiniciar")).await {
                        me.go_back(&b, &line, &id);
                    }
                });
            }));
        }
        self.root.append(&card.0);
        self.root.append(&ui::note(tr("Se o sistema não abrir, dá para voltar pelo menu que aparece ao ligar o computador.")));
    }

    fn go_back(self: &Rc<Self>, b: &gtk::Widget, line: &gtk::Box, id: &str) {
        if self.busy.replace(true) {
            return;
        }
        b.set_sensitive(false);
        say(line, tr("Preparando para reiniciar…"));
        let (me, b, line, id) = (self.clone(), b.clone(), line.clone(), id.to_string());
        glib::spawn_future_local(async move {
            let done = system::run(&["restauracao", "voltar", &id]).await;
            me.busy.set(false);
            match done {
                Ok(()) => {
                    // Se algo segurar o reinício, a troca já está pronta e vale quando ele acontecer.
                    if power::run(power::Action::Restart).await.is_err() {
                        say(&line, tr("Pronto. Reinicie o computador para voltar a ela."));
                    }
                }
                Err(e) => {
                    b.set_sensitive(true);
                    say(&line, if e.is_empty() { tr("Nada mudou.") } else { &e });
                }
            }
        });
    }

    /// Uma linha da lista: quando foi, o que é, voltar a ela e apagar.
    fn stored(
        self: &Rc<Self>,
        id: &str,
        detail: &str,
        back: &str,
        // A pergunta antes de apagar, e o que o botão da lixeira diz.
        (title, tip): (&'static str, String),
        f: impl Fn(Rc<Self>, gtk::Box, gtk::Widget, String) + 'static,
    ) -> gtk::Box {
        let end = gtk::Box::builder().spacing(px(8)).build();
        let back = button(back);
        let trash = ui::icon_button("trash", px(18), &tip, "round");
        end.append(&back);
        end.append(&trash);
        let line = row(None, &when(id), detail, Some(end.upcast_ref()));
        let (me, l, own) = (self.clone(), line.clone(), id.to_string());
        back.connect_clicked(move |b| f(me.clone(), l.clone(), b.clone().upcast(), own.clone()));
        let (me, l, own) = (self.clone(), line.clone(), id.to_string());
        trash.connect_clicked(move |b| {
            let (me, l, id, b) = (me.clone(), l.clone(), own.clone(), b.clone());
            glib::spawn_future_local(async move {
                let lines = [tf!("{}. Depois disso não dá para voltar a esse momento.", when(&id))];
                if dialog::ask("wind-restauracao", "trash", title, &lines, &[], tr("Apagar")).await {
                    me.work(&b, &l, tr("Apagando…"), vec!["restauracao".into(), "apagar".into(), id]);
                }
            });
        });
        line
    }

    fn points(self: &Rc<Self>) {
        self.root.append(&head(tr("Pontos guardados")));
        let all = read(&std::fs::read_to_string(LIST).unwrap_or_default());
        if all.is_empty() {
            return self.root.append(&ui::note(tr("Nenhum ainda.")));
        }
        let card = Card::new();
        for p in all {
            let detail = if p.comment.is_empty() { " " } else { crate::i18n::known(&p.comment) };
            let words = (tr("Apagar este ponto?"), tf!("Apagar o ponto de {}", when(&p.id)));
            card.add(&self.stored(&p.id, detail, tr("Restaurar"), words, |_, _, _, _| open()));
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
    fn says_when_a_copy_goes_away() {
        let c: Copies = serde_json::from_str(
            r#"{"disponivel": true, "quantas": 5, "dias": 30, "copias": [
                {"id": "2026-12-20_08-00-00", "tipo": "atualizar", "comentario": "Antes de atualizar", "kernel": "7.3"},
                {"id": "2026-12-10_08-00-00", "tipo": "voltar"},
                {"id": "2026-10-01_08-00-00", "tipo": "voce"},
                {"id": "2026-10-01_07-00-00", "tipo": "atualizar"}]}"#,
        )
        .unwrap();
        let now = date("2026-12-25_10-00-00").unwrap();
        assert_eq!(c.copias.iter().map(|x| c.left(x, &now)).collect::<Vec<_>>(), [None, Some(15), None, Some(0)]);
    }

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
