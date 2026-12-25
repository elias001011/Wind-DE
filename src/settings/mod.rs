//! App de configurações. Roda em processo próprio e termina quando a janela fecha.
//!
//! Cada mudança é gravada no `wind.conf` e vale na hora: a interface recebe um pedido para ler o arquivo de novo.
//! Para criar uma página, faça um módulo com `build` e ponha uma linha em `PAGES`.

mod about;
mod access;
mod apps;
mod dock;
mod energy;
mod input;
mod keys;
mod look;
mod menu;
mod online;
mod restore;
mod screen;
mod sound;
mod startup;
mod storage;
mod updates;
mod windows;

pub use look::dots;

use crate::clamp::Clamp;
use crate::config::{self, Config};
use crate::i18n::tr;
use crate::icon::Icon;
use crate::ui::{self, px};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const ID: &str = "io.github.elias001011.Wind.Configuracoes";
/// Largura máxima do conteúdo, para nada ficar esticado em telas largas.
const COLUMN: i32 = 600;

struct Entry {
    id: &'static str,
    icon: &'static str,
    title: &'static str,
    build: fn(&Rc<App>) -> gtk::Widget,
}

/// Páginas, na ordem da barra lateral. São montadas só quando aparecem.
const PAGES: [Entry; 15] = [
    Entry { id: "aparencia", icon: "palette", title: "Aparência", build: look::build },
    Entry { id: "dock", icon: "dock", title: "Dock", build: dock::build },
    Entry { id: "menu", icon: "grid", title: "Menu iniciar", build: menu::build },
    Entry { id: "janelas", icon: "window", title: "Janelas e áreas", build: windows::build },
    Entry { id: "tela", icon: "monitor", title: "Tela", build: screen::build },
    Entry { id: "som", icon: "volume", title: "Som", build: sound::build },
    Entry { id: "energia", icon: "energy", title: "Energia", build: energy::build },
    Entry { id: "teclado", icon: "keyboard", title: "Teclado e mouse", build: input::build },
    Entry { id: "acessibilidade", icon: "access", title: "Acessibilidade", build: access::build },
    Entry { id: "aplicativos", icon: "app", title: "Aplicativos", build: apps::build },
    Entry { id: "contas", icon: "cloud", title: "Contas", build: online::build },
    Entry { id: "armazenamento", icon: "disk", title: "Armazenamento", build: storage::build },
    Entry { id: "restauracao", icon: "history", title: "Restauração", build: restore::build },
    Entry { id: "atualizacoes", icon: "restart", title: "Atualizações", build: updates::build },
    Entry { id: "sobre", icon: "info", title: "Sobre", build: about::build },
];

pub struct App {
    pub config: Config,
    pub window: gtk::ApplicationWindow,
    title: gtk::Label,
    /// O nome no alto da barra lateral, que dá lugar aos botões da janela quando eles ficam à esquerda.
    name: gtk::Label,
    buttons: gtk::Box,
    nav: gtk::ListBox,
    stack: gtk::Stack,
    badge: gtk::Label,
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
        let window = gtk::ApplicationWindow::builder().application(app).css_classes(["wind-popup", "wind-settings"]).build();
        window.set_title(Some(tr("Configurações")));
        ui::style(&WidgetExt::display(&window), &config.get().look);
        let icons = crate::follow_icon_theme(&config);
        let (w, h) = ui::screen().unwrap_or((1920, 1080));
        // O tamanho inclui a margem da sombra: 40 px em cada sentido.
        window.set_default_size((px(980) + 40).min(w), (px(720) + 40).min(h - 90));
        // Barra de título vazia: os botões da janela fazem parte do conteúdo.
        window.set_titlebar(Some(&gtk::Box::builder().visible(false).build()));

        let root = gtk::Box::builder().build();
        let side = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["set-side"]).width_request(px(241)).build();
        let name = ui::label(tr("Configurações"), "set-name");
        side.append(&gtk::WindowHandle::builder().child(&name).build());
        let nav = gtk::ListBox::builder().css_classes(["set-nav"]).selection_mode(gtk::SelectionMode::Browse).build();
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
            nav.append(&gtk::ListBoxRow::builder().child(&line).build());
        }
        side.append(&gtk::ScrolledWindow::builder().child(&nav).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());
        root.append(&side);
        root.append(&gtk::Box::builder().css_classes(["set-divider"]).build());

        let title = ui::label("", "set-title");
        let stack = gtk::Stack::builder().vexpand(true).hexpand(true).build();
        let main = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        main.append(&gtk::WindowHandle::builder().child(&Clamp::new(&title, px(COLUMN))).build());
        main.append(&stack);
        main.set_hexpand(true);
        root.append(&main);
        let buttons = window_buttons(&window);
        let over = gtk::Overlay::builder().child(&root).build();
        over.add_overlay(&buttons);
        window.set_child(Some(&over));

        let me = Rc::new(App { config, window, title, name, buttons, nav, stack, badge, icons });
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
        self.name.set_opacity(if left { 0.0 } else { 1.0 });
        self.buttons.set_halign(if left { gtk::Align::Start } else { gtk::Align::End });
        // Fechar fica sempre na ponta.
        let first = self.buttons.first_child().filter(|b| b.tooltip_text().is_some_and(|t| t == tr("Fechar")));
        match (left, first) {
            (true, None) => self.buttons.last_child().iter().for_each(|b| self.buttons.reorder_child_after(b, gtk::Widget::NONE)),
            (false, Some(b)) => self.buttons.reorder_child_after(&b, self.buttons.last_child().as_ref()),
            _ => {}
        }
    }

    /// Abre a página pelo nome; um nome desconhecido fica na atual.
    fn go(&self, id: &str) {
        // Nome antigo da página.
        let id = if id == "inicio" { "aplicativos" } else { id };
        let at = PAGES.iter().position(|p| p.id == id);
        if at.is_none() && self.nav.selected_row().is_some() {
            return;
        }
        let row = self.nav.row_at_index(at.unwrap_or(0) as i32);
        self.nav.select_row(row.as_ref());
        if let Some(r) = row {
            r.grab_focus();
        }
    }

    fn show(self: &Rc<Self>, p: &Entry) {
        // Estas mostram só o que o computador tem, e um aparelho pode ter chegado ou saído.
        if ["energia", "teclado"].contains(&p.id)
            && self.stack.visible_child_name().is_none_or(|v| v != p.id)
            && let Some(old) = self.stack.child_by_name(p.id)
        {
            self.stack.remove(&old);
        }
        if self.stack.child_by_name(p.id).is_none() {
            let page = (p.build)(self);
            page.add_css_class("set-page");
            page.set_valign(gtk::Align::Start);
            let scroll =
                gtk::ScrolledWindow::builder().child(&Clamp::new(&page, px(COLUMN))).hscrollbar_policy(gtk::PolicyType::Never).build();
            self.stack.add_named(&scroll, Some(p.id));
        }
        self.stack.set_visible_child_name(p.id);
        self.title.set_label(tr(p.title));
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

    /// Grava uma preferência e aplica na hora.
    pub fn save(&self, group: &str, key: &str, value: &str) {
        config::save(group, key, value);
        self.reload();
    }

    pub fn reload(&self) {
        let before = self.config.get().look.clone();
        self.config.reload();
        self.place_buttons();
        let look = self.config.get().look.clone();
        if look != before {
            ui::recolor(&look);
            if let Some(s) = &self.icons {
                crate::apply_icon_theme(s, &self.config);
            }
        }
        crate::tell("recarregar");
    }
}

/// Ctrl + W e Ctrl + Q fecham; Ctrl + 1 a 9 trocam de página.
fn shortcuts(app: &Rc<App>) -> gtk::ShortcutController {
    let all = gtk::ShortcutController::new();
    all.set_scope(gtk::ShortcutScope::Global);
    let add = |keys: &str, f: Box<dyn Fn(&App)>| {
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
    for (i, p) in PAGES.iter().enumerate().take(9) {
        add(&format!("<Control>{}", i + 1), Box::new(|a| a.go(p.id)));
    }
    all
}

fn window_buttons(w: &gtk::ApplicationWindow) -> gtk::Box {
    let b = gtk::Box::builder().css_classes(["set-buttons"]).valign(gtk::Align::Start).build();
    let add = |icon: &str, tip: &str, f: fn(&gtk::ApplicationWindow)| {
        let button = ui::icon_button(icon, px(18), tip, "set-window");
        button.set_focus_on_click(false);
        let w = w.downgrade();
        button.connect_clicked(move |_| {
            if let Some(w) = w.upgrade() {
                f(&w);
            }
        });
        b.append(&button);
    };
    add("minus", tr("Minimizar"), |w| w.minimize());
    add("square", tr("Maximizar"), |w| if w.is_maximized() { w.unmaximize() } else { w.maximize() });
    add("close", tr("Fechar"), |w| w.close());
    b
}

// Peças das páginas.

/// Partes de uma página, uma de cada vez, escolhidas no alto. Cada uma é montada quando aparece.
pub fn parts(all: Vec<(&'static str, Box<dyn Fn() -> gtk::Widget>)>) -> gtk::Box {
    let root = page();
    let bar = gtk::Box::builder().css_classes(["set-segments"]).homogeneous(true).margin_bottom(px(18)).build();
    let body = page();
    root.append(&bar);
    root.append(&body);
    let mut first: Option<gtk::ToggleButton> = None;
    for (name, build) in all {
        let b = gtk::ToggleButton::builder().label(name).css_classes(["set-segment"]).build();
        b.set_group(first.as_ref());
        let body = body.clone();
        b.connect_toggled(move |b| {
            if b.is_active() {
                ui::clear(&body);
                body.append(&build());
            }
        });
        bar.append(&b);
        first.get_or_insert(b);
    }
    if let Some(b) = first {
        b.set_active(true);
    }
    root
}

/// Bloco do que pouca gente muda: fica recolhido até a pessoa abrir.
pub fn more(rows: Vec<gtk::Widget>) -> gtk::Box {
    let root = page();
    let text = gtk::Box::builder().spacing(px(7)).build();
    text.append(&gtk::Label::new(Some(tr("Mais opções"))));
    text.append(&Icon::new("up-down", px(16)));
    let b = gtk::ToggleButton::builder().child(&text).css_classes(["set-more"]).halign(gtk::Align::Start).build();
    let card = Card::new();
    rows.iter().for_each(|r| card.add(r));
    b.bind_property("active", &card.0, "visible").sync_create().build();
    root.append(&b);
    root.append(&card.0);
    root
}

/// Página vazia, com espaço para títulos e blocos.
pub fn page() -> gtk::Box {
    gtk::Box::builder().orientation(gtk::Orientation::Vertical).build()
}

pub fn head(text: &str) -> gtk::Label {
    ui::label(text, "set-head")
}

/// Bloco de linhas, separadas por um traço fino.
#[derive(Clone)]
pub struct Card(pub gtk::Box);

impl Card {
    pub fn new() -> Self {
        Card(gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["set-card"]).build())
    }

    pub fn add(&self, w: &impl IsA<gtk::Widget>) {
        if self.0.first_child().is_some() {
            // O traço some junto com a linha dele.
            let line = gtk::Box::builder().css_classes(["set-line"]).build();
            w.bind_property("visible", &line, "visible").sync_create().build();
            self.0.append(&line);
        }
        self.0.append(w);
    }
}

/// Linha com ícone, texto, explicação e o que estiver à direita.
pub fn row(icon: Option<&str>, title: &str, detail: &str, end: Option<&gtk::Widget>) -> gtk::Box {
    let line = gtk::Box::builder().spacing(px(14)).css_classes(["set-row"]).build();
    if let Some(i) = icon {
        let i = Icon::new(i, px(20));
        i.add_css_class("set-dim");
        line.append(&i);
    }
    let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
    texts.append(&ui::label(title, "set-text"));
    if !detail.is_empty() {
        let d = ui::label(detail, "set-detail");
        d.set_wrap(true);
        d.set_max_width_chars(1);
        d.set_hexpand(true);
        d.set_lines(3);
        texts.append(&d);
    }
    line.append(&texts);
    if let Some(e) = end {
        line.append(e);
    }
    line
}

/// Linha com chave. Vale clicar em qualquer ponto dela.
pub fn switch(title: &str, detail: &str, on: bool, f: impl Fn(bool) + 'static) -> gtk::Box {
    switch_with(None, title, detail, on, f)
}

pub fn switch_with(icon: Option<&str>, title: &str, detail: &str, on: bool, f: impl Fn(bool) + 'static) -> gtk::Box {
    let s = gtk::Switch::builder().active(on).valign(gtk::Align::Center).build();
    s.update_property(&[gtk::accessible::Property::Label(title)]);
    s.connect_active_notify(move |s| f(s.is_active()));
    let line = row(icon, title, detail, Some(s.upcast_ref()));
    let click = gtk::GestureClick::new();
    let own = s.clone();
    click.connect_released(move |g, _, x, y| {
        // A chave cuida do próprio clique.
        let on_switch = g.widget().and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT)).is_some_and(|w| w == own || w.is_ancestor(&own));
        if !on_switch {
            own.set_active(!own.is_active());
        }
    });
    line.add_controller(click);
    line
}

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

/// Troca a explicação embaixo do título de uma linha.
pub fn say(line: &gtk::Box, text: &str) {
    let mut found = None;
    walk(line.upcast_ref(), &mut |w| {
        if w.has_css_class("set-detail") && found.is_none() {
            found = w.clone().downcast::<gtk::Label>().ok();
        }
    });
    if let Some(l) = found {
        l.set_label(text);
    }
}

fn find<T: IsA<gtk::Widget>>(root: &gtk::Widget) -> Option<T> {
    let mut found = None;
    walk(root, &mut |w| {
        if found.is_none() {
            found = w.clone().downcast::<T>().ok();
        }
    });
    found
}

fn walk(w: &gtk::Widget, f: &mut dyn FnMut(&gtk::Widget)) {
    f(w);
    let mut next = w.first_child();
    while let Some(c) = next {
        walk(&c, f);
        next = c.next_sibling();
    }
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
    let current = Rc::new(Cell::new(now));
    let name = all.iter().find(|a| a.0 == now).map_or("", |a| tr(a.2));
    let (a, c) = (app.clone(), current.clone());
    choice(
        (!icon.is_empty()).then_some(icon),
        title,
        name,
        move || all.iter().map(|(v, _, text)| (tr(text).to_string(), *v == c.get())).collect(),
        move |i| {
            current.set(all[i].0);
            a.save(group, key, all[i].1);
        },
    )
}

/// Uma opção: como aparece e se é a atual.
pub type Options = Vec<(String, bool)>;

/// Linha que mostra o valor atual e abre a lista de opções.
/// `options` é chamada ao abrir a lista; `pick` recebe a posição escolhida.
pub fn choice(
    icon: Option<&str>,
    title: &str,
    value: &str,
    options: impl Fn() -> Options + 'static,
    pick: impl Fn(usize) + 'static,
) -> gtk::Button {
    let end = gtk::Box::builder().spacing(px(7)).css_classes(["set-value"]).build();
    let text = gtk::Label::builder().label(value).ellipsize(gtk::pango::EllipsizeMode::End).build();
    end.append(&text);
    end.append(&Icon::new("up-down", px(17)));
    let button = gtk::Button::builder().child(&row(icon, title, "", Some(end.upcast_ref()))).css_classes(["set-choice"]).build();
    let name = |title: &str, value: &str| format!("{title}: {value}");
    button.update_property(&[gtk::accessible::Property::Label(&name(title, value))]);
    let (title, pick) = (title.to_string(), Rc::new(pick));
    button.connect_clicked(move |b| {
        let (text, title, pick, b) = (text.clone(), title.clone(), pick.clone(), b.clone());
        choose(&end, options(), move |i, value| {
            text.set_label(value);
            b.update_property(&[gtk::accessible::Property::Label(&name(&title, value))]);
            pick(i);
        });
    });
    button
}

/// Lista de opções com a marca na atual, presa a `anchor`.
fn choose(anchor: &gtk::Box, options: Options, pick: impl Fn(usize, &str) + 'static) {
    let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .propagate_natural_width(true)
        .max_content_height(px(420))
        .build();
    let pop = gtk::Popover::builder().child(&scroll).has_arrow(false).css_classes(["wind-menu"]).build();
    // Sem isto, o "crescer" das opções chega até a linha e empurra o valor dela.
    pop.set_hexpand(false);
    let pick = Rc::new(pick);
    let mut current = None;
    for (i, (text, now)) in options.into_iter().enumerate() {
        let line = gtk::Box::builder().spacing(px(24)).build();
        let l = ui::label(&text, "menu-text");
        l.set_hexpand(true);
        line.append(&l);
        let check = Icon::new("check", px(16));
        check.set_opacity(if now { 1.0 } else { 0.0 });
        line.append(&check);
        let b = gtk::Button::builder().child(&line).css_classes(["menu-row"]).build();
        let (p, pick) = (pop.downgrade(), pick.clone());
        b.connect_clicked(move |_| {
            if let Some(p) = p.upgrade() {
                p.popdown();
            }
            if !now {
                pick(i, &text);
            }
        });
        if now {
            current = Some(b.clone());
        }
        list.append(&b);
    }
    // Abre com o foco na opção atual.
    pop.connect_map(move |_| {
        if let Some(b) = current.clone() {
            glib::idle_add_local_once(move || {
                b.grab_focus();
            });
        }
    });
    ui::show(&pop, anchor);
}

/// Linha com barra deslizante. `f` recebe o valor quando a mão para.
pub fn slider(title: &str, value: f64, f: impl Fn(f64) + 'static) -> gtk::Box {
    let s = gtk::Scale::builder().orientation(gtk::Orientation::Horizontal).draw_value(false).width_request(px(220)).build();
    s.set_range(-1.0, 1.0);
    s.set_increments(0.1, 0.25);
    s.set_value(value);
    s.add_css_class("set-scale");
    s.update_property(&[gtk::accessible::Property::Label(title)]);
    let round = Rc::new(Cell::new(0u32));
    let f = Rc::new(f);
    s.connect_value_changed(move |s| {
        round.set(round.get() + 1);
        let (mine, round, f, v) = (round.get(), round.clone(), f.clone(), s.value());
        glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            if round.get() == mine {
                f((v * 20.0).round() / 20.0);
            }
        });
    });
    let line = row(None, title, "", Some(s.upcast_ref()));
    line.add_css_class("slider-row");
    line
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
    let s = gtk::Scale::builder().orientation(gtk::Orientation::Horizontal).draw_value(false).width_request(px(180)).build();
    s.set_range(*between.start() as f64, *between.end() as f64);
    s.set_increments(step as f64, step as f64 * 4.0);
    s.set_value(now as f64);
    s.add_css_class("set-scale");
    s.update_property(&[gtk::accessible::Property::Label(title)]);
    let value = gtk::Label::builder().label(show(now)).css_classes(["set-fact"]).width_request(px(56)).xalign(1.0).build();
    let end = gtk::Box::builder().spacing(px(8)).valign(gtk::Align::Center).build();
    end.append(&s);
    end.append(&value);
    let (round, saved, app) = (Rc::new(Cell::new(0u32)), Rc::new(Cell::new(now)), app.clone());
    s.connect_value_changed(move |s| {
        let v = (s.value() / step as f64).round() as i32 * step;
        value.set_label(&show(v));
        round.set(round.get() + 1);
        let (mine, round, saved, app) = (round.get(), round.clone(), saved.clone(), app.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
            if round.get() == mine && saved.replace(v) != v {
                app.save(group, key, &v.to_string());
            }
        });
    });
    let line = row((!icon.is_empty()).then_some(icon), title, "", Some(end.upcast_ref()));
    line.add_css_class("slider-row");
    line
}

/// Cartão de escolha com uma miniatura em cima do nome.
pub fn card_choice(name: &str, picture: &gtk::Picture, mock: &impl IsA<gtk::Widget>) -> gtk::ToggleButton {
    let over = gtk::Overlay::builder().child(picture).css_classes(["set-view"]).overflow(gtk::Overflow::Hidden).build();
    over.add_overlay(mock);
    let line = gtk::Box::builder().css_classes(["set-theme-name"]).build();
    let l = ui::label(name, "set-strong");
    l.set_hexpand(true);
    line.append(&l);
    let mark = gtk::Box::builder().css_classes(["set-check"]).valign(gtk::Align::Center).build();
    let check = Icon::new("check", px(13));
    check.set_margin_start(px(4));
    mark.append(&check);
    line.append(&mark);
    let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    col.append(&over);
    col.append(&line);
    gtk::ToggleButton::builder().child(&col).css_classes(["set-theme"]).build()
}
