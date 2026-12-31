//! Bandeja: aplicativos em segundo plano, pelos padrões StatusNotifierItem e dbusmenu.
//! A caixinha abre pela setinha da ilha, que só aparece quando há algum aplicativo ali.

use crate::ui::{self, Popup, px};
use crate::{apps, bus, images, markup};
use bus::{Props, PropsExt};
use gtk::glib::{Variant, prelude::*};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const XML: &str = r#"<node><interface name="org.kde.StatusNotifierWatcher">
<method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
<method name="RegisterStatusNotifierHost"><arg type="s" direction="in"/></method>
<property name="RegisteredStatusNotifierItems" type="as" access="read"/>
<property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
<property name="ProtocolVersion" type="i" access="read"/>
<signal name="StatusNotifierItemRegistered"><arg type="s"/></signal>
<signal name="StatusNotifierItemUnregistered"><arg type="s"/></signal>
<signal name="StatusNotifierHostRegistered"/>
</interface></node>"#;

/// Limites contra um aplicativo com defeito.
const MAX_ITEMS: usize = 40;
const MAX_PER_SENDER: usize = 8;
const MAX_ENTRIES: usize = 400;

struct Item {
    owner: String,
    path: String,
    props: RefCell<Props>,
    button: gtk::Button,
    image: gtk::Image,
    /// Muda a cada leitura, para uma resposta atrasada não valer.
    round: Cell<u32>,
    _watches: Vec<bus::Watch>,
}

type OnCount = Box<dyn Fn(usize)>;

pub struct Tray {
    pub popup: Popup,
    flow: gtk::FlowBox,
    bus: RefCell<Option<gio::DBusConnection>>,
    items: RefCell<Vec<Rc<Item>>>,
    on_count: RefCell<Option<OnCount>>,
}

impl Tray {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        let popup = Popup::new(app, "wind-tray", ui::Spot::Corner);
        popup.panel.add_css_class("tray");
        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .homogeneous(true)
            .max_children_per_line(5)
            .activate_on_single_click(false)
            .build();
        popup.panel.append(&flow);
        let me = Rc::new(Tray { popup, flow, bus: RefCell::default(), items: RefCell::default(), on_count: RefCell::default() });
        let m = me.clone();
        glib::spawn_future_local(async move { m.serve().await });
        me
    }

    /// Avisa quantos ícones há para mostrar.
    pub fn on_count(&self, f: impl Fn(usize) + 'static) {
        *self.on_count.borrow_mut() = Some(Box::new(f));
        self.tell();
    }

    fn tell(&self) {
        let n = self.items.borrow().iter().filter(|i| i.button.parent().is_some_and(|p| p.get_visible())).count();
        // Largura exata: uma linha com até cinco.
        self.flow.set_min_children_per_line(1);
        self.flow.set_max_children_per_line(n.clamp(1, 5) as u32);
        self.flow.set_min_children_per_line(n.clamp(1, 5) as u32);
        if n == 0 {
            self.popup.close();
        }
        if let Some(f) = &*self.on_count.borrow() {
            f(n);
        }
    }

    async fn serve(self: Rc<Self>) {
        let Some(c) = bus::session().await else { return };
        *self.bus.borrow_mut() = Some(c.clone());
        let (me, me2) = (Rc::downgrade(&self), Rc::downgrade(&self));
        let done = c
            .register_object(WATCHER_PATH, &bus::interface(XML))
            .method_call(move |_, sender, _, _, method, args, call| {
                if let (Some(me), Some(sender), "RegisterStatusNotifierItem") = (me.upgrade(), sender, method) {
                    me.register(sender, args.child_value(0).str().unwrap_or_default());
                }
                call.return_value(None);
            })
            .property(move |_, _, _, _, name| match name {
                "RegisteredStatusNotifierItems" => {
                    let all = me2.upgrade().map(|m| m.items.borrow().iter().map(|i| format!("{}{}", i.owner, i.path)).collect::<Vec<_>>());
                    all.unwrap_or_default().to_variant()
                }
                "ProtocolVersion" => 0i32.to_variant(),
                _ => true.to_variant(),
            })
            .build();
        if let Err(e) = done {
            return eprintln!("wind-shell: bandeja: {e}");
        }
        let own = |name: &str| {
            let _ = gio::bus_own_name_on_connection(&c, name, gio::BusNameOwnerFlags::NONE, |_, _| {}, |_, _| {});
        };
        own(&format!("org.kde.StatusNotifierHost-{}-1", std::process::id()));
        // Os aplicativos se registram de novo quando este nome aparece.
        own(WATCHER);
        let _ = c.emit_signal(None, WATCHER_PATH, WATCHER, "StatusNotifierHostRegistered", None);
    }

    /// O aplicativo informa um nome no barramento ou só o caminho do objeto dele.
    fn register(self: &Rc<Self>, sender: &str, service: &str) {
        let (owner, path) = place(sender, service);
        if !glib::Variant::is_object_path(&path) || !gio::dbus_is_name(&owner) {
            return;
        }
        if self.items.borrow().len() >= MAX_ITEMS
            || self.items.borrow().iter().filter(|i| i.owner == owner).count() >= MAX_PER_SENDER
            || self.items.borrow().iter().any(|i| i.owner == owner && i.path == path)
        {
            return;
        }
        let Some(c) = self.bus.borrow().clone() else { return };
        let image = gtk::Image::builder().pixel_size(px(38)).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        let button = gtk::Button::builder().child(&image).css_classes(["tray-item"]).build();

        let (me, o, p) = (Rc::downgrade(self), owner.clone(), path.clone());
        let gone = bus::watch_gone(&c, &owner, move || {
            if let Some(me) = me.upgrade() {
                me.remove(&o, &p);
            }
        });
        let (me, o, p) = (Rc::downgrade(self), owner.clone(), path.clone());
        let news = c.subscribe_to_signal(Some(&owner), Some(ITEM), None, Some(&path), None, gio::DBusSignalFlags::NONE, move |_| {
            if let Some(me) = me.upgrade()
                && let Some(i) = me.find(&o, &p)
            {
                me.refresh(i);
            }
        });
        let item = Rc::new(Item { owner, path, props: RefCell::default(), button, image, round: Cell::new(0), _watches: vec![gone, news] });
        self.wire(&item);
        self.flow.append(&item.button);
        if let Some(p) = item.button.parent() {
            p.set_visible(false);
            p.set_focusable(false);
        }
        self.items.borrow_mut().push(item.clone());
        let name = format!("{}{}", item.owner, item.path);
        let _ = c.emit_signal(None, WATCHER_PATH, WATCHER, "StatusNotifierItemRegistered", Some(&(name,).to_variant()));
        self.refresh(item);
    }

    fn find(&self, owner: &str, path: &str) -> Option<Rc<Item>> {
        self.items.borrow().iter().find(|i| i.owner == owner && i.path == path).cloned()
    }

    fn remove(&self, owner: &str, path: &str) {
        let Some(i) = self.find(owner, path) else { return };
        self.items.borrow_mut().retain(|x| !Rc::ptr_eq(x, &i));
        if let Some(p) = i.button.parent() {
            self.flow.remove(&p);
        }
        if let Some(c) = &*self.bus.borrow() {
            let name = format!("{owner}{path}");
            let _ = c.emit_signal(None, WATCHER_PATH, WATCHER, "StatusNotifierItemUnregistered", Some(&(name,).to_variant()));
        }
        self.tell();
    }

    fn refresh(self: &Rc<Self>, i: Rc<Item>) {
        let Some(c) = self.bus.borrow().clone() else { return };
        i.round.set(i.round.get() + 1);
        let (mine, me) = (i.round.get(), self.clone());
        glib::spawn_future_local(async move {
            let Some(p) = get_all(&c, &i.owner, &i.path, ITEM).await else {
                // Um objeto que nunca respondeu não ocupa uma vaga invisível para sempre.
                if i.round.get() == mine && i.props.borrow().is_empty() {
                    me.remove(&i.owner, &i.path);
                }
                return;
            };
            if i.round.get() != mine {
                return;
            }
            let hidden = p.text("Status") == "Passive";
            let tip = p.get("ToolTip").and_then(|t| t.get::<(String, Variant, String, String)>().map(|t| t.2)).unwrap_or_default();
            let name = [p.text("Title"), tip, p.text("Id")].into_iter().find(|s| !s.trim().is_empty()).unwrap_or_default();
            let name = markup::cut(&name, 80);
            i.button.set_tooltip_text(Some(&name));
            i.button.update_property(&[gtk::accessible::Property::Label(&name)]);
            show_icon(&i.image, &p);
            *i.props.borrow_mut() = p;
            if let Some(b) = i.button.parent() {
                b.set_visible(!hidden);
            }
            me.tell();
        });
    }

    fn wire(self: &Rc<Self>, i: &Rc<Item>) {
        for button in [1u32, 2, 3] {
            let click = gtk::GestureClick::builder().button(button).build();
            let (me, weak) = (Rc::downgrade(self), Rc::downgrade(i));
            click.connect_released(move |_, _, _, _| {
                if let (Some(me), Some(i)) = (me.upgrade(), weak.upgrade()) {
                    me.press(i, button);
                }
            });
            // O botão do GTK fica com o clique esquerdo; aqui valem os três.
            click.set_propagation_phase(gtk::PropagationPhase::Capture);
            i.button.add_controller(click);
        }
        let (me, i2) = (Rc::downgrade(self), Rc::downgrade(i));
        // Enter ou espaço com o foco no ícone.
        i.button.connect_activate(move |_| {
            if let (Some(me), Some(i)) = (me.upgrade(), i2.upgrade()) {
                me.press(i, 1);
            }
        });
        let (me, weak) = (Rc::downgrade(self), Rc::downgrade(i));
        ui::on_menu_key(&i.button, move || {
            if let (Some(me), Some(i)) = (me.upgrade(), weak.upgrade()) {
                me.press(i, 3);
            }
        });
    }

    fn press(self: &Rc<Self>, i: Rc<Item>, button: u32) {
        let Some(c) = self.bus.borrow().clone() else { return };
        let me = self.clone();
        glib::spawn_future_local(async move {
            let (menu, only_menu) = {
                let p = i.props.borrow();
                (p.text("Menu"), p.flag("ItemIsMenu"))
            };
            let has_menu = menu.len() > 1;
            let ask = |method: &'static str| {
                let args = (0i32, 0i32).to_variant();
                let (c, owner, path) = (c.clone(), i.owner.clone(), i.path.clone());
                async move { c.call_future(Some(&owner), &path, ITEM, method, Some(&args), None, gio::DBusCallFlags::NO_AUTO_START, 3000).await }
            };
            let done = match button {
                1 if !(only_menu && has_menu) => ask("Activate").await.is_ok(),
                2 => ask("SecondaryActivate").await.is_ok(),
                _ => false,
            };
            if done || button == 2 {
                me.popup.close();
            } else if has_menu {
                me.open_menu(&c, &i, menu).await;
            } else if ask("ContextMenu").await.is_ok() {
                me.popup.close();
            }
        });
    }

    // Menu do aplicativo.

    async fn open_menu(self: &Rc<Self>, c: &gio::DBusConnection, i: &Rc<Item>, path: String) {
        let menu = Rc::new(Remote { conn: c.clone(), owner: i.owner.clone(), path });
        let root = menu.layout(0).await;
        if !self.popup.is_open() || root.is_empty() {
            return;
        }
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let scroll = gtk::ScrolledWindow::builder()
            .overlay_scrolling(false)
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .propagate_natural_width(true)
            .max_content_height(px(560))
            .build();
        let pop = gtk::Popover::builder().child(&scroll).has_arrow(false).css_classes(["wind-menu"]).position(ui::away()).build();
        ui::offset_away(&pop, px(8));
        self.fill_menu(&pop, &list, menu, root, None);
        ui::show(&pop, &i.button);
    }

    /// `back` traz o título e as entradas do nível de cima, dentro de um submenu.
    fn fill_menu(self: &Rc<Self>, pop: &gtk::Popover, list: &gtk::Box, menu: Rc<Remote>, entries: Vec<Entry>, back: Option<Rc<Back>>) {
        ui::clear(list);
        let line = |text: &str, before: Option<&str>, after: Option<&str>| {
            let l = gtk::Box::builder().spacing(px(10)).build();
            if let Some(i) = before {
                l.append(&crate::icon::Icon::new(i, px(15)));
            }
            let t = ui::label(text, "menu-text");
            t.set_hexpand(true);
            t.set_max_width_chars(44);
            l.append(&t);
            if let Some(i) = after {
                l.append(&crate::icon::Icon::new(i, px(15)));
            }
            gtk::Button::builder().child(&l).css_classes(["menu-row"]).build()
        };
        if let Some(b) = back {
            let row = line(&b.title, Some("back"), None);
            let (me, p, l, m) = (self.clone(), pop.downgrade(), list.downgrade(), menu.clone());
            row.connect_clicked(move |_| {
                if let (Some(p), Some(l)) = (p.upgrade(), l.upgrade()) {
                    me.fill_menu(&p, &l, m.clone(), b.entries.clone(), b.up.clone());
                }
            });
            list.append(&row);
            list.append(&gtk::Box::builder().css_classes(["menu-line"]).build());
        }
        // Só pede espaço para as marcas quando alguma entrada pode ser marcada.
        let marks = entries.iter().any(|e| e.checked.is_some());
        for e in &entries {
            if e.line {
                list.append(&gtk::Box::builder().css_classes(["menu-line"]).build());
                continue;
            }
            let mark = marks.then_some(if e.checked == Some(true) { "check" } else { "" });
            let row = line(&e.text, mark, e.parent.then_some("next"));
            row.set_sensitive(e.enabled);
            let (me, p, l, m, e) = (self.clone(), pop.downgrade(), list.downgrade(), menu.clone(), e.clone());
            let up = Rc::new(Back { title: e.text.clone(), entries: entries.clone(), up: None });
            row.connect_clicked(move |_| {
                let (Some(p), Some(l)) = (p.upgrade(), l.upgrade()) else { return };
                if !e.parent {
                    m.clicked(e.id);
                    p.popdown();
                    return me.popup.close();
                }
                let (me, m, up, id) = (me.clone(), m.clone(), up.clone(), e.id);
                glib::spawn_future_local(async move {
                    let inner = m.layout(id).await;
                    if p.is_visible() && !inner.is_empty() {
                        me.fill_menu(&p, &l, m, inner, Some(up));
                    }
                });
            });
            list.append(&row);
        }
    }
}

struct Back {
    title: String,
    entries: Vec<Entry>,
    up: Option<Rc<Back>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    id: i32,
    text: String,
    enabled: bool,
    line: bool,
    checked: Option<bool>,
    parent: bool,
}

/// Menu que mora em outro programa.
struct Remote {
    conn: gio::DBusConnection,
    owner: String,
    path: String,
}

impl Remote {
    async fn ask(&self, method: &str, args: Variant) -> Option<Variant> {
        self.conn
            .call_future(Some(&self.owner), &self.path, MENU, method, Some(&args), None, gio::DBusCallFlags::NO_AUTO_START, 3000)
            .await
            .ok()
    }

    async fn layout(&self, id: i32) -> Vec<Entry> {
        // Alguns aplicativos só montam o menu depois deste aviso.
        self.ask("AboutToShow", (id,).to_variant()).await;
        self.event(id, "opened");
        let Some(v) = self.ask("GetLayout", (id, 1i32, Vec::<String>::new()).to_variant()).await else { return Vec::new() };
        if v.type_().as_str() != "(u(ia{sv}av))" {
            return Vec::new();
        }
        v.child_value(1).child_value(2).iter().take(MAX_ENTRIES).filter_map(|e| entry(&e.as_variant()?)).collect()
    }

    fn event(&self, id: i32, kind: &'static str) {
        let args = (id, kind, 0i32.to_variant(), (glib::real_time() / 1_000_000) as u32).to_variant();
        let flags = gio::DBusCallFlags::NO_AUTO_START;
        self.conn.call(Some(&self.owner), &self.path, MENU, "Event", Some(&args), None, flags, 3000, gio::Cancellable::NONE, |_| {});
    }

    fn clicked(&self, id: i32) {
        self.event(id, "clicked");
    }
}

/// Uma entrada do menu. `None` quando está oculta.
fn entry(v: &Variant) -> Option<Entry> {
    if v.type_().as_str() != "(ia{sv}av)" {
        return None;
    }
    let p: Props = v.child_value(1).get()?;
    let on = |k: &str| p.get(k).and_then(|v| v.get::<bool>()).unwrap_or(true);
    if !on("visible") {
        return None;
    }
    let state = p.get("toggle-state").and_then(|v| v.get::<i32>()).unwrap_or(-1);
    Some(Entry {
        id: v.child_value(0).get()?,
        text: markup::cut(&mnemonic(&p.text("label")), 120),
        enabled: on("enabled"),
        line: p.text("type") == "separator",
        checked: (!p.text("toggle-type").is_empty()).then_some(state == 1),
        parent: p.text("children-display") == "submenu",
    })
}

/// Tira a marca da tecla de atalho: "_Sair" vira "Sair" e "a__b" vira "a_b".
fn mnemonic(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '_' {
            if it.peek() == Some(&'_') {
                it.next();
                out.push('_');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Nome e caminho de quem se registrou.
fn place(sender: &str, service: &str) -> (String, String) {
    if service.starts_with('/') {
        return (sender.into(), service.into());
    }
    match service.find('/') {
        // O nome fornecido nunca autoriza invocar os métodos de outra conexão.
        Some(i) => (sender.into(), service[i..].into()),
        // O nome próprio do aplicativo pode ser outro; quem chamou é sempre o dono certo.
        None => (sender.into(), "/StatusNotifierItem".into()),
    }
}

async fn get_all(c: &gio::DBusConnection, owner: &str, path: &str, iface: &str) -> Option<Props> {
    let args = (iface,).to_variant();
    let flags = gio::DBusCallFlags::NO_AUTO_START;
    let v = c.call_future(Some(owner), path, "org.freedesktop.DBus.Properties", "GetAll", Some(&args), None, flags, 5000).await.ok()?;
    v.child_value(0).get()
}

fn show_icon(img: &gtk::Image, p: &Props) {
    let attention = p.text("Status") == "NeedsAttention";
    let size = img.pixel_size();
    for prefix in if attention { ["Attention", ""] } else { ["", ""] } {
        let name = p.text(&format!("{prefix}IconName"));
        if !name.is_empty() {
            if name.starts_with('/') {
                if let Some(t) = images::from_file(name.as_ref()) {
                    return img.set_paintable(Some(&t));
                }
                if let Some(i) = images::drawing(name.as_ref()) {
                    return img.set_from_gicon(&i);
                }
            } else {
                // Primeiro a pasta de ícones do próprio aplicativo, sem misturar com o tema da pessoa.
                let own = p.text("IconThemePath");
                if own.starts_with('/') {
                    let theme = gtk::IconTheme::builder().search_path([own.as_str()]).build();
                    if theme.has_icon(&name) {
                        let (dir, flags) = (gtk::TextDirection::None, gtk::IconLookupFlags::empty());
                        let found = theme.lookup_icon(&name, &[], size, img.scale_factor(), dir, flags);
                        if let Some(f) = found.file().and_then(|f| f.path()).filter(|f| f.starts_with(&own)) {
                            if let Some(t) = images::from_file(&f) {
                                return img.set_paintable(Some(&t));
                            }
                            if let Some(i) = images::drawing(&f) {
                                return img.set_from_gicon(&i);
                            }
                        }
                    }
                }
                if gtk::IconTheme::for_display(&img.display()).has_icon(&name) {
                    return img.set_icon_name(Some(&name));
                }
            }
        }
        if let Some(t) = p.get(&format!("{prefix}IconPixmap")).and_then(|v| images::from_tray(v, size * img.scale_factor())) {
            return img.set_paintable(Some(&t));
        }
    }
    let app = [p.text("Id"), p.text("Title")].iter().find_map(|n| apps::for_window(n)).and_then(|a| a.icon());
    ui::set_app_icon(img, app.as_ref());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quem_se_registrou() {
        assert_eq!(place(":1.5", "/org/ayatana/x"), (":1.5".into(), "/org/ayatana/x".into()));
        assert_eq!(place(":1.5", "org.kde.StatusNotifierItem-9-1"), (":1.5".into(), "/StatusNotifierItem".into()));
        assert_eq!(place(":1.5", ":1.7/algo"), (":1.5".into(), "/algo".into()));
    }

    #[test]
    fn entradas_do_menu() {
        assert_eq!(mnemonic("_Sair a__b_"), "Sair a_b");
        let e = |props: Vec<(&str, Variant)>| {
            let p: Props = props.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            entry(&(7i32, p, Vec::<Variant>::new()).to_variant())
        };
        assert_eq!(e(vec![("visible", false.to_variant())]), None);
        let v = e(vec![("label", "_Abrir".to_variant()), ("toggle-type", "checkmark".to_variant()), ("toggle-state", 1i32.to_variant())])
            .unwrap();
        assert_eq!((v.id, v.text.as_str(), v.enabled, v.checked, v.parent), (7, "Abrir", true, Some(true), false));
        assert!(entry(&"x".to_variant()).is_none());
    }
}
