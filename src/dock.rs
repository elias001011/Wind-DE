//! Dock: botão iniciar, aplicativos fixados e aplicativos abertos.

use crate::areas::Places;
use crate::config::{Config, Side};
use crate::i18n::tr;
use crate::opening::Opening;
use crate::ui::{self, px};
use crate::{apps, store, wl};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

pub struct Dock {
    pub window: gtk::ApplicationWindow,
    pub start: gtk::ToggleButton,
    /// Abre a tela das áreas de trabalho. Só aparece se a pessoa quiser.
    pub areas: gtk::ToggleButton,
    /// O que vai dentro da janela: a dock, ou a barra inteira com a ilha.
    pub shell: gtk::Box,
    pub pill: gtk::Box,
    /// Espaço que os ícones têm ao longo da barra, sem contar o botão da Wind.
    room: Cell<i32>,
    row: gtk::Box,
    config: Config,
    windows: RefCell<BTreeMap<u32, (String, wl::Window)>>,
    buttons: RefCell<Vec<Item>>,
    icon_size: Cell<i32>,
    /// Avisa quando a lista de janelas muda.
    listeners: RefCell<Vec<Box<dyn Fn()>>>,
    /// Avisa quando uma janela chega às barras ou sai delas.
    pub on_cover: RefCell<Option<Box<dyn Fn(bool)>>>,
    /// Áreas de trabalho e a de cada janela.
    pub places: Rc<Places>,
}

struct Item {
    id: String,
    pinned: bool,
    button: gtk::Button,
    dot: gtk::Box,
}

/// Um ícone escolhido só altera a dock. A cópia pequena fica na pasta de preferências.
fn icon_file(id: &str) -> Option<PathBuf> {
    let key = glib::compute_checksum_for_string(glib::ChecksumType::Sha256, id)?;
    Some(glib::user_config_dir().join("wind/dock-icons").join(format!("{key}.png")))
}

fn custom_icon(id: &str) -> Option<gio::Icon> {
    let path = icon_file(id).filter(|p| p.is_file())?;
    Some(gio::FileIcon::new(&gio::File::for_path(path)).upcast())
}

impl Dock {
    pub fn new(app: &gtk::Application, config: Config) -> Rc<Self> {
        let window = ui::bar(app, "wind-dock");
        let shell = gtk::Box::builder().build();
        let pill = gtk::Box::builder().css_classes(["pill", "dock"]).build();
        // Both launchers share the same optical size and follow bar scaling.
        let launcher_size = 38;
        let start = gtk::ToggleButton::builder()
            .child(&ui::bar_icon("wind", launcher_size))
            .css_classes(["dock-item", "start"])
            .tooltip_text(tr("Menu iniciar"))
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let areas = gtk::ToggleButton::builder()
            .child(&ui::bar_icon("layers", launcher_size))
            .css_classes(["dock-item", "start"])
            .tooltip_text(tr("Áreas de trabalho"))
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        start.update_property(&[gtk::accessible::Property::Label(tr("Menu iniciar"))]);
        areas.update_property(&[gtk::accessible::Property::Label(tr("Áreas de trabalho"))]);
        let row = gtk::Box::builder().spacing(px(4)).build();
        pill.append(&start);
        pill.append(&areas);
        pill.append(&row);
        window.set_child(Some(&Opening::new(&shell)));

        let dock = Rc::new(Dock {
            window,
            shell,
            pill,
            room: Cell::new(0),
            start,
            areas,
            row,
            config,
            windows: RefCell::default(),
            buttons: RefCell::default(),
            icon_size: Cell::new(px(48)),
            listeners: RefCell::default(),
            on_cover: RefCell::default(),
            places: Rc::default(),
        });
        dock
    }

    /// Refaz a dock para a aparência em uso. `room` é o espaço ao longo da barra.
    pub fn lay(self: &Rc<Self>, room: i32) {
        self.pill.set_orientation(ui::axis());
        self.row.set_orientation(ui::axis());
        self.start.set_visible(ui::look().start);
        self.areas.set_visible(ui::look().areas);
        self.room.set(room);
        self.buttons.borrow_mut().clear();
        self.rebuild();
    }

    /// Recebe da thread do Wayland as janelas que abrem, mudam e fecham.
    pub fn listen(self: &Rc<Self>, rx: async_channel::Receiver<wl::Event>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            while let Ok(ev) = rx.recv().await {
                let mut structure = false;
                match ev {
                    wl::Event::Changed(id, w) => {
                        let known = me.windows.borrow().get(&id).filter(|(_, o)| o.app_id == w.app_id).map(|(k, _)| k.clone());
                        structure = known.is_none();
                        me.places.born(id);
                        let key = known.unwrap_or_else(|| {
                            apps::for_window(&w.app_id).and_then(|a| a.id()).map(|s| s.to_string()).unwrap_or_else(|| w.app_id.clone())
                        });
                        if me.windows.borrow_mut().insert(id, (key, w)).is_none() {
                            crate::games::window_opened();
                        }
                    }
                    wl::Event::Covered(on) => {
                        if let Some(f) = me.on_cover.borrow().as_ref() {
                            f(on);
                        }
                        continue;
                    }
                    wl::Event::Suspend => {
                        crate::energy::run(crate::power::Action::Suspend);
                        continue;
                    }
                    wl::Event::Areas(list) => {
                        me.places.set_areas(list);
                        me.settle();
                        continue;
                    }
                    wl::Event::Closed(id) => {
                        me.places.forget(id);
                        let gone = me.windows.borrow_mut().remove(&id);
                        structure |= gone.is_some();
                        if gone.is_some_and(|(_, w)| w.app_id == store::APP_ID) && !me.has_window(store::APP_ID) {
                            let weak = Rc::downgrade(&me);
                            store::closed(move || weak.upgrade().is_none_or(|me| me.has_window(store::APP_ID)));
                        }
                    }
                }
                if structure {
                    me.rebuild()
                } else {
                    me.refresh()
                }
                me.settle();
            }
        });
    }

    fn has_window(&self, app_id: &str) -> bool {
        self.windows.borrow().values().any(|(_, w)| w.app_id == app_id)
    }

    /// Depois que as mudanças acabam de chegar, avisa quem acompanha as janelas.
    pub fn settle(self: &Rc<Self>) {
        let me = self.clone();
        self.places.settle(move || {
            me.places.learn(me.active());
            me.places.tidy(&me.all_windows());
            me.listeners.borrow().iter().for_each(|f| f());
        });
    }

    /// A janela em uso.
    pub fn active(&self) -> Option<u32> {
        self.windows.borrow().iter().find(|(_, (_, w))| w.active && !w.minimized).map(|(id, _)| *id)
    }

    /// Todas as janelas: número, aplicativo e a janela.
    pub fn all_windows(&self) -> Vec<(u32, String, wl::Window)> {
        self.windows.borrow().iter().map(|(id, (key, w))| (*id, key.clone(), w.clone())).collect()
    }

    pub fn on_windows(&self, f: impl Fn() + 'static) {
        self.listeners.borrow_mut().push(Box::new(f));
    }

    /// Há um jogo ou vídeo em tela cheia em uso?
    pub fn fullscreen(&self) -> bool {
        self.windows.borrow().values().any(|(_, w)| w.fullscreen && w.active && !w.minimized)
    }

    /// Há uma janela em tela cheia, mesmo que a pessoa esteja em outra?
    pub fn fullscreen_open(&self) -> bool {
        self.windows.borrow().values().any(|(_, w)| w.fullscreen && !w.minimized)
    }

    /// Traz para a frente uma janela do aplicativo, ou abre o aplicativo se não houver nenhuma.
    pub fn show_app(&self, id: &str) {
        match self.windows_of(id).last() {
            Some(w) => w.activate(),
            None => {
                if let Some(i) = apps::find(id) {
                    apps::launch(&i);
                }
            }
        }
    }

    fn windows_of(&self, id: &str) -> Vec<wl::Window> {
        self.windows.borrow().values().filter(|(k, _)| k == id).map(|(_, w)| w.clone()).collect()
    }

    /// Refaz a fila de ícones quando muda quem aparece nela.
    pub fn rebuild(self: &Rc<Self>) {
        let mut ids: Vec<String> = self.config.get().pinned.iter().filter(|i| apps::find(i).is_some()).cloned().collect();
        for (k, _) in self.windows.borrow().values() {
            if !ids.contains(k) {
                ids.push(k.clone());
            }
        }
        if {
            let data = self.config.get();
            self.buttons.borrow().iter().map(|b| (&b.id, b.pinned)).eq(ids.iter().map(|id| (id, data.pinned.contains(id))))
        } {
            return self.refresh();
        }
        // Com muitos aplicativos abertos os ícones encolhem, para a dock não encostar na ilha.
        let most = ui::bar_px(48);
        self.icon_size.set((self.room.get() / ids.len().max(1) as i32 - ui::bar_px(12)).clamp(px(20).min(most), most));
        ui::clear(&self.row);
        let items: Vec<Item> = ids.into_iter().map(|id| self.item(id)).collect();
        for i in &items {
            self.row.append(&i.button);
        }
        *self.buttons.borrow_mut() = items;
        // Encolhe a janela junto quando um aplicativo sai da fila.
        ui::fit_bar(&self.window);
        self.refresh();
    }

    fn item(self: &Rc<Self>, id: String) -> Item {
        let info = apps::find(&id);
        // Janela sem aplicativo conhecido (um jogo, por exemplo): usa o título e o ícone que houver.
        let (name, icon) = match &info {
            Some(i) => (i.display_name().to_string(), i.icon()),
            None => {
                let title = self.windows_of(&id).first().map(|w| w.title.clone()).filter(|t| !t.is_empty());
                (title.unwrap_or_else(|| id.clone()), Some(apps::icon_for_unknown(&id)))
            }
        };
        let icon = custom_icon(&id).or(icon);
        let (h, v) = match ui::look().side {
            Side::Bottom => (gtk::Align::Center, gtk::Align::End),
            Side::Top => (gtk::Align::Center, gtk::Align::Start),
            Side::Left => (gtk::Align::Start, gtk::Align::Center),
            Side::Right => (gtk::Align::End, gtk::Align::Center),
        };
        let dot = gtk::Box::builder().css_classes(["dot"]).halign(h).valign(v).can_target(false).build();
        let over = gtk::Overlay::builder().child(&ui::app_image(icon.as_ref(), self.icon_size.get())).build();
        over.add_overlay(&dot);
        let button = gtk::Button::builder().child(&over).css_classes(["dock-item"]).tooltip_text(&name).build();
        button.set_halign(gtk::Align::Center);
        button.set_valign(gtk::Align::Center);
        button.update_property(&[gtk::accessible::Property::Label(&name)]);

        let me = self.clone();
        let key = id.clone();
        button.connect_clicked(move |_| me.click(&key));

        // Botão do meio abre outra janela; botão direito mostra as opções.
        let mid = gtk::GestureClick::builder().button(2).build();
        let key = id.clone();
        mid.connect_released(move |_, _, _, _| {
            if let Some(i) = apps::find(&key) {
                apps::launch(&i);
            }
        });
        button.add_controller(mid);
        let right = gtk::GestureClick::builder().button(3).build();
        let me = self.clone();
        let key = id.clone();
        let anchor = button.downgrade();
        right.connect_pressed(move |_, _, _, _| {
            if let Some(b) = anchor.upgrade() {
                me.context_menu(&b, &key);
            }
        });
        button.add_controller(right);
        let me = Rc::downgrade(self);
        let key = id.clone();
        let anchor = button.downgrade();
        ui::on_menu_key(&button, move || {
            if let (Some(me), Some(b)) = (me.upgrade(), anchor.upgrade()) {
                me.context_menu(&b, &key);
            }
        });
        // Só favoritos podem ser arrastados; uma queda nunca executa um aplicativo.
        let pinned = self.config.get().pinned.contains(&id);
        if pinned {
            let drag = gtk::DragSource::builder().actions(gdk::DragAction::MOVE).build();
            drag.set_propagation_phase(gtk::PropagationPhase::Capture);
            drag.set_content(Some(&gdk::ContentProvider::for_value(&format!("wind-pinned-app:{id}").to_value())));
            let icon = icon.clone();
            let size = self.icon_size.get();
            drag.connect_drag_begin(move |_, d| {
                d.set_hotspot(size / 2, size / 2);
                if let Ok(drag_icon) = gtk::DragIcon::for_drag(d).downcast::<gtk::DragIcon>() {
                    drag_icon.set_child(Some(&ui::app_image(icon.as_ref(), size)));
                }
            });
            button.add_controller(drag);
            let target = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::MOVE);
            let (me, anchor, id) = (Rc::downgrade(self), button.downgrade(), id.clone());
            target.connect_drop(move |_, value, x, y| {
                let (Some(me), Some(b), Ok(value)) = (me.upgrade(), anchor.upgrade(), value.get::<String>()) else { return false; };
                let Some(from) = value.strip_prefix("wind-pinned-app:") else { return false; };
                let after = if ui::look().side.vertical() { y > f64::from(b.height()) / 2.0 } else { x > f64::from(b.width()) / 2.0 };
                if !me.config.move_pinned(from, &id, after) { return false; }
                glib::idle_add_local_once(move || me.rebuild());
                true
            });
            button.add_controller(target);
        }
        Item { id, pinned, button, dot }
    }

    /// Super + 1 a 9: o mesmo que clicar naquele item da dock.
    pub fn press(&self, n: usize) {
        let id = self.buttons.borrow().get(n).map(|b| b.id.clone());
        if let Some(id) = id {
            self.click(&id);
        }
    }

    /// Leva o teclado para a dock.
    pub fn focus(&self) {
        // Segue a ordem visível: Iniciar, áreas de trabalho e aplicativos.
        ui::focus_bar(&self.window, &self.pill);
    }

    fn click(&self, id: &str) {
        let open = self.windows_of(id);
        match open.iter().position(|w| w.active && !w.minimized) {
            _ if open.is_empty() => {
                if let Some(i) = apps::find(id) {
                    apps::launch(&i);
                }
            }
            Some(_) if open.len() == 1 => open[0].minimize(),
            Some(i) => open[(i + 1) % open.len()].activate(),
            None => open[open.len() - 1].activate(),
        }
    }

    fn context_menu(self: &Rc<Self>, anchor: &gtk::Button, id: &str) {
        let mut all: Vec<ui::Entry> = Vec::new();
        let mut add = |text: &str, f: Box<dyn Fn()>| all.push((text.to_string(), f));
        let open = self.windows_of(id);
        if open.len() > 1 {
            for w in &open {
                let w2 = w.clone();
                let title = if w.title.is_empty() { tr("Janela") } else { &w.title };
                add(title, Box::new(move || w2.activate()));
            }
            add("", Box::new(|| {}));
        }
        if let Some(info) = apps::find(id) {
            // O que o aplicativo oferece já costuma ter "Nova janela".
            let own = apps::actions(&info);
            let new = tr("Nova janela");
            if open.is_empty() || !own.iter().any(|(t, _)| apps::fold(t).contains(&apps::fold(new))) {
                add(if open.is_empty() { tr("Abrir") } else { new }, Box::new(move || apps::launch(&info)));
            }
            own.into_iter().for_each(|(text, f)| add(&text, f));
            add("", Box::new(|| {}));
            let me = Rc::downgrade(self);
            let key = id.to_string();
            let pinned = self.config.get().pinned.iter().any(|p| p == id);
            add(
                if pinned { tr("Tirar da dock") } else { tr("Fixar na dock") },
                Box::new(move || {
                    if let Some(me) = me.upgrade() {
                        me.config.toggle_pinned(&key);
                        // Espera o menu sumir antes de refazer a fila que o segura.
                        glib::idle_add_local_once(move || me.rebuild());
                    }
                }),
            );
            if pinned {
                let me = Rc::downgrade(self);
                let key = id.to_string();
                add(tr("Trocar ícone"), Box::new(move || {
                    if let Some(me) = me.upgrade() { me.choose_icon(&key); }
                }));
                if custom_icon(id).is_some() {
                    let me = Rc::downgrade(self);
                    let key = id.to_string();
                    add(tr("Restaurar ícone"), Box::new(move || {
                        if let Some(me) = me.upgrade()
                            && let Some(path) = icon_file(&key)
                            && std::fs::remove_file(&path).is_ok()
                        {
                            glib::idle_add_local_once(move || me.refresh_icons());
                        }
                    }));
                }
                let pinned = self.config.get().pinned.iter().filter(|i| apps::find(i).is_some()).cloned().collect::<Vec<_>>();
                if let Some(at) = pinned.iter().position(|i| i == id) {
                    for (title, other, after) in [
                        (tr("Mover para trás"), at.checked_sub(1).and_then(|i| pinned.get(i)), false),
                        (tr("Mover para frente"), pinned.get(at + 1), true),
                    ] {
                        let Some(other) = other.cloned() else { continue; };
                        let (me, key) = (Rc::downgrade(self), id.to_string());
                        add(title, Box::new(move || {
                            if let Some(me) = me.upgrade() {
                                me.config.move_pinned(&key, &other, after);
                                glib::idle_add_local_once(move || me.rebuild());
                            }
                        }));
                    }
                }
            }
        }
        if !open.is_empty() {
            let all = open.clone();
            add(if open.len() > 1 { tr("Fechar todas") } else { tr("Fechar") }, Box::new(move || all.iter().for_each(|w| w.close())));
        }
        let pop = ui::filled(all);
        pop.set_position(ui::away());
        ui::offset_away(&pop, 8);
        ui::show(&pop, anchor);
    }

    fn refresh_icons(self: &Rc<Self>) {
        self.buttons.borrow_mut().clear();
        self.rebuild();
    }

    fn choose_icon(self: &Rc<Self>, id: &str) {
        let Some(path) = icon_file(id) else { return; };
        let me = self.clone();
        glib::idle_add_local_once(move || {
            glib::spawn_future_local(async move {
                let filter = gtk::FileFilter::new();
                filter.set_name(Some(tr("Imagens")));
                for mime in ["image/png", "image/jpeg", "image/tiff"] { filter.add_mime_type(mime); }
                let filters = gio::ListStore::new::<gtk::FileFilter>();
                filters.append(&filter);
                let dialog = gtk::FileDialog::builder().title(tr("Trocar ícone")).accept_label(tr("Usar")).filters(&filters).build();
                if let Some(pictures) = glib::user_special_dir(glib::UserDirectory::Pictures) {
                    dialog.set_initial_folder(Some(&gio::File::for_path(pictures)));
                }
                let Some(chosen) = dialog.open_future(None::<&gtk::Window>).await.ok().and_then(|f| f.path()) else { return; };
                let saved = gio::spawn_blocking(move || {
                    let Some(texture) = crate::images::from_file(&chosen) else { return false; };
                    let Some(dir) = path.parent() else { return false; };
                    if std::fs::create_dir_all(dir).is_err() { return false; }
                    // Uma tentativa interrompida não apaga o ícone que já estava em uso.
                    let temporary = dir.join(format!(".{}.png", glib::uuid_string_random()));
                    let saved = texture.save_to_png(&temporary).is_ok() && std::fs::rename(&temporary, &path).is_ok();
                    if !saved { let _ = std::fs::remove_file(&temporary); }
                    saved
                }).await.unwrap_or(false);
                if saved {
                    me.refresh_icons();
                } else {
                    let _ = crate::dialog::ask("wind-icone", "alert", tr("Não consegui usar essa imagem"), &[], &[], tr("Fechar")).await;
                }
            });
        });
    }

    /// Só atualiza as marcas de aberto e em uso.
    fn refresh(&self) {
        for b in self.buttons.borrow().iter() {
            let ws = self.windows_of(&b.id);
            let active = ws.iter().any(|w| w.active && !w.minimized);
            b.dot.set_visible(!ws.is_empty());
            if active { b.dot.add_css_class("active") } else { b.dot.remove_css_class("active") }
        }
    }
}

/// Mantém a dock em dia quando um aplicativo é instalado ou removido.
pub fn watch_apps(dock: &Rc<Dock>) -> gio::AppInfoMonitor {
    let m = gio::AppInfoMonitor::get();
    let d = dock.clone();
    m.connect_changed(move |_| d.rebuild());
    m
}
