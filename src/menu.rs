//! Menu iniciar: busca, favoritos, relógio, lista de aplicativos e sessão.

use crate::clock::{self, Clock};
use crate::config::Config;
use crate::i18n::tr;
use crate::icon::Icon;
use crate::settings::find;
use crate::ui::{self, Popup, px};
use crate::weather::Style;
use crate::weather_view::{Shape, Sky};
use crate::{accounts, apps, bus, desk, dialog, dock, files, notices, power, programs, projects, uninstall};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const WIDTH: i32 = 760;
const LIST_WIDTH: i32 = 258;
/// Largura do menu sem os favoritos: só com a lista, e com o relógio ou o clima embaixo dela.
const NARROW: i32 = 430;
const MIDDLE: i32 = 480;

/// O arranjo do menu. Sai do que está ligado, sem nenhuma combinação proibida.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Plan {
    /// Favoritos à esquerda e a lista ao lado. Sem eles, a lista toma o lugar.
    favorites: bool,
    clock: bool,
    sky: Option<Shape>,
    width: i32,
}

impl Plan {
    fn new(favorites: bool, clock: bool, sky: Style) -> Self {
        let below = clock || sky == Style::Card;
        let width = match (favorites, below) {
            (true, _) => WIDTH,
            (_, true) => MIDDLE,
            _ => NARROW,
        };
        let sky = match sky {
            Style::Off => None,
            Style::Card if clock => Some(Shape::Card),
            Style::Card => Some(Shape::Focus),
            Style::Pill if width == NARROW => Some(Shape::Tiny),
            Style::Pill => Some(Shape::Pill),
        };
        Plan { favorites, clock, sky, width }
    }

    /// Há algo entre os favoritos (ou a lista) e os botões?
    fn below(&self) -> bool {
        self.clock || self.sky == Some(Shape::Focus)
    }
}

#[derive(Clone)]
enum Row {
    Header(String),
    App(apps::App),
    Page(find::Found),
    File(files::Found),
    Cloud(accounts::Found),
    Web(String),
}

/// A identidade de um resultado não muda quando chegam outros resultados.
#[derive(Debug, PartialEq, Eq)]
enum ResultKey<'a> {
    App(&'a str),
    Page(&'a str),
    File(&'a std::path::Path),
    Cloud(&'a str),
    Web(&'a str),
}

impl Row {
    fn result_key(&self) -> Option<ResultKey<'_>> {
        Some(match self {
            Self::Header(_) => return None,
            Self::App(app) => ResultKey::App(&app.id),
            Self::Page(page) => ResultKey::Page(page.id),
            Self::File(file) => ResultKey::File(&file.path),
            Self::Cloud(file) => ResultKey::Cloud(&file.uri),
            Self::Web(query) => ResultKey::Web(query),
        })
    }
}

/// O resultado escolhido antes, mesmo que tenha mudado de linha.
fn result_selection(rows: &[Row], old: Option<ResultKey<'_>>) -> u32 {
    old.and_then(|key| rows.iter().position(|row| row.result_key().as_ref() == Some(&key)))
        // Uma busca local pode ainda estar em andamento. Só envie o texto
        // para a web depois de a pessoa escolher explicitamente esse resultado.
        .or_else(|| rows.iter().position(|row| !matches!(row, Row::Header(_) | Row::Web(_))))
        .map_or(gtk::INVALID_LIST_POSITION, |i| i as u32)
}

/// O que a busca achou até agora. Cada parte chega no seu tempo.
#[derive(Default)]
struct Results {
    apps: Vec<Row>,
    pages: Vec<find::Found>,
    files: Vec<files::Found>,
    cloud: Vec<accounts::Found>,
}

pub struct Menu {
    pub popup: Popup,
    config: Config,
    dock: Rc<dock::Dock>,
    notices: Rc<notices::Notices>,
    apps: RefCell<Vec<apps::App>>,
    stale: Cell<bool>,
    entry: gtk::Entry,
    stack: gtk::Stack,
    home: gtk::Box,
    /// Coluna dos favoritos, do relógio e dos botões de sessão.
    side: gtk::Box,
    all: gtk::Box,
    fav_card: gtk::Box,
    favorites: gtk::Grid,
    fav_scroll: gtk::ScrolledWindow,
    /// O relógio e o quadro do clima, lado a lado.
    below: gtk::Box,
    clock_card: gtk::Box,
    session: gtk::Box,
    time: gtk::Label,
    date: gtk::Label,
    /// O quadro do clima está ao lado do relógio?
    beside: Rc<Cell<bool>>,
    plan: Cell<Option<Plan>>,
    sky: Rc<Sky>,
    order_text: gtk::Label,
    projects_button: gtk::Button,
    projects_list: gtk::Box,
    hint: gtk::Label,
    list: gio::ListStore,
    list_view: gtk::ListView,
    results: gio::ListStore,
    selection: gtk::SingleSelection,
    results_view: gtk::ListView,
    ticket: Arc<AtomicU64>,
    found: RefCell<Results>,
}

/// A data por extenso. Ao lado do quadro do clima, as mais compridas ficam sem o "-feira".
fn date_for(narrow: bool) -> String {
    let full = clock::date();
    if narrow && full.chars().count() > 28 { clock::short_date() } else { full }
}

impl Menu {
    pub fn new(app: &gtk::Application, config: Config, dock: Rc<dock::Dock>, notices: Rc<notices::Notices>, clock: &Clock) -> Rc<Self> {
        let popup = Popup::new(app, "wind-menu", ui::Spot::Middle);
        popup.panel.add_css_class("start-menu");
        popup.panel.set_spacing(px(16));

        // Busca.
        let search = gtk::Box::builder().css_classes(["search"]).spacing(px(14)).build();
        let entry = gtk::Entry::builder().placeholder_text(tr("Pesquisar")).hexpand(true).has_frame(false).build();
        search.append(&Icon::new("search", px(20)));
        search.append(&entry);
        popup.panel.append(&search);

        let stack = gtk::Stack::builder().vexpand(true).build();
        popup.panel.append(&stack);

        // Lado 1: favoritos, relógio e sessão.
        let home = gtk::Box::builder().spacing(px(22)).build();
        let side = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).build();
        let fav_card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(10)).build();
        fav_card.append(&ui::label(tr("Favoritos"), "section"));
        let favorites = gtk::Grid::builder().column_homogeneous(true).row_spacing(px(4)).valign(gtk::Align::Start).build();
        // Quatro linhas à vista; com mais favoritos, a área rola.
        let fav_scroll = gtk::ScrolledWindow::builder()
            .overlay_scrolling(false)
            .child(&favorites)
            .vexpand(true)
            .margin_bottom(px(10))
            .hscrollbar_policy(gtk::PolicyType::External)
            .build();
        fav_card.append(&fav_scroll);
        side.append(&fav_card);

        let clock_card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["clock-card"]).build();
        let time = ui::label("", "big-time");
        let date = ui::label("", "big-date");
        clock_card.append(&time);
        clock_card.append(&date);
        clock_card.set_hexpand(true);
        clock_card.set_valign(gtk::Align::Center);
        let below = gtk::Box::builder().spacing(px(8)).build();
        below.append(&clock_card);
        let sky = Sky::new(config.clone());
        side.append(&below);
        let beside = Rc::new(Cell::new(false));
        let (narrow, own) = (beside.clone(), (time.clone(), date.clone()));
        clock.on_tick(move || {
            time.set_label(&clock::time());
            date.set_label(&date_for(narrow.get()));
        });

        let session = gtk::Box::builder().spacing(px(8)).css_classes(["session"]).margin_top(px(16)).build();
        // Só aparece quando o sistema recusa um pedido.
        let hint = ui::label("", "hint");
        hint.set_wrap(true);
        hint.set_lines(2);
        hint.set_max_width_chars(16);
        side.append(&session);
        home.append(&side);

        // Lado 2: todos os aplicativos.
        let all =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["all-apps"]).overflow(gtk::Overflow::Hidden).build();
        let order_text = ui::label("", "order-text");
        order_text.set_hexpand(true);
        let order_line = gtk::Box::builder().build();
        order_line.append(&order_text);
        order_line.append(&Icon::new("down", px(17)));
        let order = gtk::Button::builder()
            .child(&order_line)
            .css_classes(["order"])
            .tooltip_text(tr("Mudar a ordem"))
            .focus_on_click(false)
            .build();
        all.append(&order);
        let projects_line = gtk::Box::builder().spacing(px(9)).build();
        projects_line.append(&Icon::new("folder", px(16)));
        let projects_name = ui::label(tr("Projetos recentes"), "order-text");
        projects_name.set_hexpand(true);
        projects_line.append(&projects_name);
        projects_line.append(&Icon::new("next", px(16)));
        let projects_button = gtk::Button::builder().child(&projects_line).css_classes(["order"]).visible(false).build();
        all.append(&projects_button);
        let list = gio::ListStore::new::<glib::BoxedAnyObject>();
        let list_view = gtk::ListView::builder()
            .model(&gtk::NoSelection::new(Some(list.clone())))
            .single_click_activate(true)
            .tab_behavior(gtk::ListTabBehavior::Item)
            .css_classes(["apps"])
            .build();
        all.append(
            &gtk::ScrolledWindow::builder()
                .overlay_scrolling(false)
                .child(&list_view)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
        stack.add_named(&home, Some("home"));

        // Resultados da busca.
        let results = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::builder().model(&results).autoselect(false).can_unselect(true).build();
        let results_view = gtk::ListView::builder()
            .model(&selection)
            .single_click_activate(true)
            .tab_behavior(gtk::ListTabBehavior::Item)
            .css_classes(["apps", "results"])
            .build();
        stack.add_named(
            &gtk::ScrolledWindow::builder().overlay_scrolling(false).child(&results_view).hscrollbar_policy(gtk::PolicyType::Never).build(),
            Some("results"),
        );
        stack.add_named(&sky.page, Some("weather"));
        // A lista de projetos só aparece quando a pessoa pede. Sem examinar as pastas.
        let projects_page =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(8)).css_classes(["projects-page"]).build();
        let project_head = gtk::Box::builder().spacing(px(10)).build();
        let projects_back = ui::icon_button("back", px(18), tr("Voltar"), "round");
        let projects_title = ui::label(tr("Projetos recentes"), "section");
        projects_title.set_hexpand(true);
        let projects_clear = gtk::Button::builder()
            .label(tr("Limpar lista"))
            .css_classes(["order"])
            .tooltip_text(tr("Só esquece os projetos recentes, sem apagar arquivos."))
            .build();
        project_head.append(&projects_back);
        project_head.append(&projects_title);
        project_head.append(&projects_clear);
        projects_page.append(&project_head);
        let projects_list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(4)).build();
        projects_page
            .append(&gtk::ScrolledWindow::builder().child(&projects_list).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());
        stack.add_named(&projects_page, Some("projects"));

        let me = Rc::new(Menu {
            popup,
            config,
            dock,
            notices,
            apps: RefCell::default(),
            stale: Cell::new(true),
            entry,
            stack,
            home,
            side,
            all,
            fav_card,
            favorites,
            fav_scroll,
            below,
            clock_card,
            session: session.clone(),
            time: own.0,
            date: own.1,
            beside,
            plan: Cell::default(),
            sky,
            order_text,
            projects_button,
            projects_list,
            hint,
            list,
            list_view,
            results,
            selection,
            results_view,
            ticket: Arc::default(),
            found: RefCell::default(),
        });
        let m = Rc::downgrade(&me);
        me.projects_button.connect_clicked(move |_| {
            if let Some(me) = m.upgrade() {
                me.fill_projects();
            }
        });
        let m = Rc::downgrade(&me);
        projects_back.connect_clicked(move |_| {
            if let Some(me) = m.upgrade() {
                me.stack.set_visible_child_name("home");
                me.projects_button.grab_focus();
            }
        });
        let m = Rc::downgrade(&me);
        projects_clear.connect_clicked(move |_| {
            if let Some(me) = m.upgrade() {
                if projects::clear().is_err() {
                    me.notices.say("alert", tr("Projetos"), tr("Não consegui alterar a lista de projetos."), None);
                }
                me.fill_projects();
            }
        });
        me.list_view.set_factory(Some(&me.factory(px(30))));
        me.results_view.set_factory(Some(&me.factory(px(34))));
        for (view, model) in [(&me.list_view, &me.list), (&me.results_view, &me.results)] {
            let (m, model) = (Rc::downgrade(&me), model.clone());
            view.connect_activate(move |_, pos| {
                if let (Some(m), Some(row)) = (m.upgrade(), row_at(&model, pos)) {
                    m.activate(&row);
                }
            });
        }
        // Na lista o foco fica na linha, que é o pai do item com as opções.
        let list = me.list_view.downgrade();
        ui::on_menu_key(&me.list_view, move || {
            if let Some(item) = list.upgrade().and_then(|l| l.focus_child()).and_then(|row| row.first_child()) {
                let _ = item.activate_action("opcoes.abrir", None);
            }
        });
        me.show_order();
        let m = Rc::downgrade(&me);
        order.connect_clicked(move |b| {
            if let Some(m) = m.upgrade() {
                m.choose_order(b);
            }
        });
        for (icon, text, action) in [
            ("restart", tr("Reiniciar"), power::Action::Restart),
            ("power", tr("Desligar"), power::Action::PowerOff),
            ("moon", tr("Suspender"), power::Action::Suspend),
            ("lock", tr("Bloquear"), power::Action::Lock),
            ("exit", tr("Sair"), power::Action::Exit),
        ] {
            let b = me.session_button(icon, text, action);
            session.append(&b);
            // Alguns computadores não sabem suspender.
            if action == power::Action::Suspend {
                glib::spawn_future_local(async move {
                    if let Some(c) = bus::system().await {
                        b.set_visible(power::can_suspend(&c).await);
                    }
                });
            }
        }
        session.append(&me.hint);
        me.wire();
        me
    }

    /// Abre já pesquisando `text`. Chamado de novo enquanto abre, continua o texto.
    pub fn search_for(&self, text: &str) {
        let before = if self.popup.is_open() { self.entry.text().to_string() } else { String::new() };
        self.popup.open_over();
        self.entry.set_text(&(before + text));
        self.entry.grab_focus_without_selecting();
        self.entry.set_position(-1);
    }

    fn wire(self: &Rc<Self>) {
        let me = Rc::downgrade(self);
        self.entry.connect_changed(move |e| {
            if let Some(me) = me.upgrade() {
                me.search(&e.text());
            }
        });
        let me = Rc::downgrade(self);
        self.entry.connect_activate(move |_| {
            if let Some(me) = me.upgrade()
                && let Some(row) = row_at(&me.results, me.selection.selected())
            {
                me.activate(&row);
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let me = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(me) = me.upgrade() else { return glib::Propagation::Proceed };
            let step = match key {
                gdk::Key::Down => 1,
                gdk::Key::Up => -1,
                _ => return glib::Propagation::Proceed,
            };
            if me.stack.visible_child_name().as_deref() != Some("results") {
                // Do campo, a seta desce para o primeiro favorito, e não para o que ficou embaixo do meio do campo.
                let first = me.favorites.child_at(0, 0).filter(|b| step > 0 && b.is_focusable() && b.is_mapped());
                return if first.is_some_and(|b| b.grab_focus()) { glib::Propagation::Stop } else { glib::Propagation::Proceed };
            }
            me.move_selection(step);
            glib::Propagation::Stop
        });
        self.entry.add_controller(keys);

        // Na última linha incompleta, descer por uma coluna vazia leva ao último favorito em vez de pular a linha.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let grid = self.favorites.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(grid) = grid.upgrade().filter(|_| key == gdk::Key::Down) else { return glib::Propagation::Proceed };
            let Some((column, row, ..)) = grid.focus_child().map(|c| grid.query_child(&c)) else { return glib::Propagation::Proceed };
            if grid.child_at(column, row + 1).is_some() {
                return glib::Propagation::Proceed;
            }
            match (0..column).rev().find_map(|c| grid.child_at(c, row + 1)) {
                Some(last) if last.grab_focus() => glib::Propagation::Stop,
                _ => glib::Propagation::Proceed,
            }
        });
        self.favorites.add_controller(keys);

        // Digitar vale como busca mesmo com o foco em outro lugar do menu.
        let keys = gtk::EventControllerKey::new();
        let me = Rc::downgrade(self);
        keys.connect_key_pressed(move |k, key, _, mods| {
            let Some(me) = me.upgrade() else { return glib::Propagation::Proceed };
            let shortcut = mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK);
            let typed = key == gdk::Key::BackSpace || key.to_unicode().is_some_and(|c| !c.is_control() && c != ' ');
            if shortcut || !typed || me.entry.focus_child().is_some_and(|f| f.has_focus()) {
                return glib::Propagation::Proceed;
            }
            me.entry.grab_focus_without_selecting();
            match me.entry.delegate().and_then(|d| d.dynamic_cast::<gtk::Widget>().ok()) {
                Some(text) if k.forward(&text) => glib::Propagation::Stop,
                _ => glib::Propagation::Proceed,
            }
        });
        self.popup.window.add_controller(keys);

        for (b, inside) in [(&self.sky.root, true), (&self.sky.back, false)] {
            let me = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                let Some(me) = me.upgrade() else { return };
                me.stack.set_visible_child_name(if inside { "weather" } else { "home" });
                // Os detalhes não cabem no menu estreito.
                me.set_width(me.plan.get().map_or(WIDTH, |p| if inside { WIDTH } else { p.width }));
                if inside {
                    me.sky.show_page();
                    me.sky.back.grab_focus();
                } else {
                    me.sky.close_page();
                    me.sky.root.grab_focus();
                }
            });
        }
        let me = Rc::downgrade(self);
        gio::AppInfoMonitor::get().connect_changed(move |_| {
            if let Some(me) = me.upgrade() {
                me.stale.set(true);
            }
        });
        let me = Rc::downgrade(self);
        self.popup.on_change(move |open| {
            let Some(me) = me.upgrade() else { return };
            me.say("");
            if open {
                if me.stale.replace(false) {
                    *me.apps.borrow_mut() = apps::all();
                    me.fill_list();
                    me.fill_favorites();
                }
                me.entry.set_text("");
                me.projects_button.set_visible(!projects::recent().is_empty());
                me.stack.set_visible_child_name("home");
                me.set_width(me.plan.get().map_or(WIDTH, |p| p.width));
                me.list_view.scroll_to(0, gtk::ListScrollFlags::NONE, None);
                me.entry.grab_focus();
                me.sky.show();
            } else {
                me.sky.rest();
                me.ticket.fetch_add(1, Ordering::Relaxed);
            }
        });
    }

    /// Recado ao lado dos botões de sessão. A pílula do clima dá o lugar a ele.
    fn say(&self, text: &str) {
        self.hint.set_label(text);
        self.hint.set_visible(!text.is_empty());
        self.sky.make_way(!text.is_empty());
    }

    // Listas.

    fn fill_list(&self) {
        let apps = self.apps.borrow();
        let mut rows: Vec<Row> = Vec::with_capacity(apps.len() + 12);
        if self.config.get().by_category {
            let mut cats: Vec<&str> = apps.iter().map(|a| a.category).collect();
            cats.sort_by_key(|c| (*c == tr("Outros"), apps::fold(c)));
            cats.dedup();
            for c in cats {
                rows.push(Row::Header(c.into()));
                rows.extend(apps.iter().filter(|a| a.category == c).cloned().map(Row::App));
            }
        } else {
            rows.extend(apps.iter().cloned().map(Row::App));
        }
        replace(&self.list, rows);
    }

    fn set_width(&self, width: i32) {
        self.popup.panel.set_size_request(px(width), ui::menu_height(ui::screen().map_or(1080, |s| s.1)));
    }

    /// Põe cada parte no lugar, conforme o que está ligado e se há favoritos.
    fn arrange(&self, any: bool) -> Plan {
        let prefs = self.config.get().menu.clone();
        // Sem cidade escolhida não há clima para mostrar.
        let sky = if prefs.place.is_some() { prefs.sky } else { Style::Off };
        let plan = Plan::new(any, prefs.clock, sky);
        if self.plan.replace(Some(plan)) == Some(plan) {
            return plan;
        }
        self.set_width(plan.width);
        for w in [self.all.upcast_ref::<gtk::Widget>(), self.sky.root.upcast_ref()] {
            if let Some(old) = w.parent().and_downcast::<gtk::Box>() {
                old.remove(w);
            }
        }
        if plan.favorites {
            self.home.append(&self.all);
        } else {
            self.side.insert_child_after(&self.all, Some(&self.fav_card));
        }
        self.fav_card.set_visible(plan.favorites);
        self.all.set_hexpand(!plan.favorites);
        self.all.set_vexpand(true);
        self.all.set_width_request(if plan.favorites { px(LIST_WIDTH) } else { -1 });
        self.clock_card.set_visible(plan.clock);
        self.below.set_visible(plan.below());
        self.beside.set(plan.sky == Some(Shape::Card));
        self.date.set_label(&date_for(self.beside.get()));
        if self.beside.get() {
            self.below.add_css_class("beside");
        } else {
            self.below.remove_css_class("beside");
        }
        self.below.set_margin_top(if plan.favorites { 0 } else { px(16) });
        if let Some(shape) = plan.sky {
            self.sky.arrange(shape);
            if matches!(shape, Shape::Pill | Shape::Tiny) { &self.session } else { &self.below }.append(&self.sky.root);
        }
        plan
    }

    /// Ao lado do quadro do clima, centraliza o relógio pelo que se vê: do topo dos números à linha da data.
    /// A caixa do texto não serve, porque a fonte guarda em cima dos números uma folga maior que a de baixo.
    fn level_clock(&self) {
        let (time, date) = (self.time.create_pango_layout(Some("00:00")), self.date.create_pango_layout(Some("a")));
        let (ink, all) = time.pixel_extents();
        // A altura da linha vem do estilo, e o que falta ou sobra é dividido entre cima e baixo.
        let above = ink.y() - (all.height() - self.time.measure(gtk::Orientation::Vertical, -1).1) / 2;
        let under = date.pixel_extents().1.height() - date.baseline() / gtk::pango::SCALE;
        let more = if self.beside.get() { above - under } else { 0 };
        self.clock_card.set_margin_bottom(more.max(0));
        self.clock_card.set_margin_top((-more).max(0));
    }

    fn fill_favorites(self: &Rc<Self>) {
        while let Some(c) = self.favorites.first_child() {
            self.favorites.remove(&c);
        }
        let ids = self.config.get().favorites.clone();
        let apps = self.apps.borrow();
        let show = self.config.get().menu.show_favorites;
        let found: Vec<_> = ids.iter().filter(|_| show).filter_map(|id| apps.iter().find(|a| &a.id == id)).cloned().collect();
        let plan = self.arrange(!found.is_empty());
        let focus = plan.sky == Some(Shape::Focus);
        // Sem relógio e sem o quadro do clima, os favoritos ficam com a coluna toda.
        let alone = !plan.below();
        // Com poucos favoritos eles crescem um pouco, e o relógio também.
        let few = found.len() <= if alone { 16 } else { 8 };
        let icon = px(if few { 64 } else { 54 });
        self.favorites.set_row_spacing(px(if few { 10 } else { 4 }) as u32);
        self.fav_scroll.set_vexpand(!few || alone);
        self.fav_scroll.set_propagate_natural_height(few || focus);
        self.below.set_vexpand(plan.favorites && (few || focus));
        // O relógio termina na mesma linha que o quadro grande, logo acima dos botões.
        self.below.set_valign(if focus { gtk::Align::Fill } else { gtk::Align::End });
        self.sky.set_roomy(few);
        if few {
            self.below.add_css_class("few")
        } else {
            self.below.remove_css_class("few")
        }
        self.level_clock();
        // Colunas iguais mesmo com poucos favoritos.
        for i in 0..4 {
            self.favorites.attach(&gtk::Box::builder().hexpand(true).build(), i, 1000, 1, 1);
        }
        for (i, a) in found.into_iter().enumerate() {
            let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(6)).build();
            col.append(&ui::app_image(a.info.icon().as_ref(), icon));
            let text = ui::label(&a.name, "fav-name");
            text.set_xalign(0.5);
            text.set_justify(gtk::Justification::Center);
            text.set_wrap(true);
            text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            text.set_lines(2);
            text.set_valign(gtk::Align::Start);
            text.set_max_width_chars(1);
            text.set_hexpand(true);
            col.append(&text);
            let b = gtk::Button::builder().child(&col).css_classes(["fav"]).tooltip_text(&a.name).build();
            let (me, a2) = (Rc::downgrade(self), a.clone());
            b.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    me.activate(&Row::App(a2.clone()));
                }
            });
            self.app_options(b.upcast_ref(), move || Some(a.clone()));
            self.favorites.attach(&b, i as i32 % 4, i as i32 / 4, 1, 1);
        }
    }

    fn factory(self: &Rc<Self>, icon_size: i32) -> gtk::SignalListItemFactory {
        let f = gtk::SignalListItemFactory::new();
        let me = Rc::downgrade(self);
        f.connect_setup(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            let row = gtk::Box::builder().spacing(px(14)).css_classes(["row"]).build();
            let icons = gtk::Stack::builder().valign(gtk::Align::Center).build();
            icons.add_named(&gtk::Image::builder().pixel_size(icon_size).build(), Some("app"));
            icons.add_named(&Icon::new("globe", px(23)), Some("own"));
            let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
            for class in ["row-name", "row-detail"] {
                let l = ui::label("", class);
                // Nome comprido não alarga a coluna: termina em reticências.
                l.set_max_width_chars(1);
                l.set_hexpand(true);
                texts.append(&l);
            }
            row.append(&icons);
            row.append(&texts);
            item.set_child(Some(&row));
            if let Some(me) = me.upgrade() {
                let it = item.downgrade();
                me.row_options(row.upcast_ref(), move || {
                    let obj = it.upgrade()?.item()?.downcast::<glib::BoxedAnyObject>().ok()?;
                    let row = obj.borrow::<Row>().clone();
                    Some(row)
                });
            }
        });
        f.connect_bind(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            let (Some(row), Some(obj)) = (item.child(), item.item().and_downcast::<glib::BoxedAnyObject>()) else { return };
            let icons = row.first_child().and_downcast::<gtk::Stack>().unwrap();
            let image = icons.child_by_name("app").and_downcast::<gtk::Image>().unwrap();
            let texts = icons.next_sibling().unwrap();
            let name = texts.first_child().and_downcast::<gtk::Label>().unwrap();
            let detail = texts.last_child().and_downcast::<gtk::Label>().unwrap();
            let data = obj.borrow::<Row>();
            let header = matches!(&*data, Row::Header(_));
            item.set_activatable(!header);
            item.set_selectable(!header);
            item.set_focusable(!header);
            icons.set_visible(!header);
            if header {
                row.add_css_class("header")
            } else {
                row.remove_css_class("header")
            }
            detail.set_visible(false);
            icons.set_visible_child_name("app");
            let own = |name: &str| {
                if let Some(i) = icons.child_by_name("own").and_downcast::<Icon>() {
                    i.set(name);
                }
                icons.set_visible_child_name("own");
            };
            match &*data {
                Row::Header(t) => name.set_label(t),
                Row::App(a) => {
                    name.set_label(&a.name);
                    ui::set_app_icon(&image, a.info.icon().as_ref());
                }
                Row::Page(p) => {
                    name.set_label(p.title);
                    own(p.icon);
                }
                Row::File(f) => {
                    let file = f.path.file_name().unwrap_or_default().to_string_lossy();
                    name.set_label(&file);
                    let home = glib::home_dir();
                    let parent = f.path.parent().unwrap_or(&f.path);
                    let shown = match parent.strip_prefix(&home) {
                        Ok(p) if p.as_os_str().is_empty() => tr("Pasta pessoal").to_string(),
                        Ok(p) => p.display().to_string(),
                        Err(_) => parent.display().to_string(),
                    };
                    detail.set_label(&shown);
                    detail.set_visible(true);
                    image.set_from_gicon(&file_icon(&f.path, f.is_dir));
                }
                Row::Cloud(f) => {
                    name.set_label(&f.name);
                    detail.set_label(if f.folder.is_empty() { tr("Na nuvem") } else { &f.folder });
                    detail.set_visible(true);
                    image.set_from_gicon(&file_icon(f.name.as_ref(), f.is_dir));
                }
                Row::Web(q) => {
                    name.set_label(&tf!("Pesquisar “{}” na web", q));
                    own("globe");
                }
            }
        });
        f
    }

    /// O que o botão direito em um aplicativo oferece.
    fn entries(self: &Rc<Self>, a: &apps::App) -> Vec<ui::Entry> {
        let config = self.config.get();
        let mut all: Vec<ui::Entry> = Vec::new();
        for (text, f) in apps::actions(&a.info) {
            let me = Rc::downgrade(self);
            all.push((
                text,
                Box::new(move || {
                    if let Some(me) = me.upgrade() {
                        me.popup.close();
                    }
                    f();
                }),
            ));
        }
        all.push(ui::dash());
        // Com os favoritos escondidos, mexer neles não mostraria nada.
        if config.menu.show_favorites {
            let on = config.favorites.contains(&a.id);
            let (me, id) = (Rc::downgrade(self), a.id.clone());
            all.push((
                if on { tr("Tirar dos favoritos") } else { tr("Adicionar aos favoritos") }.into(),
                Box::new(move || {
                    // Espera o menu sumir antes de refazer o que o segura.
                    let (me, id) = (me.clone(), id.clone());
                    glib::idle_add_local_once(move || {
                        if let Some(me) = me.upgrade() {
                            me.config.toggle_favorite(&id);
                            me.fill_favorites();
                        }
                    });
                }),
            ));
        }
        let on = config.pinned.contains(&a.id);
        let (me, id) = (Rc::downgrade(self), a.id.clone());
        all.push((
            if on { tr("Tirar da dock") } else { tr("Fixar na dock") }.into(),
            Box::new(move || {
                if let Some(me) = me.upgrade() {
                    me.config.toggle_pinned(&id);
                    me.dock.rebuild();
                }
            }),
        ));
        drop(config);
        let Some(file) = apps::file(&a.info) else { return all };
        if desk::takes_files(&self.config) {
            let f = file.clone();
            all.push((
                tr("Criar atalho na área de trabalho").into(),
                Box::new(move || {
                    if let Err(e) = desk::shortcut(&f) {
                        eprintln!("wind-shell: não consegui criar o atalho: {e}");
                    }
                }),
            ));
        }
        if let Some(l) = programs::local(&file) {
            let me = Rc::downgrade(self);
            all.push((
                tr("Abrir local do arquivo").into(),
                Box::new(move || {
                    if let Some(me) = me.upgrade() {
                        me.popup.close();
                    }
                    apps::show_in_folder(&l.path);
                }),
            ));
        }
        if programs::may_go(&file) {
            all.push(ui::dash());
            let (me, name) = (Rc::downgrade(self), a.name.clone());
            all.push((
                tr("Desinstalar").into(),
                Box::new(move || {
                    let Some(me) = me.upgrade() else { return };
                    me.popup.close();
                    let (name, file) = (name.clone(), file.clone());
                    glib::spawn_future_local(async move {
                        match uninstall::run(&name, file, None, || {}).await {
                            Ok(true) => me.notices.say("check", &tf!("{} foi desinstalado.", name), "", None),
                            Ok(false) => {}
                            Err(e) if e.is_empty() => {}
                            Err(e) => me.notices.say("alert", &tf!("{} não foi desinstalado", name), &e, None),
                        }
                    });
                }),
            ));
        }
        all
    }

    /// Botão direito em um aplicativo.
    fn app_options(self: &Rc<Self>, widget: &gtk::Widget, app: impl Fn() -> Option<apps::App> + 'static) {
        self.row_options(widget, move || app().map(Row::App));
    }

    /// Botão direito em aplicativo ou pasta da busca local.
    fn row_options(self: &Rc<Self>, widget: &gtk::Widget, row: impl Fn() -> Option<Row> + 'static) {
        let me = Rc::downgrade(self);
        let anchor = widget.downgrade();
        let show = Rc::new(move |x: f64, y: f64| {
            let (Some(me), Some(w), Some(row)) = (me.upgrade(), anchor.upgrade(), row()) else { return };
            let entries = match row {
                Row::App(a) => me.entries(&a),
                Row::File(f) if f.is_dir => me.project_entries(&f.path),
                _ => return,
            };
            ui::menu_at(&w, (x, y), entries);
        });
        let click = gtk::GestureClick::builder().button(3).build();
        let f = show.clone();
        click.connect_pressed(move |g, _, x, y| {
            g.set_state(gtk::EventSequenceState::Claimed);
            f(x, y);
        });
        widget.add_controller(click);
        let action = gio::SimpleAction::new("abrir", None);
        action.connect_activate(move |_, _| show(20.0, 20.0));
        let group = gio::SimpleActionGroup::new();
        group.add_action(&action);
        widget.insert_action_group("opcoes", Some(&group));
        let w = widget.downgrade();
        ui::on_menu_key(widget, move || {
            if let Some(w) = w.upgrade() {
                let _ = w.activate_action("opcoes.abrir", None);
            }
        });
    }

    fn start_project(&self, folder: &Path, tool: projects::Tool) {
        self.popup.close();
        projects::open_in_ui(&self.notices, folder, tool);
    }

    fn project_entries(self: &Rc<Self>, folder: &Path) -> Vec<ui::Entry> {
        [projects::Tool::Code, projects::Tool::Terminal]
            .into_iter()
            .map(|tool| {
                let (me, folder) = (Rc::downgrade(self), folder.to_path_buf());
                let click: Box<dyn Fn()> = Box::new(move || {
                    if let Some(me) = me.upgrade() {
                        me.start_project(&folder, tool);
                    }
                });
                (tool.title().into(), click)
            })
            .collect()
    }

    fn fill_projects(self: &Rc<Self>) {
        let projects = projects::recent();
        self.projects_button.set_visible(!projects.is_empty());
        // Se esqueceu o último, volta ao menu. Nunca apaga a pasta do projeto.
        if projects.is_empty() {
            self.stack.set_visible_child_name("home");
            self.entry.grab_focus();
            return;
        }
        ui::clear(&self.projects_list);
        for recent in projects {
            let folder = recent.path();
            let name = folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy();
            let row = gtk::Box::builder().spacing(px(6)).build();
            let inner = gtk::Box::builder().spacing(px(10)).build();
            inner.append(&Icon::new("folder", px(22)));
            let labels = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
            let heading = ui::label(&name, "row-name");
            let parent = folder.parent().unwrap_or(&folder);
            let detail = match parent.strip_prefix(glib::home_dir()) {
                Ok(relative) => PathBuf::from("~").join(relative).display().to_string(),
                Err(_) => parent.display().to_string(),
            };
            let detail = ui::label(&format!("{} · {}", recent.tool.name(), detail), "row-detail");
            for l in [&heading, &detail] {
                l.set_max_width_chars(1);
                labels.append(l);
            }
            inner.append(&labels);
            let button = gtk::Button::builder().child(&inner).hexpand(true).css_classes(["project-item"]).build();
            button.update_property(&[gtk::accessible::Property::Label(&name), gtk::accessible::Property::Description(recent.tool.title())]);
            let (me, path, tool) = (Rc::downgrade(self), folder.clone(), recent.tool);
            button.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    me.start_project(&path, tool);
                }
            });
            let (me, path, b) = (Rc::downgrade(self), folder.clone(), button.downgrade());
            let context = Rc::new(move || {
                if let (Some(me), Some(b)) = (me.upgrade(), b.upgrade()) {
                    ui::menu(&b, gtk::PositionType::Right, me.project_entries(&path));
                }
            });
            let click = context.clone();
            ui::on_right_click(&button, move || click());
            ui::on_menu_key(&button, move || context());
            row.append(&button);
            let forget = ui::icon_button("close", px(16), &tf!("Esquecer projeto {}", name), "round");
            let (me, folder) = (Rc::downgrade(self), folder.clone());
            forget.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    if projects::remove(&folder).is_err() {
                        me.notices.say("alert", tr("Projetos"), tr("Não consegui alterar a lista de projetos."), None);
                    }
                    glib::idle_add_local_once(move || me.fill_projects());
                }
            });
            row.append(&forget);
            self.projects_list.append(&row);
        }
        self.stack.set_visible_child_name("projects");
        if let Some(first) = self.projects_list.first_child().and_then(|r| r.first_child()) {
            first.grab_focus();
        }
    }

    // Busca.

    fn search(self: &Rc<Self>, text: &str) {
        let mine = self.ticket.fetch_add(1, Ordering::Relaxed) + 1;
        let query = text.trim().to_string();
        // Quem começa a digitar nos detalhes do clima volta à largura normal
        // e deixa de pedir a previsão detalhada.
        self.sky.close_page();
        self.set_width(self.plan.get().map_or(WIDTH, |p| p.width));
        if query.is_empty() {
            self.stack.set_visible_child_name("home");
            return;
        }
        let prefs = self.config.get().menu.clone();
        let hits: Vec<Row> = match prefs.find_apps {
            true => apps::search(&self.apps.borrow(), &query, 5).into_iter().cloned().map(Row::App).collect(),
            false => Vec::new(),
        };
        let pages = if prefs.find_settings { find::search(&query, 3) } else { Vec::new() };
        *self.found.borrow_mut() = Results { apps: hits, pages, ..Default::default() };
        self.show_results(&query, false);
        self.stack.set_visible_child_name("results");
        if query.chars().count() < 2 {
            return;
        }
        if prefs.find_files {
            let (me, ticket, query) = (self.clone(), self.ticket.clone(), query.clone());
            glib::spawn_future_local(async move {
                // Espera a pessoa terminar de digitar antes de ler o disco.
                glib::timeout_future(std::time::Duration::from_millis(140)).await;
                if ticket.load(Ordering::Relaxed) != mine {
                    return;
                }
                let (t, q) = (ticket.clone(), query.clone());
                let files = gio::spawn_blocking(move || files::search(glib::home_dir(), q, 5, t, mine)).await.unwrap_or_default();
                if ticket.load(Ordering::Relaxed) == mine && !files.is_empty() {
                    me.found.borrow_mut().files = files;
                    me.show_results(&query, true);
                }
            });
        }
        if prefs.find_cloud && query.chars().count() > 2 && crate::system::has(accounts::PROGRAM) {
            let (me, ticket) = (self.clone(), self.ticket.clone());
            glib::spawn_future_local(async move {
                // O servidor é da pessoa: uma pergunta por palavra, e não por letra.
                glib::timeout_future(std::time::Duration::from_millis(450)).await;
                if ticket.load(Ordering::Relaxed) != mine {
                    return;
                }
                let cloud = accounts::search(&query, 5).await;
                if ticket.load(Ordering::Relaxed) == mine && !cloud.is_empty() {
                    me.found.borrow_mut().cloud = cloud;
                    me.show_results(&query, true);
                }
            });
        }
    }

    fn show_results(&self, query: &str, late: bool) {
        let before = late.then(|| row_at(&self.results, self.selection.selected())).flatten();
        let focused = GtkWindowExt::focus(&self.popup.window)
            .is_some_and(|w| w == self.results_view.clone().upcast::<gtk::Widget>() || w.is_ancestor(&self.results_view));
        let found = self.found.borrow();
        let mut rows = Vec::new();
        for (title, list) in [
            (tr("Aplicativos"), found.apps.clone()),
            (tr("Configurações"), found.pages.iter().cloned().map(Row::Page).collect()),
            (tr("Arquivos"), found.files.iter().cloned().map(Row::File).collect()),
            ("Nextcloud", found.cloud.iter().cloned().map(Row::Cloud).collect()),
        ] {
            if !list.is_empty() {
                rows.push(Row::Header(title.into()));
                rows.extend(list);
            }
        }
        if self.config.get().menu.find_web {
            rows.push(Row::Header(tr("Web").into()));
            rows.push(Row::Web(query.into()));
        }
        if rows.is_empty() {
            rows.push(Row::Header(tr("Nada encontrado").into()));
        }
        // O arquivo, a página da internet ou o aplicativo que a pessoa escolheu
        // pode ter mudado de posição. Não deixe o Enter abrir outra coisa.
        let selected = result_selection(&rows, before.as_ref().and_then(Row::result_key));
        replace(&self.results, rows);
        self.selection.set_selected(selected);
        if selected != gtk::INVALID_LIST_POSITION {
            let flags = if late && focused { gtk::ListScrollFlags::FOCUS } else { gtk::ListScrollFlags::NONE };
            self.results_view.scroll_to(selected, flags, None);
        } else {
            self.results_view.scroll_to(0, gtk::ListScrollFlags::NONE, None);
        }
    }

    fn move_selection(&self, step: i32) {
        let n = self.results.n_items() as i32;
        let mut i = self.selection.selected() as i32;
        loop {
            i += step;
            if i < 0 || i >= n {
                return;
            }
            if !matches!(row_at(&self.results, i as u32), Some(Row::Header(_)) | None) {
                self.results_view.scroll_to(i as u32, gtk::ListScrollFlags::SELECT, None);
                return;
            }
        }
    }

    fn activate(&self, row: &Row) {
        match row {
            Row::Header(_) => return,
            Row::App(a) => apps::launch(&a.info),
            Row::Page(p) => crate::settings_page(p.id),
            Row::File(f) => apps::open_uri(&gio::File::for_path(&f.path).uri()),
            Row::Cloud(f) => apps::open_uri(&f.uri),
            Row::Web(q) => {
                let q = glib::Uri::escape_string(q, None, false);
                apps::open_uri(&self.config.get().web_search.replace("%s", &q));
            }
        }
        self.popup.close();
    }

    // Sessão.

    /// Reiniciar, desligar e sair perguntam antes, para não perder trabalho por engano.
    fn session_button(self: &Rc<Self>, icon: &str, text: &'static str, action: power::Action) -> gtk::Button {
        let b = ui::icon_button(icon, px(20), text, "round-action");
        b.set_focus_on_click(false);
        let me = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            if !matches!(action, power::Action::Suspend | power::Action::Lock) {
                return dialog::confirm(action);
            }
            glib::spawn_future_local(async move {
                match power::run(action).await {
                    Ok(()) => me.popup.close(),
                    Err(e) => {
                        eprintln!("wind-shell: {text}: {e}");
                        me.say(tr("O sistema não aceitou o pedido"));
                    }
                }
            });
        });
        b
    }

    // Ordem da lista.

    fn show_order(&self) {
        self.order_text.set_label(if self.config.get().by_category { tr("Categorias") } else { tr("A a Z") });
    }

    fn choose_order(self: &Rc<Self>, anchor: &gtk::Button) {
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let pop =
            gtk::Popover::builder().child(&list).has_arrow(false).css_classes(["wind-menu"]).position(gtk::PositionType::Bottom).build();
        let now = self.config.get().by_category;
        for (text, by_category) in [(tr("A a Z"), false), (tr("Categorias"), true)] {
            let line = gtk::Box::builder().spacing(24).build();
            let label = ui::label(text, "menu-text");
            label.set_hexpand(true);
            line.append(&label);
            let check = Icon::new("check", px(16));
            check.set_opacity(if by_category == now { 1.0 } else { 0.0 });
            line.append(&check);
            let b = gtk::Button::builder().child(&line).css_classes(["menu-row"]).build();
            let (me, p) = (Rc::downgrade(self), pop.downgrade());
            b.connect_clicked(move |_| {
                let me = me.clone();
                glib::idle_add_local_once(move || {
                    if let Some(me) = me.upgrade().filter(|me| me.popup.is_open()) {
                        me.config.set_by_category(by_category);
                        me.show_order();
                        me.fill_list();
                    }
                });
                if let Some(p) = p.upgrade().filter(|p| p.is_mapped()) {
                    p.popdown();
                }
            });
            list.append(&b);
        }
        ui::show(&pop, anchor);
    }
}

fn file_icon(path: &std::path::Path, is_dir: bool) -> gio::Icon {
    if is_dir {
        return gio::ThemedIcon::new("folder").upcast();
    }
    gio::content_type_get_icon(&gio::content_type_guess(Some(path), None::<&[u8]>).0)
}

fn row_at(model: &gio::ListStore, pos: u32) -> Option<Row> {
    let obj = model.item(pos)?.downcast::<glib::BoxedAnyObject>().ok()?;
    let row = obj.borrow::<Row>().clone();
    Some(row)
}

fn replace(store: &gio::ListStore, rows: Vec<Row>) {
    let rows: Vec<glib::BoxedAnyObject> = rows.into_iter().map(glib::BoxedAnyObject::new).collect();
    store.splice(0, store.n_items(), &rows);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_results_keep_the_selected_file_or_web_query() {
        let header = Row::Header("Arquivos".into());
        let file = Row::File(files::Found { path: "/home/teste/relatorio".into(), is_dir: false });
        let cloud = Row::Cloud(accounts::Found {
            name: "relatorio".into(),
            folder: "".into(),
            is_dir: false,
            uri: "https://example.test/relatorio".into(),
        });
        let web = Row::Web("relatorio".into());
        let rows = [header.clone(), file.clone(), cloud.clone(), web.clone()];
        assert_eq!(result_selection(&rows, web.result_key()), 3);
        assert_eq!(result_selection(&rows, file.result_key()), 1);
        assert_eq!(result_selection(&rows, cloud.result_key()), 2);
        assert_eq!(result_selection(&rows, None), 1);
        let web_only = [Row::Header("Web".into()), web.clone()];
        assert_eq!(result_selection(&web_only, None), gtk::INVALID_LIST_POSITION);
        assert_eq!(result_selection(&web_only, web.result_key()), 1);
        assert_eq!(result_selection(&[header], None), gtk::INVALID_LIST_POSITION);
    }

    #[test]
    fn every_combination_has_one_arrangement() {
        let styles = [Style::Off, Style::Card, Style::Pill];
        for (favorites, clock) in [(true, true), (true, false), (false, true), (false, false)] {
            for sky in styles {
                let p = Plan::new(favorites, clock, sky);
                // O que está ligado aparece, e nada aparece sem estar ligado.
                assert_eq!((p.favorites, p.clock, p.sky.is_some()), (favorites, clock, sky != Style::Off));
                // O quadro só toma o lugar do relógio quando não há relógio.
                assert_eq!(p.sky == Some(Shape::Focus), sky == Style::Card && !clock);
                assert_eq!(p.sky == Some(Shape::Card), sky == Style::Card && clock);
                assert_eq!(p.below(), clock || sky == Style::Card);
                assert_eq!(p.width == WIDTH, favorites);
                // A pílula inteira precisa de espaço ao lado dos botões.
                assert_eq!(p.sky == Some(Shape::Tiny), sky == Style::Pill && p.width == NARROW);
            }
        }
        // O antigo "só a lista".
        assert_eq!(Plan::new(false, false, Style::Off), Plan { favorites: false, clock: false, sky: None, width: NARROW });
    }
}
