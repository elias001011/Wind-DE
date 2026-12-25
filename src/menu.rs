//! Menu iniciar: busca, favoritos, relógio, lista de aplicativos e sessão.

use crate::clock::{self, Clock};
use crate::config::Config;
use crate::icon::Icon;
use crate::ui::{self, Popup, px};
use crate::{apps, dialog, dock, files, power, weather};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const WIDTH: i32 = 760;
const LIST_WIDTH: i32 = 258;
/// Largura do menu só com a lista.
const NARROW: i32 = 430;

#[derive(Clone)]
enum Row {
    Header(String),
    App(apps::App),
    File(files::Found),
    Web(String),
}

pub struct Menu {
    pub popup: Popup,
    config: Config,
    dock: Rc<dock::Dock>,
    apps: RefCell<Vec<apps::App>>,
    stale: Cell<bool>,
    entry: gtk::Entry,
    stack: gtk::Stack,
    favorites: gtk::Grid,
    favorites_empty: gtk::Label,
    fav_scroll: gtk::ScrolledWindow,
    clock_card: gtk::Box,
    sky: Sky,
    order_text: gtk::Label,
    hint: gtk::Label,
    list: gio::ListStore,
    list_view: gtk::ListView,
    results: gio::ListStore,
    selection: gtk::SingleSelection,
    results_view: gtk::ListView,
    ticket: Arc<AtomicU64>,
}

impl Menu {
    pub fn new(app: &gtk::Application, config: Config, dock: Rc<dock::Dock>, clock: &Clock) -> Rc<Self> {
        let popup = Popup::new(app, "wind-menu", ui::Spot::Middle);
        popup.panel.add_css_class("start-menu");
        let prefs = config.get().menu.clone();
        let width = if prefs.side_panel { WIDTH } else { NARROW };
        popup.panel.set_size_request(px(width), ui::menu_height(ui::screen().map_or(1080, |s| s.1)));
        popup.panel.set_spacing(px(16));

        // Busca.
        let search = gtk::Box::builder().css_classes(["search"]).spacing(px(14)).build();
        let entry = gtk::Entry::builder().placeholder_text("Pesquisar").hexpand(true).has_frame(false).build();
        search.append(&Icon::new("search", px(20)));
        search.append(&entry);
        popup.panel.append(&search);

        let stack = gtk::Stack::builder().vexpand(true).build();
        popup.panel.append(&stack);

        // Lado 1: favoritos, relógio e sessão.
        let home = gtk::Box::builder().spacing(px(22)).build();
        let side = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).build();
        let fav_card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(10)).build();
        fav_card.append(&ui::label("Favoritos", "section"));
        let favorites = gtk::Grid::builder().column_homogeneous(true).row_spacing(px(4)).valign(gtk::Align::Start).build();
        let favorites_empty = ui::label("Clique com o botão direito em um aplicativo para trazê-lo para cá.", "dim");
        favorites_empty.set_wrap(true);
        // Quatro linhas à vista; com mais favoritos, a área rola.
        let fav_scroll = gtk::ScrolledWindow::builder()
            .child(&favorites)
            .vexpand(true)
            .margin_bottom(px(10))
            .hscrollbar_policy(gtk::PolicyType::External)
            .build();
        fav_card.append(&fav_scroll);
        fav_card.append(&favorites_empty);
        side.append(&fav_card);

        let clock_card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["clock-card"]).build();
        let time = ui::label("", "big-time");
        let date = ui::label("", "big-date");
        clock_card.append(&time);
        clock_card.append(&date);
        time.set_visible(prefs.clock);
        date.set_visible(prefs.clock);
        // Relógio de um lado, clima do outro.
        let line = gtk::Box::builder().build();
        let sky = Sky::new();
        clock_card.set_hexpand(true);
        clock_card.set_valign(gtk::Align::Center);
        sky.root.set_valign(gtk::Align::Center);
        sky.root.set_visible(false);
        line.append(&clock_card);
        line.append(&sky.root);
        let clock_card = line;
        side.append(&clock_card);
        clock.on_tick(move || {
            time.set_label(&clock::time());
            date.set_label(&clock::date());
        });

        let session = gtk::Box::builder().spacing(px(8)).css_classes(["session"]).margin_top(px(16)).build();
        // Só aparece quando o sistema recusa um pedido.
        let hint = ui::label("", "hint");
        hint.set_wrap(true);
        hint.set_lines(2);
        hint.set_max_width_chars(16);
        if prefs.side_panel {
            side.append(&session);
            home.append(&side);
        }

        // Lado 2: todos os aplicativos.
        let all =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["all-apps"]).overflow(gtk::Overflow::Hidden).build();
        if prefs.side_panel {
            all.set_width_request(px(LIST_WIDTH));
            all.set_hexpand(false);
        } else {
            all.set_hexpand(true);
        }
        let order_text = ui::label("", "order-text");
        order_text.set_hexpand(true);
        let order_line = gtk::Box::builder().build();
        order_line.append(&order_text);
        order_line.append(&Icon::new("down", px(17)));
        let order =
            gtk::Button::builder().child(&order_line).css_classes(["order"]).tooltip_text("Mudar a ordem").focus_on_click(false).build();
        all.append(&order);
        let list = gio::ListStore::new::<glib::BoxedAnyObject>();
        let list_view = gtk::ListView::builder()
            .model(&gtk::NoSelection::new(Some(list.clone())))
            .single_click_activate(true)
            .css_classes(["apps"])
            .build();
        all.append(&gtk::ScrolledWindow::builder().child(&list_view).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());
        if prefs.side_panel {
            home.append(&all);
        } else {
            // Só a lista: os botões de sessão descem para baixo dela.
            let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).build();
            all.set_vexpand(true);
            col.append(&all);
            col.append(&session);
            home.append(&col);
        }
        stack.add_named(&home, Some("home"));

        // Resultados da busca.
        let results = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::builder().model(&results).autoselect(false).can_unselect(true).build();
        let results_view = gtk::ListView::builder().model(&selection).single_click_activate(true).css_classes(["apps", "results"]).build();
        stack.add_named(
            &gtk::ScrolledWindow::builder().child(&results_view).hscrollbar_policy(gtk::PolicyType::Never).build(),
            Some("results"),
        );

        let me = Rc::new(Menu {
            popup,
            config,
            dock,
            apps: RefCell::default(),
            stale: Cell::new(true),
            entry,
            stack,
            favorites,
            favorites_empty,
            fav_scroll,
            clock_card,
            sky,
            order_text,
            hint,
            list,
            list_view,
            results,
            selection,
            results_view,
            ticket: Arc::default(),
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
            ("restart", "Reiniciar", power::Action::Restart),
            ("power", "Desligar", power::Action::PowerOff),
            ("moon", "Suspender", power::Action::Suspend),
            ("lock", "Bloquear", power::Action::Lock),
            ("exit", "Sair", power::Action::Exit),
        ] {
            session.append(&me.session_button(icon, text, action));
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
                return glib::Propagation::Proceed;
            }
            me.move_selection(step);
            glib::Propagation::Stop
        });
        self.entry.add_controller(keys);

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

        let me = Rc::downgrade(self);
        gio::AppInfoMonitor::get().connect_changed(move |_| {
            if let Some(me) = me.upgrade() {
                me.stale.set(true);
            }
        });
        let me = Rc::downgrade(self);
        self.popup.on_change(move |open| {
            let Some(me) = me.upgrade() else { return };
            me.hint.set_label("");
            if open {
                if me.stale.replace(false) {
                    *me.apps.borrow_mut() = apps::all();
                    me.fill_list();
                    me.fill_favorites();
                }
                me.entry.set_text("");
                me.stack.set_visible_child_name("home");
                me.list_view.scroll_to(0, gtk::ListScrollFlags::NONE, None);
                me.entry.grab_focus();
                me.show_weather();
            } else {
                me.ticket.fetch_add(1, Ordering::Relaxed);
            }
        });
    }

    // Listas.

    fn fill_list(&self) {
        let apps = self.apps.borrow();
        let mut rows: Vec<Row> = Vec::with_capacity(apps.len() + 12);
        if self.config.get().by_category {
            let mut cats: Vec<&str> = apps.iter().map(|a| a.category).collect();
            cats.sort_by_key(|c| (*c == "Outros", apps::fold(c)));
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

    fn fill_favorites(self: &Rc<Self>) {
        while let Some(c) = self.favorites.first_child() {
            self.favorites.remove(&c);
        }
        let ids = self.config.get().favorites.clone();
        let apps = self.apps.borrow();
        let found: Vec<_> = ids.iter().filter_map(|id| apps.iter().find(|a| &a.id == id)).cloned().collect();
        self.favorites.set_visible(!found.is_empty());
        self.favorites_empty.set_visible(found.is_empty());
        // Com poucos favoritos eles crescem um pouco e o relógio ocupa o meio, para não sobrar um vazio.
        let few = found.len() <= 8;
        let clock = self.config.get().menu.clock;
        let icon = px(if few { 64 } else { 54 });
        self.favorites.set_row_spacing(px(if few { 10 } else { 4 }) as u32);
        self.fav_scroll.set_vexpand(!few);
        self.fav_scroll.set_propagate_natural_height(few);
        self.clock_card.set_vexpand(few || !clock);
        self.clock_card.set_valign(if few { gtk::Align::Center } else { gtk::Align::End });
        if few {
            self.clock_card.add_css_class("few")
        } else {
            self.clock_card.remove_css_class("few")
        }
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
                me.app_options(row.upcast_ref(), move || {
                    let obj = it.upgrade()?.item()?.downcast::<glib::BoxedAnyObject>().ok()?;
                    let row = obj.borrow::<Row>().clone();
                    if let Row::App(a) = row { Some(a) } else { None }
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
            match &*data {
                Row::Header(t) => name.set_label(t),
                Row::App(a) => {
                    name.set_label(&a.name);
                    ui::set_app_icon(&image, a.info.icon().as_ref());
                }
                Row::File(f) => {
                    let file = f.path.file_name().unwrap_or_default().to_string_lossy();
                    name.set_label(&file);
                    let home = glib::home_dir();
                    let parent = f.path.parent().unwrap_or(&f.path);
                    let shown = match parent.strip_prefix(&home) {
                        Ok(p) if p.as_os_str().is_empty() => "Pasta pessoal".to_string(),
                        Ok(p) => p.display().to_string(),
                        Err(_) => parent.display().to_string(),
                    };
                    detail.set_label(&shown);
                    detail.set_visible(true);
                    let icon = if f.is_dir {
                        gio::ThemedIcon::new("folder").upcast()
                    } else {
                        gio::content_type_get_icon(&gio::content_type_guess(Some(&f.path), None::<&[u8]>).0)
                    };
                    image.set_from_gicon(&icon);
                }
                Row::Web(q) => {
                    name.set_label(&format!("Pesquisar “{q}” na web"));
                    icons.set_visible_child_name("own");
                }
            }
        });
        f
    }

    /// Botão direito em um aplicativo: favoritos e dock.
    fn app_options(self: &Rc<Self>, widget: &gtk::Widget, app: impl Fn() -> Option<apps::App> + 'static) {
        let me = Rc::downgrade(self);
        let anchor = widget.downgrade();
        let show = Rc::new(move |x: f64, y: f64| {
            let (Some(me), Some(w), Some(a)) = (me.upgrade(), anchor.upgrade(), app()) else { return };
            let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
            let pop = gtk::Popover::builder().child(&list).has_arrow(false).css_classes(["wind-menu"]).halign(gtk::Align::Start).build();
            pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            let fav = me.config.get().favorites.contains(&a.id);
            let pin = me.config.get().pinned.contains(&a.id);
            for (text, favorite) in [
                (if fav { "Tirar dos favoritos" } else { "Adicionar aos favoritos" }, true),
                (if pin { "Tirar da dock" } else { "Fixar na dock" }, false),
            ] {
                let b = gtk::Button::builder().child(&ui::label(text, "menu-text")).css_classes(["menu-row"]).build();
                let (me, id, p) = (Rc::downgrade(&me), a.id.clone(), pop.downgrade());
                b.connect_clicked(move |_| {
                    if let Some(p) = p.upgrade() {
                        p.popdown();
                    }
                    let (me, id) = (me.clone(), id.clone());
                    glib::idle_add_local_once(move || {
                        let Some(me) = me.upgrade() else { return };
                        if favorite {
                            me.config.toggle_favorite(&id);
                            me.fill_favorites();
                        } else {
                            me.config.toggle_pinned(&id);
                            me.dock.rebuild();
                        }
                    });
                });
                list.append(&b);
            }
            pop.set_parent(&w);
            pop.connect_closed(|p| {
                let p = p.clone();
                glib::idle_add_local_once(move || p.unparent());
            });
            pop.popup();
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

    // Busca.

    fn search(self: &Rc<Self>, text: &str) {
        let mine = self.ticket.fetch_add(1, Ordering::Relaxed) + 1;
        let query = text.trim().to_string();
        if query.is_empty() {
            self.stack.set_visible_child_name("home");
            return;
        }
        let prefs = self.config.get().menu.clone();
        let hits: Vec<Row> = match prefs.find_apps {
            true => apps::search(&self.apps.borrow(), &query, 5).into_iter().cloned().map(Row::App).collect(),
            false => Vec::new(),
        };
        self.show_results(&query, hits.clone(), Vec::new());
        self.stack.set_visible_child_name("results");
        if query.chars().count() < 2 || !prefs.find_files {
            return;
        }
        let (me, ticket) = (self.clone(), self.ticket.clone());
        glib::spawn_future_local(async move {
            // Espera a pessoa terminar de digitar antes de ler o disco.
            glib::timeout_future(std::time::Duration::from_millis(140)).await;
            if ticket.load(Ordering::Relaxed) != mine {
                return;
            }
            let (t, q) = (ticket.clone(), query.clone());
            let found = gio::spawn_blocking(move || files::search(glib::home_dir(), q, 5, t, mine)).await.unwrap_or_default();
            if ticket.load(Ordering::Relaxed) == mine && !found.is_empty() {
                me.show_results(&query, hits, found);
            }
        });
    }

    fn show_results(&self, query: &str, apps: Vec<Row>, files: Vec<files::Found>) {
        let before = self.selection.selected();
        let mut rows = Vec::new();
        let kept = apps.len();
        if !apps.is_empty() {
            rows.push(Row::Header("Aplicativos".into()));
            rows.extend(apps);
        }
        if !files.is_empty() {
            rows.push(Row::Header("Arquivos".into()));
            rows.extend(files.iter().cloned().map(Row::File));
        }
        if self.config.get().menu.find_web {
            rows.push(Row::Header("Web".into()));
            rows.push(Row::Web(query.into()));
        }
        if rows.is_empty() {
            rows.push(Row::Header("Nada encontrado".into()));
        }
        replace(&self.results, rows);
        // Quando os arquivos chegam depois, não tira a seleção de um aplicativo já escolhido.
        let keep = !files.is_empty() && before != gtk::INVALID_LIST_POSITION && before as usize <= kept;
        self.selection.set_selected(if keep { before.max(1) } else { 1 });
        self.results_view.scroll_to(0, gtk::ListScrollFlags::NONE, None);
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
            Row::File(f) => apps::open_uri(&gio::File::for_path(&f.path).uri()),
            Row::Web(q) => {
                let q = glib::Uri::escape_string(q, None, false);
                apps::open_uri(&self.config.get().web_search.replace("%s", &q));
            }
        }
        self.popup.close();
    }

    // Clima.

    /// Mostra o que já se sabe e, se estiver velho, busca de novo. Com o menu fechado nada roda.
    fn show_weather(self: &Rc<Self>) {
        let prefs = self.config.get().menu.clone();
        let Some(place) = prefs.place.filter(|_| prefs.weather) else { return self.sky.root.set_visible(false) };
        let known = weather::known(&place);
        self.sky.set(&place, known.as_ref());
        if known.is_some_and(|w| w.fresh(weather::now())) || self.sky.busy.replace(true) {
            return;
        }
        let me = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let p = place.clone();
            let got = gio::spawn_blocking(move || weather::fetch(&p)).await;
            let Some(me) = me.upgrade() else { return };
            me.sky.busy.set(false);
            match got {
                Ok(Ok(w)) => me.sky.set(&place, Some(&w)),
                Ok(Err(e)) => me.sky.failed(&e),
                Err(_) => {}
            }
        });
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
                        me.hint.set_label("O sistema não aceitou o pedido");
                    }
                }
            });
        });
        b
    }

    // Ordem da lista.

    fn show_order(&self) {
        self.order_text.set_label(if self.config.get().by_category { "Categorias" } else { "A a Z" });
    }

    fn choose_order(self: &Rc<Self>, anchor: &gtk::Button) {
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let pop =
            gtk::Popover::builder().child(&list).has_arrow(false).css_classes(["wind-menu"]).position(gtk::PositionType::Bottom).build();
        let now = self.config.get().by_category;
        for (text, by_category) in [("A a Z", false), ("Categorias", true)] {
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
                if let Some(p) = p.upgrade() {
                    p.popdown();
                }
                if let Some(me) = me.upgrade() {
                    me.config.set_by_category(by_category);
                    me.show_order();
                    me.fill_list();
                }
            });
            list.append(&b);
        }
        pop.set_parent(anchor);
        pop.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        pop.popup();
    }
}

/// Clima ao lado do relógio.
struct Sky {
    root: gtk::Button,
    icon: Icon,
    now: gtk::Label,
    text: gtk::Label,
    range: gtk::Label,
    busy: Cell<bool>,
}

impl Sky {
    fn new() -> Self {
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let top = gtk::Box::builder().spacing(px(8)).halign(gtk::Align::End).build();
        let icon = Icon::new("cloud", px(34));
        let now = ui::label("", "sky-now");
        top.append(&icon);
        top.append(&now);
        let text = ui::label("", "sky-text");
        let range = ui::label("", "sky-text");
        for l in [&text, &range] {
            l.set_xalign(1.0);
            l.set_max_width_chars(20);
        }
        col.append(&top);
        col.append(&text);
        col.append(&range);
        // O serviço pede que a fonte dos dados fique a um clique.
        let root = gtk::Button::builder().child(&col).css_classes(["sky"]).build();
        root.set_focus_on_click(false);
        root.connect_clicked(|_| apps::open_uri(weather::SOURCE));
        Sky { root, icon, now, text, range, busy: Cell::new(false) }
    }

    fn set(&self, place: &weather::Place, w: Option<&weather::Weather>) {
        let city = place.name.split(',').next().unwrap_or(&place.name);
        self.root.set_visible(true);
        self.root.set_tooltip_text(Some(&format!("{}\nDados de Open-Meteo.com", place.name)));
        let Some(w) = w else {
            self.icon.set("cloud");
            self.now.set_label("");
            self.text.set_label(city);
            return self.range.set_label("Buscando…");
        };
        let (icon, sky) = w.sky();
        self.icon.set(icon);
        self.now.set_label(&weather::degrees(w.now));
        self.text.set_label(&format!("{city}, {}", sky.to_lowercase()));
        // Sem internet fica o último valor, com a hora dele.
        let old = glib::DateTime::from_unix_local(w.at).ok().filter(|_| !w.fresh(weather::now()));
        self.range.set_label(&match old {
            Some(at) => format!("Visto {}", clock::ago(&at)),
            None => format!("{} a {}", weather::degrees(w.low), weather::degrees(w.high)),
        });
    }

    fn failed(&self, why: &str) {
        if self.now.label().is_empty() {
            self.range.set_label(why);
        }
    }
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
