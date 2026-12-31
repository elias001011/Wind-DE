//! Página Jogos: a lista da pessoa, com a placa de vídeo, o MangoHud e o GameMode de cada um.

use super::{App, Card, action, find, head, look, page, pieces, row, say, switch_with};
use crate::games::{self, Game, How, Hud, Show};
use crate::gpu;
use crate::i18n::tr;
use crate::icon::Icon;
use crate::ui::{self, px};
use crate::{apps, dialog, system};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// O programa do Wind OS que abre os de Windows.
const WINDOWS: &str = "io.github.elias001011.WindOS.Windows.desktop";

struct Page {
    app: Rc<App>,
    root: gtk::Box,
    cards: Vec<gpu::Card>,
    /// O jogo com as opções à mostra.
    open: RefCell<String>,
    note: RefCell<String>,
}

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let me = Rc::new(Page { app: app.clone(), root: root.clone(), cards: gpu::all(), open: RefCell::default(), note: RefCell::default() });
    me.fill();
    root.upcast()
}

impl Page {
    fn fill(self: &Rc<Self>) {
        ui::clear(&self.root);
        let mut all: Vec<(Game, gio::AppInfo, How)> = games::all()
            .into_iter()
            // Um jogo desinstalado some daqui e volta com as mesmas escolhas se for instalado de novo.
            .filter_map(|g| apps::find(&g.id).and_then(|a| How::of(&a).map(|h| (g, a, h))))
            .collect();
        all.sort_by_key(|(_, a, _)| apps::fold(&a.display_name()));
        let card = Card::new();
        for (g, info, how) in &all {
            self.game(&card, g, info, how);
        }
        card.add(&self.create());
        self.root.append(&card.0);
        let note = self.note.take();
        if !note.is_empty() {
            let l = ui::note(&note);
            l.add_css_class("set-warn");
            self.root.append(&l);
        } else if all.is_empty() {
            self.root.append(&ui::note(tr("Adicione um jogo para escolher a placa de vídeo, o MangoHud e o GameMode dele.")));
        } else {
            self.root.append(&ui::note(tr("Vale quando o jogo abre pela dock, pelo menu ou pela área de trabalho.")));
        }
        if all.iter().any(|(g, _, how)| g.hud && how.hud_ready()) {
            hud(&self.app, &self.root);
        }
        self.found(&all.iter().map(|(g, ..)| g.id.as_str()).collect::<Vec<_>>());
    }

    /// Os jogos instalados que ainda não estão na lista entram com um clique.
    fn found(self: &Rc<Self>, have: &[&str]) {
        let rest: Vec<_> =
            apps::all().into_iter().filter(|a| a.category == tr("Jogos") && !have.contains(&a.id.as_str())).take(6).collect();
        if rest.is_empty() {
            return;
        }
        let card = Card::new();
        for a in rest {
            let plus = Icon::new("plus", px(18));
            plus.add_css_class("set-dim");
            let line = row(None, &a.name, "", Some(plus.upcast_ref()));
            line.prepend(&ui::app_image(a.info.icon().as_ref(), px(32)));
            let me = self.clone();
            card.add(&action(&line, &tf!("Adicionar {}", a.name), move || me.put(&a.info)));
        }
        self.root.append(&head(tr("Jogos instalados")));
        self.root.append(&card.0);
    }

    fn put(self: &Rc<Self>, info: &gio::AppInfo) {
        match games::add(info) {
            Ok(g) => *self.open.borrow_mut() = g.id,
            Err(e) => *self.note.borrow_mut() = e,
        }
        self.fill();
        let id = self.open.borrow().clone();
        self.focus(&id);
    }

    /// A linha do jogo e, abertas, as opções dele.
    fn game(self: &Rc<Self>, card: &Card, g: &Game, info: &gio::AppInfo, how: &How) {
        let name = info.display_name().to_string();
        let open = *self.open.borrow() == g.id;
        let arrow = Icon::new(if open { "up" } else { "down" }, px(17));
        arrow.add_css_class("set-dim");
        let line = row(None, &name, &self.sum(g, how), Some(arrow.upcast_ref()));
        line.add_css_class("set-item");
        line.prepend(&ui::app_image(info.icon().as_ref(), px(32)));
        let (me, id) = (self.clone(), g.id.clone());
        let b = action(&line, &name, move || {
            *me.open.borrow_mut() = if open { String::new() } else { id.clone() };
            me.fill();
            me.focus(&id);
        });
        b.set_widget_name(&g.id);
        b.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
        card.add(&b);
        if !open {
            return;
        }
        let inside = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["set-inside"]).build();
        // O programa que abre os de Windows ainda não leva a escolha da placa para dentro da caixa dele.
        if self.cards.len() > 1 && !how.windows {
            inside.append(&self.card(g));
        }
        inside.append(&self.hud(g, how));
        inside.append(&self.boost(g, how));
        let (me, own) = (self.clone(), g.clone());
        let away = action(&row(Some("trash"), tr("Tirar da lista"), "", None), &tf!("Tirar {}", name), move || {
            games::remove(&own);
            me.fill();
        });
        inside.append(&away);
        self.root_add(card, &inside);
    }

    /// As opções ficam coladas no jogo delas, sem o traço que separa um jogo do outro.
    fn root_add(&self, card: &Card, inside: &gtk::Box) {
        card.0.append(inside);
    }

    /// Volta o teclado para a linha em que a pessoa estava.
    fn focus(&self, id: &str) {
        super::walk(self.root.upcast_ref(), &mut |w| {
            if w.widget_name() == id {
                w.grab_focus();
            }
        });
    }

    /// "Radeon RX 7600, MangoHud, GameMode".
    fn sum(&self, g: &Game, how: &How) -> String {
        let card = self.cards.iter().find(|c| self.cards.len() > 1 && !how.windows && c.bus == g.card).map(|c| c.short());
        // Só o que vai mesmo com o jogo: sem o programa instalado, a escolha não vale.
        let hud = (g.hud && how.hud_ready()).then_some("MangoHud");
        let boost = (g.boost && !how.windows && games::boost_ready()).then_some("GameMode");
        let all: Vec<&str> = [card, hud, boost].into_iter().flatten().collect();
        if all.is_empty() { tr("Abre como sempre").into() } else { all.join(", ") }
    }

    fn card(self: &Rc<Self>, g: &Game) -> gtk::Button {
        let now = Rc::new(RefCell::new(g.card.clone()));
        let system = tr("A do sistema").to_string();
        let name = self.cards.iter().find(|c| c.bus == g.card).map_or(system.clone(), |c| c.short().to_string());
        let cards: Vec<gpu::Card> = self.cards.iter().filter(|c| !c.bus.is_empty()).cloned().collect();
        let (list, n) = (cards.clone(), now.clone());
        let options = move || {
            let first = (system.clone(), list.iter().all(|c| c.bus != *n.borrow()));
            std::iter::once(first).chain(list.iter().map(|c| (c.short().to_string(), c.bus == *n.borrow()))).collect()
        };
        let (me, id) = (self.clone(), g.id.clone());
        super::choice(Some("chip"), tr("Placa de vídeo"), &name, options, move |i| {
            let bus = i.checked_sub(1).map(|i| cards[i].bus.clone()).unwrap_or_default();
            *now.borrow_mut() = bus.clone();
            me.change(&id, |g| g.card = bus.clone());
        })
    }

    fn change(self: &Rc<Self>, id: &str, f: impl Fn(&mut Game)) {
        if let Some(mut g) = games::all().into_iter().find(|g| g.id == id) {
            f(&mut g);
            games::save(&g);
        }
        // Depois que a lista de opções fecha: a página nova toma o lugar da que ainda está em uso.
        let (me, id) = (self.clone(), id.to_string());
        glib::timeout_add_local_once(std::time::Duration::from_millis(180), move || {
            me.fill();
            me.focus(&id);
        });
    }

    fn hud(self: &Rc<Self>, g: &Game, how: &How) -> gtk::Box {
        let detail = if how.steam {
            tr("Nos jogos da Steam que usam Vulkan, como os de Windows. Feche a Steam e abra de novo para valer.")
        } else {
            tr("Quadros por segundo, temperatura e uso, por cima do jogo")
        };
        let how = how.clone();
        self.piece(
            "gauge",
            "MangoHud",
            detail,
            g.hud,
            &g.id,
            |g, on| g.hud = on,
            how.hud_ready(),
            move || {
                let how = how.clone();
                Box::pin(async move { how.get_hud().await })
            },
        )
    }

    fn boost(self: &Rc<Self>, g: &Game, how: &How) -> gtk::Box {
        if how.windows {
            // Ele já pede por conta própria. Uma chave aqui poderia dizer o contrário da de lá.
            let b = gtk::Button::builder().label(tr("Abrir")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
            b.connect_clicked(|_| apps::find(WINDOWS).iter().for_each(apps::launch));
            let end = apps::find(WINDOWS).is_some().then_some(b);
            let detail = tr("Quem liga é o Aplicativos de Windows, para todos os programas dele");
            return row(Some("energy"), "GameMode", detail, end.as_ref().map(|b| b.upcast_ref()));
        }
        let detail = if how.steam {
            tr("Mais desempenho só enquanto um jogo dela estiver aberto")
        } else {
            tr("Mais desempenho enquanto ele estiver aberto")
        };
        let get = || -> Doing { Box::pin(async { system::run(&["instalar", "gamemode"]).await }) };
        self.piece("energy", "GameMode", detail, g.boost, &g.id, |g, on| g.boost = on, games::boost_ready(), get)
    }

    /// Uma chave que baixa o que falta antes de ligar.
    #[allow(clippy::too_many_arguments)]
    fn piece(
        self: &Rc<Self>,
        icon: &str,
        title: &str,
        detail: &str,
        on: bool,
        id: &str,
        set: fn(&mut Game, bool),
        ready: bool,
        get: impl Fn() -> Doing + 'static,
    ) -> gtk::Box {
        let line: Rc<glib::WeakRef<gtk::Box>> = Rc::default();
        let (me, id, l, normal) = (self.clone(), id.to_string(), line.clone(), detail.to_string());
        // Ligado, mas sem o programa: alguém o tirou depois.
        let on = on && ready;
        let get = Rc::new(get);
        let out = switch_with(Some(icon), title, detail, on, move |on| {
            if !on || ready {
                return me.change(&id, |g| set(g, on));
            }
            let Some(line) = l.upgrade() else { return };
            let (me, id, normal, get) = (me.clone(), id.clone(), normal.clone(), get.clone());
            glib::spawn_future_local(async move {
                line.set_sensitive(false);
                say(&line, tr("Baixando o que falta. A senha é pedida uma vez."));
                let done = get().await;
                line.set_sensitive(true);
                match done {
                    Ok(()) => me.change(&id, |g| set(g, true)),
                    Err(e) => {
                        say(&line, if e.is_empty() { &normal } else { &e });
                        if let Some(s) = find::<gtk::Switch>(line.upcast_ref()) {
                            s.set_active(false);
                        }
                    }
                }
            });
        });
        line.set(Some(&out));
        out
    }

    /// A linha que adiciona: um arquivo do computador ou qualquer aplicativo do menu, com os jogos na frente.
    fn create(self: &Rc<Self>) -> gtk::Button {
        let all: Rc<RefCell<Vec<gio::AppInfo>>> = Rc::default();
        let list = all.clone();
        let options = move || {
            let have: Vec<String> = games::all().into_iter().map(|g| g.id).collect();
            let mut found = apps::all();
            found.retain(|a| !have.contains(&a.id));
            found.sort_by_key(|a| a.category != tr("Jogos"));
            *list.borrow_mut() = found.iter().map(|a| a.info.clone()).collect();
            let first = (tr("Um arquivo do computador").to_string(), false);
            std::iter::once(first).chain(found.into_iter().map(|a| (a.name, false))).collect()
        };
        let me = self.clone();
        super::choice(Some("plus"), tr("Adicionar jogo"), "", options, move |i| {
            let info = i.checked_sub(1).and_then(|i| all.borrow().get(i).cloned());
            let me = me.clone();
            glib::spawn_future_local(async move {
                let info = match info {
                    Some(i) => Ok(Some(i)),
                    None => file(&me.app).await,
                };
                match info {
                    Ok(Some(i)) => me.put(&i),
                    Ok(None) => {}
                    Err(e) => {
                        *me.note.borrow_mut() = e;
                        me.fill();
                    }
                }
            });
        })
    }
}

type Doing = std::pin::Pin<Box<dyn Future<Output = Result<(), String>>>>;

/// Escolhe o arquivo de um jogo e cria o atalho dele no menu. `None` quando a pessoa desiste.
async fn file(app: &Rc<App>) -> Result<Option<gio::AppInfo>, String> {
    let d = gtk::FileDialog::builder().title(tr("Escolher jogo")).accept_label(tr("Escolher")).modal(true).build();
    let Some(path) = d.open_future(Some(&app.window)).await.ok().and_then(|f| f.path()) else { return Ok(None) };
    if path.extension().is_some_and(|e| ["exe", "msi", "bat"].iter().any(|x| e.eq_ignore_ascii_case(x))) {
        return windows(&path);
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if !runs(&path) {
        let lines = [tr("Esse arquivo ainda não pode ser executado. Só permita se você confia em quem fez o jogo.").to_string()];
        let what = [path.display().to_string()];
        if !dialog::ask("wind-jogo", "gamepad", &tf!("Deixar {} abrir?", name), &lines, &what, tr("Permitir")).await {
            return Ok(None);
        }
        permit(&path).map_err(|e| e.to_string())?;
    }
    games::shortcut(&path).map(Some)
}

/// Um jogo de Windows entra pelo programa que cuida deles, e depois aparece na lista como os outros.
fn windows(path: &Path) -> Result<Option<gio::AppInfo>, String> {
    if !system::has("windos-windows") {
        return Err(tr("Jogos de Windows abrem pela Steam ou pelo Aplicativos de Windows, do Wind OS.").into());
    }
    apps::open_uri(&gio::File::for_path(path).uri());
    Err(tr("Esse é um jogo de Windows. Instale pela janela que abriu e depois adicione aqui pelo nome.").into())
}

fn runs(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o100 != 0)
}

fn permit(p: &PathBuf) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = p.metadata()?.permissions().mode();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode | 0o100))
}

// O que o MangoHud mostra.

fn hud(app: &Rc<App>, root: &gtk::Box) {
    root.append(&head(tr("MangoHud na tela")));
    let now = Hud::read();
    let sample = Rc::new(Sample::new(app));
    sample.set(&now);
    root.append(&sample.root);
    let card = Card::new();
    card.0.add_css_class("set-gap");
    let own = games::own_file().is_file();
    let kinds: &'static [(Show, &str, &str)] = if own { &Show::ALL } else { &Show::ALL[..3] };
    // O arquivo da pessoa já diz o lugar e o tamanho: as outras linhas dariam uma resposta diferente.
    let rest = page();
    let save = |key: &'static str| {
        let (s, r, app) = (sample.clone(), rest.clone(), app.clone());
        move |v: &'static str| {
            app.save(games::HUD, key, v);
            let now = Hud::read();
            r.set_visible(now.show != Show::File);
            s.set(&now);
        }
    };
    card.add(&pieces::pick("lines", tr("O que mostra"), kinds, now.show, save("mostra")));
    let place = Card(rest.clone());
    place.add(&pieces::pick("area", tr("Lugar"), &games::PLACES, now.place, save("lugar")));
    place.add(&pieces::pick("text", tr("Tamanho"), &games::SIZES, now.size, save("tamanho")));
    place.add(&pieces::pick("gauge", tr("Limite de quadros por segundo"), &games::LIMITS, now.limit, save("limite")));
    rest.set_visible(now.show != Show::File);
    card.add(&rest);
    root.append(&card.0);
    root.append(&ui::note(tr("No jogo, Shift direito + F12 mostra ou esconde. Uma mudança vale na próxima vez que ele abrir.")));
}

/// Uma tela pequena com o mostrador no lugar e no tamanho escolhidos. Os números são só exemplo.
struct Sample {
    root: gtk::Overlay,
    grid: gtk::Grid,
}

impl Sample {
    fn new(app: &App) -> Self {
        let picture = look::wallpaper(app, 600, 200);
        let root = gtk::Overlay::builder().child(&picture).css_classes(["set-view"]).overflow(gtk::Overflow::Hidden).build();
        let grid = gtk::Grid::builder().css_classes(["hud"]).build();
        root.add_overlay(&grid);
        root.update_property(&[gtk::accessible::Property::Label(tr("Exemplo do MangoHud na tela"))]);
        Sample { root, grid }
    }

    fn set(&self, h: &Hud) {
        while let Some(c) = self.grid.first_child() {
            self.grid.remove(&c);
        }
        self.grid.set_visible(h.show != Show::File);
        self.grid.set_halign(if h.place.ends_with("left") { gtk::Align::Start } else { gtk::Align::End });
        self.grid.set_valign(if h.place.starts_with("top") { gtk::Align::Start } else { gtk::Align::End });
        self.grid.set_column_spacing(h.size as u32 / 2);
        let rate = if h.limit > 0 { h.limit } else { 144 };
        for (y, line) in sample(h.show, rate).into_iter().enumerate() {
            for (x, (text, unit)) in line.into_iter().enumerate() {
                let (size, small) = (h.size * 420, h.size * 290);
                let text = format!("<span size=\"{size}\">{text}</span><span size=\"{small}\">{unit}</span>");
                let l = gtk::Label::builder().label(text).use_markup(true).xalign(if x == 0 { 0.0 } else { 1.0 }).build();
                self.grid.attach(&l, x as i32, y as i32, 1, 1);
            }
        }
    }
}

type Cells = Vec<(String, &'static str)>;

/// As linhas do mostrador, cada uma com os valores e as unidades. As cores são as que o MangoHud usa.
fn sample(show: Show, rate: i32) -> Vec<Cells> {
    let name = |color: &str, t: &str| (format!("<span color=\"{color}\">{t}</span>"), "");
    let v = |t: &str, unit| (t.to_string(), unit);
    let fps = (rate.to_string(), "FPS");
    let full = show == Show::Full;
    let mut out = match show {
        Show::Rate => return vec![vec![fps]],
        _ => vec![vec![name("#2e9762", "GPU"), v("97", "%"), v("64", "°C")]],
    };
    if full {
        out.push(vec![v("", ""), v("2655", "MHz"), v("158", "W")]);
    }
    out.push(vec![name("#ad64c1", "VRAM"), v("6.1", "GiB")]);
    out.push(vec![name("#2e97cb", "CPU"), v("41", "%"), v("58", "°C")]);
    if full {
        out.push(vec![v("", ""), v("4250", "MHz"), v("52", "W")]);
    }
    out.push(vec![name("#c26693", "RAM"), v("9.8", "GiB")]);
    let mut last = vec![name("#eb5b5b", "Vulkan"), fps];
    if full {
        last.push((format!("{:.1}", 1000.0 / rate as f64), "ms"));
    }
    out.push(last);
    out
}
