//! App de configurações. Roda em processo próprio e termina quando a janela fecha.
//!
//! Cada mudança é gravada no `wind.conf` e vale na hora: a interface recebe um pedido para ler o arquivo de novo.
//! Para criar uma página, faça um módulo com `build` e ponha uma linha em `PAGES`.

mod about;
mod access;
mod apps;
mod datetime;
mod dock;
mod energy;
mod flatpaks;
pub mod find;
mod games;
mod health;
mod input;
mod keys;
mod look;
mod me;
mod menu;
mod online;
mod phone;
mod printers;
pub mod restore;
mod screen;
mod security;
mod sound;
mod startup;
mod storage;
mod updates;
mod windows;

use wind_ui::clamp::Clamp;
use wind_ui::pieces;
pub use wind_ui::pieces::{
    Card, Options, action, card_choice, choice, choice_with, find, head, more, page, parts, parts_from, row, say, slider, switch,
    switch_with, walk,
};
use wind_ui::window::{self, Controls, Titlebar};

use crate::config::{self, Config};
use crate::i18n::tr;
use crate::icon::Icon;
use crate::icons;
use crate::preferences::{self, Change, Journal};
use crate::ui::{self, px};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

const ID: &str = "io.github.elias001011.Wind.Configuracoes";

struct Entry {
    id: &'static str,
    icon: &'static str,
    title: &'static str,
    build: fn(&Rc<App>) -> gtk::Widget,
}

/// Páginas, na ordem da barra lateral. São montadas só quando aparecem.
const PAGES: [Entry; 20] = [
    Entry { id: "aparencia", icon: "palette", title: "Aparência", build: look::build },
    Entry { id: "dock", icon: "dock", title: "Dock", build: dock::build },
    Entry { id: "menu", icon: "grid", title: "Menu iniciar", build: menu::build },
    Entry { id: "janelas", icon: "window", title: "Janelas e áreas", build: windows::build },
    Entry { id: "tela", icon: "monitor", title: "Tela", build: screen::build },
    Entry { id: "som", icon: "volume", title: "Som", build: sound::build },
    Entry { id: "energia", icon: "energy", title: "Energia", build: energy::build },
    Entry { id: "hora", icon: "clock", title: "Data, hora e idioma", build: datetime::build },
    Entry { id: "teclado", icon: "keyboard", title: "Teclado e mouse", build: input::build },
    Entry { id: "acessibilidade", icon: "access", title: "Acessibilidade", build: access::build },
    Entry { id: "aplicativos", icon: "app", title: "Aplicativos", build: apps::build },
    Entry { id: "jogos", icon: "gamepad", title: "Jogos", build: games::build },
    Entry { id: "contas", icon: "user", title: "Contas", build: online::build },
    Entry { id: "impressoras", icon: "printer", title: "Impressoras", build: printers::build },
    Entry { id: "celular", icon: "phone", title: "Celular", build: phone::build },
    Entry { id: "seguranca", icon: "shield", title: "Segurança", build: security::build },
    Entry { id: "armazenamento", icon: "disk", title: "Armazenamento", build: storage::build },
    Entry { id: "restauracao", icon: "history", title: "Restauração", build: restore::build },
    Entry { id: "atualizacoes", icon: "restart", title: "Atualizações", build: updates::build },
    Entry { id: "sobre", icon: "info", title: "Sobre", build: about::build },
];

pub struct App {
    pub config: Config,
    pub window: gtk::ApplicationWindow,
    title: gtk::Label,
    undo_button: gtk::Button,
    undo_note: gtk::Label,
    history: RefCell<BTreeMap<String, Journal>>,
    notes: RefCell<BTreeMap<String, String>>,
    titlebar: Titlebar,
    nav: gtk::ListBox,
    stack: gtk::Stack,
    badge: gtk::Label,
    /// A parte de Teclado e mouse que abre primeiro, quando alguém pediu os atalhos.
    pub to_keys: Cell<bool>,
    /// Tema de ícones do sistema. Guardado porque o aviso de mudança para quando ele some.
    icons: Option<gio::Settings>,
}

pub fn run(page: Option<String>) -> glib::ExitCode {
    ui::own_env();
    glib::set_prgname(Some(ID));
    let app = gtk::Application::builder().application_id(ID).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    let open: Rc<RefCell<Option<Rc<App>>>> = Rc::default();
    // Pedir outra página com o app aberto só troca de página.
    app.connect_command_line(move |app, line| {
        let page = line.arguments().get(1).map(|a| a.to_string_lossy().into_owned());
        let me = open.borrow_mut().get_or_insert_with(|| App::new(app)).clone();
        me.go(page.as_deref().unwrap_or_default());
        me.window.present();
        glib::ExitCode::SUCCESS
    });
    let args: Vec<String> = [Some(ID.to_string()), page].into_iter().flatten().collect();
    app.run_with_args(&args)
}

impl App {
    fn new(app: &gtk::Application) -> Rc<Self> {
        let config = Config::load();
        if let Some(d) = gtk::gdk::Display::default() {
            ui::style(&d, &config.get().look);
        }
        let c = config.clone();
        let icons = icons::follow(move || c.get().look.clone());
        let window = window::new(app, tr("Configurações"), (px(980), px(720)));

        let root = gtk::Box::builder().build();
        let side = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["set-side"]).width_request(px(241)).build();
        side.set_margin_top(px(14));
        // As setas andam pela lista, e o Tab vai dela para a página aberta.
        let nav = gtk::ListBox::builder()
            .css_classes(["set-nav"])
            .selection_mode(gtk::SelectionMode::Browse)
            .tab_behavior(gtk::ListTabBehavior::Item)
            .build();
        let badge = gtk::Label::builder().css_classes(["set-badge"]).valign(gtk::Align::Center).visible(false).build();
        for p in &PAGES {
            let line = gtk::Box::builder().spacing(px(12)).build();
            line.append(&Icon::new(p.icon, px(20)));
            let l = ui::label(tr(p.title), "set-nav-text");
            l.set_hexpand(true);
            line.append(&l);
            if p.id == "atualizacoes" {
                line.append(&badge);
            }
            // Só com o KDE Connect instalado.
            let shown = p.id != "celular" || crate::phone::installed();
            nav.append(&gtk::ListBoxRow::builder().child(&line).visible(shown).build());
        }
        // Com o texto maior, a lista alarga em vez de cortar os nomes.
        side.append(
            &gtk::ScrolledWindow::builder()
                .overlay_scrolling(false)
                .child(&nav)
                .vexpand(true)
                .propagate_natural_width(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
        root.append(&side);
        root.append(&gtk::Box::builder().css_classes(["set-divider"]).build());

        let title = ui::label("", "set-page-title");
        title.set_hexpand(true);
        let undo_tip = tr("Desfazer alterações desta página");
        let undo_button = gtk::Button::builder()
            .label(tr("Desfazer"))
            .tooltip_text(undo_tip)
            .css_classes(["pill-button"])
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        undo_button.update_property(&[gtk::accessible::Property::Label(undo_tip)]);
        let heading = gtk::Box::builder().spacing(px(8)).build();
        heading.append(&title);
        heading.append(&undo_button);
        let undo_note = pieces::wrapped("", "set-note");
        undo_note.set_visible(false);
        let header = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        header.append(&heading);
        header.append(&undo_note);
        let stack = gtk::Stack::builder().vexpand(true).hexpand(true).build();
        let main = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        main.append(&Clamp::new(&header, px(window::COLUMN)));
        main.append(&stack);
        main.set_hexpand(true);
        root.append(&main);
        let titlebar = Titlebar::new(&window, Controls::All);
        window.set_child(Some(&root));

        let me = Rc::new(App {
            config,
            window,
            title,
            undo_button,
            undo_note,
            history: RefCell::default(),
            notes: RefCell::default(),
            titlebar,
            nav,
            stack,
            badge,
            to_keys: Cell::new(false),
            icons,
        });
        let weak = Rc::downgrade(&me);
        me.undo_button.connect_clicked(move |_| {
            if let Some(me) = weak.upgrade() {
                me.undo_current();
            }
        });
        me.place_buttons();
        let weak = Rc::downgrade(&me);
        me.nav.connect_row_selected(move |_, row| {
            if let (Some(me), Some(row)) = (weak.upgrade(), row) {
                me.show(&PAGES[row.index() as usize]);
                // Em tela pequena a lista rola. Só dá para medir depois que ela aparece.
                let frames = std::cell::Cell::new(0);
                row.add_tick_callback(move |row, _| {
                    frames.set(frames.get() + 1);
                    let view = row.ancestor(gtk::Viewport::static_type()).and_downcast::<gtk::Viewport>();
                    if frames.get() < 3 || !row.is_mapped() {
                        return if frames.get() < 60 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break };
                    }
                    view.iter().for_each(|v| v.scroll_to(row, None));
                    glib::ControlFlow::Break
                });
            }
        });
        me.window.add_controller(shortcuts(&me));
        me.set_badge(crate::updates::known().count());
        me
    }

    /// Os botões da janela ficam do mesmo lado que os das outras.
    fn place_buttons(&self) {
        let left = self.config.get().windows.left_buttons;
        self.titlebar.place(left);
    }

    /// Abre a página pelo nome; um nome desconhecido fica na atual.
    pub fn go(self: &Rc<Self>, id: &str) {
        // Nome antigo da página.
        let id = if id == "inicio" { "aplicativos" } else { id };
        let id = if id == "atalhos" {
            self.to_keys.set(true);
            // Montada de novo, a página abre na parte certa.
            if let Some(old) = self.stack.child_by_name("teclado") {
                self.stack.remove(&old);
            }
            "teclado"
        } else {
            id
        };
        let at = PAGES.iter().position(|p| p.id == id);
        if at.is_none() && self.nav.selected_row().is_some() {
            return;
        }
        let row = self.nav.row_at_index(at.unwrap_or(0) as i32);
        self.nav.select_row(row.as_ref());
        // Já escolhida, a lista não avisa, e a página pode ter acabado de sair.
        if self.stack.child_by_name(PAGES[at.unwrap_or(0)].id).is_none() {
            self.show(&PAGES[at.unwrap_or(0)]);
        }
        if let Some(r) = row {
            r.grab_focus();
        }
    }

    fn show(self: &Rc<Self>, p: &Entry) {
        // Estas mostram só o que o computador tem, e um aparelho pode ter chegado ou saído.
        if ["energia", "teclado", "jogos"].contains(&p.id)
            && self.stack.visible_child_name().is_none_or(|v| v != p.id)
            && let Some(old) = self.stack.child_by_name(p.id)
        {
            self.stack.remove(&old);
        }
        if self.stack.child_by_name(p.id).is_none() {
            let page = (p.build)(self);
            self.stack.add_named(&window::scroll(&page), Some(p.id));
        }
        self.stack.set_visible_child_name(p.id);
        self.title.set_label(tr(p.title));
        self.show_undo();
    }

    pub fn set_badge(&self, n: usize) {
        self.badge.set_label(&n.to_string());
        self.badge.set_visible(n > 0);
    }

    /// As outras páginas são montadas de novo quando forem abertas, com os valores que estão valendo.
    fn refresh(&self) {
        self.reload();
        let shown = self.stack.visible_child();
        let mut next = self.stack.first_child();
        while let Some(page) = next {
            next = page.next_sibling();
            if Some(&page) != shown.as_ref() {
                self.stack.remove(&page);
            }
        }
    }

    /// Grava uma preferência e aplica na hora. Só as preferências locais
    /// reversíveis entram no histórico desta abertura das Configurações.
    pub fn save(self: &Rc<Self>, group: &str, key: &str, value: &str) {
        if let Some(page) = preferences::page_of(group, key) {
            self.edit_local(page, |file| file.set_string(group, key, value));
        } else {
            config::save(group, key, value);
            self.reload();
        }
    }

    /// Uma mudança composta (atalho, tema, cidade…) é um só pedido.
    pub fn edit_local(self: &Rc<Self>, page: &str, edit: impl FnOnce(&glib::KeyFile)) -> bool {
        match preferences::edit(&config::path(), |file| {
            edit(file);
            Ok(())
        }) {
            Ok(changes) => {
                self.record(page, changes);
                self.reload();
                true
            }
            Err(error) => {
                self.notes.borrow_mut().insert(page.into(), error);
                self.show_undo();
                self.reload();
                // O controle pode ter mostrado um valor que não foi aceito.
                let me = self.clone();
                let page = page.to_string();
                glib::idle_add_local_once(move || me.rebuild_current(&page));
                false
            }
        }
    }

    pub fn record_import(&self, changes: Vec<Change>) {
        self.record("sobre", changes);
        self.refresh();
    }

    fn record(&self, page: &str, changes: Vec<Change>) {
        if !changes.is_empty() {
            self.history.borrow_mut().entry(page.to_string()).or_default().record(changes);
            self.notes.borrow_mut().remove(page);
        }
        self.show_undo();
    }

    fn show_undo(&self) {
        let page = self.stack.visible_child_name().unwrap_or_default();
        self.undo_button.set_visible(self.history.borrow().get(page.as_str()).is_some_and(|j| !j.is_empty()));
        let notes = self.notes.borrow();
        let note = notes.get(page.as_str()).map(String::as_str).unwrap_or("");
        self.undo_note.set_label(note);
        self.undo_note.set_visible(!note.is_empty());
    }

    fn rebuild_current(self: &Rc<Self>, page: &str) {
        if self.stack.visible_child_name().as_deref() != Some(page) {
            return;
        }
        if let Some(p) = PAGES.iter().find(|p| p.id == page) {
            if let Some(old) = self.stack.child_by_name(page) {
                self.stack.remove(&old);
            }
            self.show(p);
        }
    }

    fn undo_current(self: &Rc<Self>) {
        let Some(page) = self.stack.visible_child_name().map(|p| p.to_string()) else { return };
        let Some(journal) = self.history.borrow().get(&page).cloned() else { return };
        match journal.undo(&config::path()) {
            Ok(()) => {
                self.history.borrow_mut().remove(&page);
                self.notes.borrow_mut().insert(page.clone(), tr("Alterações desta página desfeitas.").into());
                self.refresh();
                self.rebuild_current(&page);
                self.stack.child_focus(gtk::DirectionType::TabForward);
            }
            Err(error) => {
                self.notes.borrow_mut().insert(page, error);
                self.show_undo();
            }
        }
    }

    pub fn reload(&self) {
        let before = self.config.get().look.clone();
        self.config.reload();
        self.place_buttons();
        let look = self.config.get().look.clone();
        if look != before {
            ui::recolor(&look);
            if let Some(s) = &self.icons {
                icons::apply(s, &self.config.get().look);
            }
        }
        crate::tell("recarregar");
    }
}

/// Ctrl + W e Ctrl + Q fecham; Ctrl + 1 a 9 trocam de página; F6 troca entre lista e conteúdo.
fn shortcuts(app: &Rc<App>) -> gtk::ShortcutController {
    let all = gtk::ShortcutController::new();
    all.set_scope(gtk::ShortcutScope::Global);
    let add = |keys: &str, f: Box<dyn Fn(&Rc<App>)>| {
        let app = Rc::downgrade(app);
        let action = gtk::CallbackAction::new(move |_, _| {
            if let Some(a) = app.upgrade() {
                f(&a);
            }
            glib::Propagation::Stop
        });
        all.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string(keys), Some(action)));
    };
    add("<Control>w|<Control>q", Box::new(|a| a.window.close()));
    add(
        "F6",
        Box::new(|a| {
            let in_list =
                GtkWindowExt::focus(&a.window).is_some_and(|f| f == a.nav.clone().upcast::<gtk::Widget>() || f.is_ancestor(&a.nav));
            if in_list {
                a.stack.child_focus(gtk::DirectionType::TabForward);
            } else if let Some(row) = a.nav.selected_row() {
                row.grab_focus();
            }
        }),
    );
    for (i, p) in PAGES.iter().enumerate().take(9) {
        add(&format!("<Control>{}", i + 1), Box::new(|a| a.go(p.id)));
    }
    all
}

// Peças das páginas.

/// Chave que grava sim ou não em uma preferência.
pub fn toggle(app: &Rc<App>, icon: &str, title: &str, detail: &str, on: bool, group: &'static str, key: &'static str) -> gtk::Box {
    let a = app.clone();
    switch_with(Some(icon), title, detail, on, move |on| a.save(group, key, if on { "true" } else { "false" }))
}

/// Chave de uma função que usa um programa à parte. Se ele faltar, é baixado antes de ligar, com a senha.
#[allow(clippy::too_many_arguments)]
pub fn extra(
    app: &Rc<App>,
    icon: &str,
    title: &str,
    detail: &str,
    on: bool,
    program: &'static str,
    package: &'static str,
    group: &'static str,
    key: &'static str,
    changed: impl Fn(bool) + 'static,
) -> gtk::Box {
    let a = app.clone();
    let line: Rc<glib::WeakRef<gtk::Box>> = Rc::default();
    let (l, normal) = (line.clone(), detail.to_string());
    let changed = Rc::new(changed);
    let out = switch_with(Some(icon), title, if detail.is_empty() { " " } else { detail }, on, move |on| {
        let save = |on: bool| a.save(group, key, if on { "true" } else { "false" });
        if !on || crate::system::has(program) {
            save(on);
            return changed(on);
        }
        let Some(line) = l.upgrade() else { return };
        let (a, changed, normal) = (a.clone(), changed.clone(), normal.clone());
        glib::spawn_future_local(async move {
            line.set_sensitive(false);
            say(&line, tr("Baixando o que falta. A senha é pedida uma vez."));
            let done = crate::system::run(&["instalar", package]).await;
            line.set_sensitive(true);
            match done {
                Ok(()) => {
                    say(&line, &normal);
                    a.save(group, key, "true");
                    changed(true);
                }
                Err(e) => {
                    say(&line, if e.is_empty() { &normal } else { &e });
                    // Volta a chave sem repetir o pedido.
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

/// Lista de opções que grava a escolhida em uma preferência.
pub fn pick<T: Copy + PartialEq + 'static>(
    app: &Rc<App>,
    icon: &str,
    title: &str,
    all: &'static [(T, &'static str, &'static str)],
    now: T,
    group: &'static str,
    key: &'static str,
) -> gtk::Button {
    let a = app.clone();
    pieces::pick(icon, title, all, now, move |v| a.save(group, key, v))
}

/// Linha com barra e o valor ao lado. Grava quando a mão para.
#[allow(clippy::too_many_arguments)]
pub fn range(
    app: &Rc<App>,
    icon: &str,
    title: &str,
    now: i32,
    between: std::ops::RangeInclusive<i32>,
    step: i32,
    show: impl Fn(i32) -> String + 'static,
    group: &'static str,
    key: &'static str,
) -> gtk::Box {
    let a = app.clone();
    let line = pieces::range(icon, title, now, between, step, show, move |v| a.save(group, key, &v.to_string()));
    if let Some(normal) = factory_range(group, key)
        && let Some(scale) = find::<gtk::Scale>(line.upcast_ref())
    {
        pieces::mark_default(&scale, normal as f64);
    }
    line
}

/// Valores de fábrica, os mesmos usados quando falta a preferência no arquivo.
fn factory_range(group: &str, key: &str) -> Option<i32> {
    use crate::config::{Bar, Input};
    Some(match (group, key) {
        ("dock", "tamanho") => Bar::default().size,
        ("dock", "transparencia") => Bar::default().clear,
        ("teclado e mouse", "repeticao_velocidade") => Input::default().repeat_rate,
        ("teclado e mouse", "repeticao_espera") => Input::default().repeat_delay,
        ("teclado e mouse", "touchpad_rolagem_velocidade") => Input::default().scroll,
        ("teclado e mouse", "clique_duplo") => Input::default().double_click,
        ("luz_noturna", "cor") => 4000,
        ("janelas", "espaco") => 0,
        _ => return None,
    })
}
