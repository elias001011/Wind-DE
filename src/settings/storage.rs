//! Página Armazenamento: quanto sobra em cada disco, o que ocupa e o botão de limpar o sistema.
//! Nada é apagado sem mostrar a lista antes.

use super::{App, Card, head, page, row, say};
use crate::clean::{self, Every, Found};
use crate::i18n::tr;
use crate::ui::{self, px};
use crate::usage::{self, Kind, Part, Use};
use crate::{apps, dialog, icon::Icon, space, swap};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use wind_ui::dialog::Dialog;
use wind_ui::pieces;

/// Quantos itens de cada categoria aparecem.
const MOST: usize = 6;

struct Page {
    app: Rc<App>,
    disks: gtk::Box,
    uses: gtk::Box,
    /// A categoria aberta continua aberta quando a conta é refeita.
    open: Cell<Option<Kind>>,
    trash: gtk::Box,
    memory: gtk::Box,
    clean: gtk::Box,
    button: gtk::Button,
    found: RefCell<Vec<Found>>,
    stop: Arc<AtomicBool>,
}

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let button =
        gtk::Button::builder().label(tr("Limpar")).css_classes(["pill-button"]).valign(gtk::Align::Center).sensitive(false).build();
    let me = Rc::new(Page {
        app: app.clone(),
        disks: page(),
        uses: page(),
        open: Cell::default(),
        trash: page(),
        memory: page(),
        clean: row(Some("clean"), tr("Limpar o sistema"), tr("Procurando…"), Some(button.upcast_ref())),
        button,
        found: RefCell::default(),
        stop: Arc::default(),
    });
    root.append(&me.disks);
    root.append(&super::health::build());
    let card = Card::new();
    card.0.set_margin_top(px(14));
    card.add(&me.clean);
    if let Some(on) = clean::automatic() {
        card.add(&me.automatic(on));
    }
    if let Some(r) = space::Reserve::load() {
        card.add(&me.reserve(r));
    }
    root.append(&card.0);
    root.append(&me.uses);
    root.append(&me.trash);
    root.append(&me.memory);
    let m = me.clone();
    me.button.connect_clicked(move |_| {
        let m = m.clone();
        glib::spawn_future_local(async move { m.ask().await });
    });
    // Refaz a conta cada vez que a página aparece e para no meio se ela sair.
    let m = me.clone();
    root.connect_map(move |_| {
        m.stop.store(false, Ordering::Relaxed);
        m.fill();
        m.fill_memory(&Ok(()));
    });
    root.connect_unmap(move |_| me.stop.store(true, Ordering::Relaxed));
    root.upcast()
}

impl Page {
    fn fill(self: &Rc<Self>) {
        ui::clear(&self.disks);
        let card = Card::new();
        for d in space::disks() {
            card.add(&disk(&d));
        }
        self.disks.append(&card.0);
        self.measure();
        self.look();
    }

    /// As categorias aparecem uma a uma, conforme a conta anda.
    fn measure(self: &Rc<Self>) {
        ui::clear(&self.uses);
        ui::clear(&self.trash);
        let title = head(tr("O que ocupa"));
        title.set_margin_top(px(22));
        self.uses.append(&title);
        let card = Card::new();
        let slots: Vec<(Kind, gtk::Box)> = Kind::ALL.into_iter().map(|k| (k, page())).collect();
        for (k, slot) in slots.iter().filter(|s| s.0 != Kind::Trash) {
            slot.append(&row(Some(k.icon()), k.title(), "", Some(ui::label(tr("Somando…"), "set-fact").upcast_ref())));
            card.add(slot);
        }
        self.uses.append(&card.0);
        let (tx, rx) = async_channel::unbounded();
        let stop = self.stop.clone();
        std::thread::spawn(move || {
            let _ = usage::measure(&stop, |k, u| {
                let _ = tx.send_blocking((k, u));
            });
        });
        let me = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok((k, u)) = rx.recv().await {
                let Some(me) = me.upgrade() else { return };
                if k == Kind::Trash {
                    me.fill_trash(&u);
                } else if let Some((_, slot)) = slots.iter().find(|s| s.0 == k) {
                    // Uma pasta vazia ocupa uns poucos kB.
                    slot.set_visible(u.bytes > 100_000);
                    me.category(slot, k, &u);
                }
            }
        });
    }

    /// A linha de uma categoria e, embaixo dela, os pedaços maiores.
    fn category(self: &Rc<Self>, slot: &gtk::Box, k: Kind, u: &Use) {
        ui::clear(slot);
        let end = gtk::Box::builder().spacing(px(10)).build();
        end.append(&ui::label(&space::size(u.bytes), "set-fact"));
        let arrow = Icon::new("down", px(18));
        arrow.add_css_class("set-dim");
        end.append(&arrow);
        let line = row(Some(k.icon()), k.title(), "", Some(end.upcast_ref()));
        let parts = page();
        parts.add_css_class("set-tight");
        parts.set_margin_start(px(34));
        parts.set_margin_bottom(px(8));
        for p in u.parts.iter().take(MOST) {
            parts.append(&piece(p));
        }
        if u.parts.len() > MOST {
            let rest = u.parts.iter().skip(MOST).map(|p| p.bytes).sum();
            parts.append(&piece(&Part { name: tf!("Mais {}", u.parts.len() - MOST), bytes: rest, open: None }));
        }
        if k == Kind::Apps {
            let title = tr("Ver todos e desinstalar");
            let app = Rc::downgrade(&self.app);
            let line = row(None, title, "", Some(pieces::dim_icon("next").upcast_ref()));
            parts.append(&pieces::action(&line, title, move || app.upgrade().iter().for_each(|a| a.go("aplicativos"))));
        }
        let show = move |on: bool, parts: &gtk::Box, arrow: &Icon| {
            parts.set_visible(on);
            arrow.set(if on { "up" } else { "down" });
        };
        show(self.open.get() == Some(k), &parts, &arrow);
        let (me, p) = (Rc::downgrade(self), parts.clone());
        let b = pieces::action(&line, &format!("{}, {}", k.title(), space::size(u.bytes)), move || {
            let on = !p.is_visible();
            show(on, &p, &arrow);
            if let Some(me) = me.upgrade() {
                me.open.set(on.then_some(k));
            }
        });
        slot.append(&b);
        slot.append(&parts);
    }

    fn fill_trash(self: &Rc<Self>, u: &Use) {
        ui::clear(&self.trash);
        // A soma é só da pasta pessoal; a lista tem também as lixeiras dos outros discos.
        let all = space::trash();
        if all.is_empty() {
            return;
        }
        let b = gtk::Button::builder().label(tr("Esvaziar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
        let end = gtk::Box::builder().spacing(px(8)).build();
        if gio::AppInfo::default_for_type("inode/directory", false).is_some() {
            let open = ui::icon_button("folder", px(18), tr("Abrir a lixeira"), "round");
            open.connect_clicked(|_| apps::open_uri("trash:///"));
            end.append(&open);
        }
        end.append(&b);
        let count = if all.len() == 1 { tr("1 item").into() } else { tf!("{} itens", all.len()) };
        let detail = if u.bytes > 0 { format!("{}, {count}", space::size(u.bytes)) } else { count };
        let line = row(Some("trash"), tr("Lixeira"), &detail, Some(end.upcast_ref()));
        let card = Card::new();
        card.0.set_margin_top(px(14));
        card.add(&line);
        self.trash.append(&card.0);
        let me = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            let (me, all, line) = (me.clone(), all.clone(), line.clone());
            glib::spawn_future_local(async move {
                let (names, items): (Vec<String>, Vec<space::TrashItem>) = all.into_iter().unzip();
                let lines = [tr("Isto apaga de vez e não dá para desfazer.").to_string()];
                if !dialog::ask("wind-limpar", "trash", tr("Esvaziar a lixeira?"), &lines, &names, tr("Esvaziar")).await {
                    return;
                }
                let done = gio::spawn_blocking(move || space::empty_trash(&items)).await;
                match (done.unwrap_or_else(|_| Err(tr("Não deu certo.").into())), me.upgrade()) {
                    (Ok(()), Some(me)) => me.fill(),
                    (Err(e), _) => say(&line, &e),
                    _ => {}
                }
            });
        });
    }

    fn look(self: &Rc<Self>) {
        let me = Rc::downgrade(self);
        self.button.set_sensitive(false);
        glib::spawn_future_local(async move {
            let Ok(found) = gio::spawn_blocking(clean::find).await else { return };
            let Some(me) = me.upgrade() else { return };
            let bytes: u64 = found.iter().map(|f| f.bytes).sum();
            say(
                &me.clean,
                &match (found.len(), space::size(bytes)) {
                    (0, _) => tr("Nada para limpar agora.").to_string(),
                    (_, s) if s.is_empty() => tr("Há peças sem uso para tirar.").into(),
                    (_, s) => tf!("{} que o sistema não precisa mais.", s),
                },
            );
            me.button.set_sensitive(!found.is_empty());
            *me.found.borrow_mut() = found;
        });
    }

    /// Mostra cada coisa que sai, com uma caixa de marcar.
    async fn ask(self: &Rc<Self>) {
        let found = self.found.borrow().clone();
        let middle = page();
        middle.set_spacing(px(14));
        let boxes: Vec<gtk::CheckButton> = found
            .iter()
            .map(|f| {
                let size = space::size(f.bytes);
                let title = if size.is_empty() { f.title.to_string() } else { format!("{}, {size}", f.title) };
                let c = wind_ui::dialog::option(&middle, &title, &f.detail, true, &[]);
                c.set_tooltip_text(Some(&f.list.iter().take(12).cloned().collect::<Vec<_>>().join("\n")));
                c
            })
            .collect();
        let lines = [tr("Seus arquivos não entram aqui.").to_string()];
        let d = Dialog::new("wind-limpar", "clean", tr("Limpar o sistema?"), &lines, Some(middle.upcast_ref()), tr("Limpar"));
        // O botão diz quanto vai sair, com o que está marcado.
        let (yes, all, marks) = (d.yes.clone(), found.clone(), boxes.clone());
        let count = Rc::new(move || {
            let on: Vec<&Found> = all.iter().zip(&marks).filter(|(_, c)| c.is_active()).map(|(f, _)| f).collect();
            let size = space::size(on.iter().map(|f| f.bytes).sum());
            yes.set_label(&if size.is_empty() { tr("Limpar").to_string() } else { tf!("Limpar {}", size) });
            yes.set_sensitive(!on.is_empty());
        });
        count();
        for b in &boxes {
            let count = count.clone();
            b.connect_toggled(move |_| count());
        }
        if !d.answer().await {
            return;
        }
        let chosen: Vec<clean::What> = found.iter().zip(&boxes).filter(|(_, c)| c.is_active()).map(|(f, _)| f.what).collect();
        self.button.set_sensitive(false);
        say(&self.clean, tr("Limpando…"));
        match clean::go(&chosen).await {
            Err(e) if !e.is_empty() => {
                say(&self.clean, &e);
                self.button.set_sensitive(true);
            }
            _ => self.fill(),
        }
    }

    /// Quanto o Wind OS guarda para ele. A escolha pede a senha, e volta ao que era se ela não vier.
    fn reserve(self: &Rc<Self>, r: space::Reserve) -> gtk::Box {
        let slot = page();
        let (list, now) = (r.opcoes.clone(), r.bytes);
        let options = move || list.iter().map(|b| (space::round(*b), *b == now)).collect();
        let (me, s, all) = (self.clone(), slot.downgrade(), r.opcoes.clone());
        let detail = if r.guardado > 0 {
            tr("Se o disco encher, ele usa isto para continuar abrindo.")
        } else {
            tr("O disco encheu e ele precisou usar. Libere espaço, que ele volta a guardar.")
        };
        let title = tr("Espaço guardado para o sistema");
        let line = pieces::choice_with(Some("shield"), title, detail, &space::round(now), options, move |i| {
            let (Some(slot), bytes) = (s.upgrade(), all[i]) else { return };
            if bytes == now {
                return;
            }
            let me = me.clone();
            glib::spawn_future_local(async move {
                slot.set_sensitive(false);
                let done = crate::system::run(&["reserva", &bytes.to_string()]).await;
                let new = me.reserve(space::Reserve::load().unwrap_or_default());
                complain(&new, &done);
                ui::clear(&slot);
                slot.append(&new);
                slot.set_sensitive(true);
                if done.is_ok() {
                    ui::clear(&me.disks);
                    me.fill();
                }
            });
        });
        slot.append(&line);
        slot
    }

    /// O swap no disco, e quanto dele e da memória comprimida está em uso.
    fn fill_memory(self: &Rc<Self>, done: &Result<(), String>) {
        ui::clear(&self.memory);
        let (now, possible) = (swap::now(), swap::possible());
        if !possible && now == swap::Now::default() {
            return;
        }
        let title = head(tr("Memória"));
        title.set_margin_top(px(22));
        self.memory.append(&title);
        let card = Card::new();
        if possible {
            card.add(&self.swap(done));
        }
        let meters = [(tr("Comprimida, em uso"), now.zram), (tr("No disco, em uso"), now.file)].map(|(name, u)| {
            let u = u?;
            let (line, bar) = meter("chip", name);
            card.add(&line);
            show_use(&line, &bar, &u);
            Some((line, bar))
        });
        self.memory.append(&card.0);
        // Só com a página na tela. Sem nada para mostrar, nem isso.
        if meters.iter().all(Option::is_none) {
            return;
        }
        let card = card.0.downgrade();
        glib::timeout_add_seconds_local(2, move || {
            if !card.upgrade().is_some_and(|c| c.is_mapped()) {
                return glib::ControlFlow::Break;
            }
            let now = swap::now();
            for (m, u) in meters.iter().zip([now.zram, now.file]) {
                if let (Some((line, bar)), Some(u)) = (m, u) {
                    show_use(line, bar, &u);
                }
            }
            glib::ControlFlow::Continue
        });
    }

    fn swap(self: &Rc<Self>, done: &Result<(), String>) -> gtk::Box {
        let (now, on) = (swap::chosen(), swap::now().file.is_some());
        let sizes = space::root().map(|d| swap::sizes(d.free, d.total, now)).unwrap_or_default();
        let all: Vec<Option<u64>> = std::iter::once(None).chain(sizes.into_iter().map(Some)).collect();
        let name = |s: &Option<u64>| s.map_or_else(|| tr("Desligado").to_string(), |g| space::round(g << 30));
        let detail = match (now, on) {
            (Some(_), false) => tr("O arquivo está no disco, mas parado. Escolha de novo para ligar, ou desligue para apagar."),
            _ if all.len() == 1 => tr("Não há espaço livre no disco para isso."),
            _ => tr("Um arquivo que entra em uso quando a memória enche."),
        };
        let slot = page();
        let list = all.clone();
        let options = move || list.iter().map(|s| (name(s), *s == now)).collect();
        let (me, s) = (self.clone(), slot.downgrade());
        let line = pieces::choice_with(Some("disk"), tr("Swap no disco"), detail, &name(&now), options, move |i| {
            let (Some(slot), size) = (s.upgrade(), all[i]) else { return };
            if size == now && (on || now.is_none()) {
                return;
            }
            let me = me.clone();
            glib::spawn_future_local(async move {
                slot.set_sensitive(false);
                let size = size.map_or("nao".to_string(), |g| g.to_string());
                let done = crate::system::run(&["swap", &size]).await;
                if done.is_ok() {
                    me.fill();
                }
                me.fill_memory(&done);
            });
        });
        slot.append(&line);
        complain(&slot, done);
        slot
    }

    /// De quanto em quanto tempo limpar. A senha é pedida só ao escolher, nunca quando a limpeza roda.
    fn automatic(self: &Rc<Self>, now: Every) -> gtk::Box {
        let detail = match clean::last() {
            Some((at, bytes)) if now != Every::Never => {
                let day = glib::DateTime::from_unix_local(at).ok().map(|d| crate::clock::day_and_time(&d)).unwrap_or_default();
                match space::size(bytes) {
                    s if s.is_empty() => tf!("A última foi em {}.", day),
                    s => tf!("A última foi em {} e liberou {}.", day, s),
                }
            }
            _ => tr("Pede a senha só ao escolher, e espera se houver um jogo aberto.").to_string(),
        };
        let slot = page();
        let options = move || Every::ALL.iter().map(|e| (e.name().to_string(), *e == now)).collect();
        let (me, s) = (self.clone(), slot.downgrade());
        let line = pieces::choice_with(Some("clock"), tr("Limpar sozinho"), &detail, now.name(), options, move |i| {
            let (Some(slot), me) = (s.upgrade(), me.clone()) else { return };
            glib::spawn_future_local(async move {
                slot.set_sensitive(false);
                let done = clean::set_automatic(Every::ALL[i]).await;
                let new = me.automatic(clean::automatic().unwrap_or(Every::Never));
                complain(&new, &done);
                ui::clear(&slot);
                slot.append(&new);
                slot.set_sensitive(true);
            });
        });
        slot.append(&line);
        slot
    }
}

/// Mostra na linha nova por que o pedido não valeu.
fn complain(new: &gtk::Box, done: &Result<(), String>) {
    if let (Err(e), Some(row)) = (done, pieces::find::<gtk::Button>(new.upcast_ref()).and_then(|b| b.child()).and_downcast())
        && !e.is_empty()
    {
        say(&row, e);
    }
}

fn disk(d: &space::Disk) -> gtk::Box {
    let (line, bar) = meter("disk", &d.name());
    say(&line, &tf!("{} livres de {}", space::size(d.free), space::size(d.total)));
    bar.set_fraction(d.used());
    if d.used() > 0.9 {
        bar.add_css_class("full");
    }
    line
}

fn show_use(line: &gtk::Box, bar: &gtk::ProgressBar, u: &swap::Use) {
    let used = if u.used == 0 { "0".into() } else { space::size(u.used) };
    // O kernel desconta uma página do tamanho pedido.
    say(line, &tf!("{} de {}", used, space::round((u.total + 4096) & !((1 << 20) - 1))));
    bar.set_fraction(u.used as f64 / u.total.max(1) as f64);
}

/// Uma linha com uma barra embaixo do texto.
fn meter(icon: &str, name: &str) -> (gtk::Box, gtk::ProgressBar) {
    let line = row(Some(icon), name, " ", None);
    let bar = gtk::ProgressBar::builder().css_classes(["set-progress"]).build();
    // A barra fica embaixo do texto da linha.
    if let Some(texts) = line.last_child().and_downcast::<gtk::Box>() {
        texts.append(&bar);
    }
    line.add_css_class("set-item");
    (line, bar)
}

/// Um pedaço: tocar abre a pasta no aplicativo de arquivos.
fn piece(p: &Part) -> gtk::Widget {
    let end = gtk::Box::builder().spacing(px(10)).build();
    end.append(&ui::label(&space::size(p.bytes), "set-fact"));
    let line = row(None, &p.name, "", Some(end.upcast_ref()));
    let Some(open) = p.open.clone() else { return line.upcast() };
    end.append(&pieces::dim_icon("folder"));
    pieces::action(&line, &tf!("Abrir {}", p.name), move || {
        if open.is_dir() { apps::open_uri(&gio::File::for_path(&open).uri()) } else { apps::show_in_folder(&open) }
    })
    .upcast()
}
