//! Avisos dos aplicativos: serviço org.freedesktop.Notifications, aviso na tela e lista na ilha.
//! Nada é gravado em disco; a lista vive só na memória.

use crate::clock::{self, Clock};
use crate::config::Config;
use crate::dock::Dock;
use crate::i18n::tr;
use crate::icon::Icon;
use crate::ui::{self, Popup, px};
use crate::{apps, bus, images, markup};
use gtk::glib::{Variant, prelude::*};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

const PATH: &str = "/org/freedesktop/Notifications";
const NAME: &str = "org.freedesktop.Notifications";
const XML: &str = r#"<node><interface name="org.freedesktop.Notifications">
<method name="Notify">
  <arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
  <arg type="s" direction="in"/><arg type="as" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/>
  <arg type="u" direction="out"/>
</method>
<method name="CloseNotification"><arg type="u" direction="in"/></method>
<method name="GetCapabilities"><arg type="as" direction="out"/></method>
<method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/></method>
<signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
<signal name="ActionInvoked"><arg type="u"/><arg type="s"/></signal>
<signal name="ActivationToken"><arg type="u"/><arg type="s"/></signal>
</interface></node>"#;

/// Quantos avisos ficam na lista e quantos cabem na tela ao mesmo tempo.
const KEEP: usize = 50;
const TOASTS: usize = 3;

/// Motivos de fechamento definidos pelo padrão.
const EXPIRED: u32 = 1;
const DISMISSED: u32 = 2;
const CLOSED: u32 = 3;

#[derive(Clone)]
enum Picture {
    Texture(gdk::Texture),
    Icon(gio::Icon),
    Own(&'static str),
}

#[derive(Clone)]
struct Notice {
    id: u32,
    /// Nome único conferido pelo D-Bus. Ausente nos avisos internos.
    sender: Option<String>,
    /// Nome que o programa disse ter.
    program: String,
    /// Arquivo .desktop do aplicativo, quando dá para saber.
    app: Option<String>,
    title: String,
    body: String,
    picture: Picture,
    actions: Vec<(String, String)>,
    urgent: bool,
    transient: bool,
    /// Continua na lista mesmo depois de clicada.
    resident: bool,
    /// Tempo na tela. `None` fica até a pessoa fechar.
    stay: Option<Duration>,
    at: glib::DateTime,
    /// Avisos da própria Wind.
    own: Option<Rc<dyn Fn(&str)>>,
    /// Aparece mesmo sobre um jogo e com o "não perturbe" (bateria acabando).
    must_see: bool,
}

struct Toast {
    id: u32,
    must_see: bool,
    card: ui::Rise,
    /// Muda quando a contagem recomeça ou para.
    round: Rc<Cell<u32>>,
}

type OnState = Box<dyn Fn(bool, bool)>;

pub struct Notices {
    pub popup: Popup,
    config: Config,
    dock: Rc<Dock>,
    bus: RefCell<Option<gio::DBusConnection>>,
    /// Mais novos primeiro.
    list: RefCell<Vec<Rc<Notice>>>,
    next: Cell<u32>,
    unread: Cell<bool>,
    rows: gtk::Box,
    empty: gtk::Label,
    clear: gtk::Button,
    quiet: gtk::Switch,
    times: RefCell<Vec<(gtk::Label, glib::DateTime)>>,
    toast_window: gtk::ApplicationWindow,
    toast_box: gtk::Box,
    toasts: RefCell<Vec<Toast>>,
    on_state: RefCell<Option<OnState>>,
}

impl Notices {
    pub fn new(app: &gtk::Application, config: Config, dock: Rc<Dock>, clock: &Clock) -> Rc<Self> {
        let popup = Popup::new(app, "wind-notices", ui::Spot::Corner);
        popup.panel.add_css_class("notices");
        popup.panel.set_size_request(px(418), -1);

        let head = gtk::Box::builder().css_classes(["notices-head"]).build();
        let title = ui::label(tr("Notificações"), "notices-title");
        title.set_hexpand(true);
        head.append(&title);
        let clear = gtk::Button::builder().label(tr("Limpar")).css_classes(["text-button"]).build();
        head.append(&clear);
        popup.panel.append(&head);

        let rows = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(9)).build();
        let height = ui::screen().map_or(1080, |s| s.1);
        popup.panel.append(
            &gtk::ScrolledWindow::builder()
                .overlay_scrolling(false)
                .child(&rows)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height((height as f64 * 0.58) as i32)
                .build(),
        );
        let empty = gtk::Label::builder().label(tr("Nenhuma notificação")).css_classes(["empty"]).build();
        popup.panel.append(&empty);

        let foot = gtk::Box::builder().spacing(px(12)).css_classes(["notices-foot"]).build();
        foot.append(&Icon::new("bell-off", px(21)));
        let text = ui::label(tr("Não perturbe"), "menu-text");
        text.set_hexpand(true);
        foot.append(&text);
        let quiet = gtk::Switch::builder().active(config.get().quiet).valign(gtk::Align::Center).build();
        quiet.update_property(&[gtk::accessible::Property::Label(tr("Não perturbe"))]);
        foot.append(&quiet);
        popup.panel.append(&foot);

        let toast_window = ui::corner_window(app, "wind-toast");
        let toast_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(px(10))
            .css_classes(["halo"])
            .width_request(px(394) + 24)
            .build();
        toast_window.set_child(Some(&toast_box));

        let me = Rc::new(Notices {
            popup,
            config,
            dock,
            bus: RefCell::default(),
            list: RefCell::default(),
            next: Cell::new(1),
            unread: Cell::new(false),
            rows,
            empty,
            clear,
            quiet,
            times: RefCell::default(),
            toast_window,
            toast_box,
            toasts: RefCell::default(),
            on_state: RefCell::default(),
        });
        let m = Rc::downgrade(&me);
        me.clear.connect_clicked(move |_| {
            if let Some(m) = m.upgrade() {
                let ids: Vec<u32> = m.list.borrow().iter().map(|n| n.id).collect();
                ids.into_iter().for_each(|id| m.close(id, DISMISSED));
            }
        });
        let m = Rc::downgrade(&me);
        me.quiet.connect_active_notify(move |s| {
            if let Some(m) = m.upgrade() {
                m.config.set_quiet(s.is_active());
                m.tell();
            }
        });
        let m = Rc::downgrade(&me);
        me.popup.on_change(move |open| {
            let Some(m) = m.upgrade() else { return };
            if open {
                m.unread.set(false);
                m.hide_all_toasts();
                m.fill();
                m.tell();
            } else {
                ui::clear(&m.rows);
                m.times.borrow_mut().clear();
            }
        });
        let m = Rc::downgrade(&me);
        clock.on_tick(move || {
            if let Some(m) = m.upgrade() {
                m.times.borrow().iter().for_each(|(l, at)| l.set_label(&clock::ago(at)));
            }
        });
        let m = me.clone();
        glib::spawn_future_local(async move { m.serve().await });
        me
    }

    /// O mesmo que a chave no fim da lista.
    pub fn toggle_quiet(&self) {
        self.quiet.set_active(!self.quiet.is_active());
    }

    /// `f` recebe se há algo novo e se o "não perturbe" está ligado.
    pub fn on_state(&self, f: impl Fn(bool, bool) + 'static) {
        *self.on_state.borrow_mut() = Some(Box::new(f));
        self.tell();
    }

    fn tell(&self) {
        if let Some(f) = &*self.on_state.borrow() {
            f(self.unread.get() && !self.list.borrow().is_empty(), self.config.get().quiet);
        }
    }

    // Serviço.

    async fn serve(self: Rc<Self>) {
        let Some(c) = bus::session().await else { return };
        let me = Rc::downgrade(&self);
        let done = c
            .register_object(PATH, &bus::interface(XML))
            .method_call(move |_, sender, _, _, method, args, call| match me.upgrade() {
                Some(me) => me.answer(sender, method, &args, call),
                None => bus::refuse(call, "org.freedesktop.DBus.Error.Failed", "encerrando"),
            })
            .build();
        if let Err(e) = done {
            return eprintln!("wind-shell: avisos: {e}");
        }
        *self.bus.borrow_mut() = Some(c.clone());
        let lost = |_: gio::DBusConnection, name: &str| eprintln!("wind-shell: outro programa já cuida dos avisos ({name})");
        let _ = gio::bus_own_name_on_connection(&c, NAME, gio::BusNameOwnerFlags::NONE, |_, _| {}, lost);
    }

    fn answer(self: &Rc<Self>, sender: Option<&str>, method: &str, args: &Variant, call: gio::DBusMethodInvocation) {
        match method {
            "Notify" => match sender.filter(|s| s.starts_with(':')).and_then(|s| self.read(s, args)) {
                Some((n, replaces)) => {
                    let me = self.clone();
                    glib::spawn_future_local(async move {
                        let replaces = if me.may_replace(&n, replaces).await { replaces } else { 0 };
                        let id = me.add(n, replaces);
                        call.return_value(Some(&(id,).to_variant()));
                    });
                }
                None => bus::refuse(call, "org.freedesktop.DBus.Error.InvalidArgs", "aviso inválido"),
            },
            "CloseNotification" => {
                let id = args.child_value(0).get().unwrap_or(0);
                // Um programa só pode tirar os próprios avisos, não os da Wind ou de outro programa.
                let ours = sender.is_some_and(|s| self.list.borrow().iter().any(|n| n.id == id && n.sender.as_deref() == Some(s)));
                if ours {
                    self.close(id, CLOSED);
                }
                call.return_value(None);
            }
            "GetCapabilities" => {
                let all = ["actions", "body", "body-markup", "icon-static", "persistence"].map(String::from).to_vec();
                call.return_value(Some(&(all,).to_variant()));
            }
            _ => call.return_value(Some(&("Wind", "Wind", env!("CARGO_PKG_VERSION"), "1.2").to_variant())),
        }
    }

    fn read(&self, sender: &str, args: &Variant) -> Option<(Notice, u32)> {
        type Args = (String, u32, String, String, String, Vec<String>, HashMap<String, Variant>, i32);
        let (name, replaces, icon, title, body, actions, hints, timeout) = args.get::<Args>()?;
        let flag = |k: &str| hints.get(k).is_some_and(|v| v.get::<bool>().unwrap_or(v.get::<i32>().unwrap_or(0) != 0));
        let text = |k: &str| hints.get(k).and_then(|v| v.str().map(str::to_string)).filter(|s| !s.is_empty());
        let urgency = hints.get("urgency").map_or(1, |v| v.get::<u8>().map(i64::from).or(v.get::<i32>().map(i64::from)).unwrap_or(1));

        let app = text("desktop-entry")
            .map(|d| format!("{}.desktop", d.trim_end_matches(".desktop")))
            .filter(|id| !id.contains('/') && apps::find(id).is_some())
            .or_else(|| apps::for_window(&name).and_then(|a| a.id()).map(|i| i.to_string()));

        let title = markup::cut(&title, 300).replace('\n', " ");
        let title = if title.trim().is_empty() { markup::cut(&name, 300).replace('\n', " ") } else { title };
        let n = Notice {
            id: 0,
            sender: Some(sender.to_string()),
            program: name,
            picture: picture(&hints, &icon, text("image-path").or_else(|| text("image_path")), app.as_deref()),
            app,
            title,
            body: markup::clean(&body),
            actions: actions.chunks_exact(2).filter(|p| p[0].len() <= 1024).take(8).map(|p| (p[0].clone(), markup::cut(&p[1], 60))).collect(),
            urgent: urgency >= 2,
            transient: flag("transient"),
            resident: flag("resident"),
            stay: stay(timeout, urgency),
            at: glib::DateTime::now_local().ok()?,
            own: None,
            must_see: false,
        };
        Some((n, replaces))
    }

    // Avisos da própria Wind.

    pub fn say(self: &Rc<Self>, icon: &'static str, title: &str, body: &str, click: Option<Rc<dyn Fn()>>) {
        self.own(Picture::Own(icon), title, body, &[], Rc::new(move |_| click.iter().for_each(|f| f())), false, -1);
    }

    /// Aviso com botões. O clique fora deles vale pelo primeiro.
    pub fn ask(self: &Rc<Self>, icon: &'static str, title: &str, body: &str, actions: &[(&str, &str)], f: impl Fn(&str) + 'static) -> u32 {
        self.own(Picture::Own(icon), title, body, actions, Rc::new(f), false, 0)
    }

    /// Aviso com uma imagem, sem nada para abrir.
    pub fn picture(self: &Rc<Self>, picture: gdk::Texture, title: &str, body: &str) {
        self.own(Picture::Texture(picture), title, body, &[], Rc::new(|_| {}), false, -1);
    }

    /// Aviso de um arquivo novo: o clique abre o arquivo, e um botão mostra ele na pasta.
    pub fn file(self: &Rc<Self>, picture: Option<gdk::Texture>, icon: &'static str, title: &str, body: &str, path: &Path) {
        let (path, actions) = (path.to_path_buf(), [("default", ""), ("pasta", tr("Mostrar na pasta"))]);
        let click = Rc::new(
            move |what: &str| if what == "pasta" { apps::show_in_folder(&path) } else { apps::open_uri(&gio::File::for_path(&path).uri()) },
        );
        let picture = picture.map_or(Picture::Own(icon), Picture::Texture);
        self.own(picture, title, body, &actions, click, false, -1);
    }

    /// Tira um aviso que perdeu o sentido.
    pub fn withdraw(self: &Rc<Self>, id: u32) {
        self.close(id, CLOSED);
    }

    /// Aviso que não pode esperar o jogo acabar.
    pub fn warn(self: &Rc<Self>, icon: &'static str, title: &str, body: &str) {
        self.own(Picture::Own(icon), title, body, &[], Rc::new(|_| {}), true, -1);
    }

    #[allow(clippy::too_many_arguments)]
    fn own(
        self: &Rc<Self>,
        picture: Picture,
        title: &str,
        body: &str,
        actions: &[(&str, &str)],
        click: Rc<dyn Fn(&str)>,
        must_see: bool,
        // Zero fica até alguém fechar.
        time: i32,
    ) -> u32 {
        let Ok(at) = glib::DateTime::now_local() else { return 0 };
        let n = Notice {
            id: 0,
            sender: None,
            program: String::new(),
            app: None,
            title: title.into(),
            body: markup::escape(body),
            picture,
            actions: actions.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect(),
            urgent: false,
            transient: false,
            resident: false,
            stay: stay(time, 1),
            at,
            own: Some(click),
            must_see,
        };
        self.add(n, 0)
    }

    // Lista.

    /// Um programa só troca os próprios avisos. O `notify-send -r` é outra conexão a cada vez, então também vale trocar
    /// o aviso de um programa de mesmo nome que já saiu do barramento. Com o dono ainda aberto, ninguém mexe.
    async fn may_replace(&self, n: &Notice, id: u32) -> bool {
        let old = self.list.borrow().iter().find(|o| id != 0 && o.id == id).cloned();
        let (Some(old), Some(c)) = (old, self.bus.borrow().clone()) else { return false };
        let Some(owner) = &old.sender else { return false };
        if old.sender == n.sender {
            return true;
        }
        let dbus = bus::object("org.freedesktop.DBus", "/org/freedesktop/DBus");
        let here = bus::call(&c, &dbus, "org.freedesktop.DBus", "NameHasOwner", Some(&(owner,).to_variant())).await;
        old.program == n.program && here.is_ok_and(|v| v.child_value(0).get() == Some(false))
    }

    /// `replaces` já passou por `may_replace`.
    fn add(self: &Rc<Self>, mut n: Notice, replaces: u32) -> u32 {
        let known = replaces != 0 && self.list.borrow().iter().any(|o| o.id == replaces);
        n.id = if known {
            replaces
        } else {
            let all = self.list.borrow();
            loop {
                let id = self.next.get();
                self.next.set(id.checked_add(1).unwrap_or(1));
                if !all.iter().any(|o| o.id == id) {
                    break id;
                }
            }
        };
        let n = Rc::new(n);
        let mut dropped = Vec::new();
        {
            let mut l = self.list.borrow_mut();
            l.retain(|o| o.id != n.id);
            l.insert(0, n.clone());
            while l.len() > KEEP {
                // Uma enxurrada de avisos de aplicativos não deve sumir com o aviso de bateria acabando.
                let oldest = l.iter().rposition(|o| !o.must_see).unwrap_or(l.len() - 1);
                dropped.push(l.remove(oldest));
            }
        }
        for old in dropped {
            self.hide_toast(old.id);
            self.signal_closed(&old, EXPIRED);
        }
        if self.popup.is_open() {
            self.fill();
        } else {
            self.unread.set(true);
            // Jogo em tela cheia, ou painel aberto no mesmo canto: o aviso vai direto para a lista.
            let fits = !self.dock.fullscreen() && !ui::corner_busy() && (n.urgent || !self.config.get().quiet);
            if (fits || n.must_see) && self.list.borrow().iter().any(|o| Rc::ptr_eq(o, &n)) {
                self.show_toast(&n);
            }
        }
        self.tell();
        n.id
    }

    fn close(self: &Rc<Self>, id: u32, reason: u32) {
        let found = {
            let mut l = self.list.borrow_mut();
            l.iter().position(|n| n.id == id).map(|i| l.remove(i))
        };
        self.hide_toast(id);
        if let Some(n) = found {
            self.signal_closed(&n, reason);
            if self.popup.is_open() {
                self.fill();
            }
            self.tell();
        }
    }

    fn signal_closed(&self, n: &Notice, reason: u32) {
        if let Some(sender) = &n.sender {
            self.emit(sender, "NotificationClosed", (n.id, reason).to_variant());
        }
    }

    fn emit(&self, recipient: &str, signal: &str, args: Variant) {
        if let Some(c) = &*self.bus.borrow() {
            let _ = c.emit_signal(Some(recipient), PATH, NAME, signal, Some(&args));
        }
    }

    fn fill(self: &Rc<Self>) {
        ui::clear(&self.rows);
        self.times.borrow_mut().clear();
        let list = self.list.borrow().clone();
        for n in &list {
            self.rows.append(&self.card(n, false));
        }
        self.empty.set_visible(list.is_empty());
        self.clear.set_visible(!list.is_empty());
    }

    /// Clique no aviso: faz o que o aplicativo pediu ou, sem pedido, traz o aplicativo para a frente.
    fn open(self: &Rc<Self>, n: &Rc<Notice>, action: Option<&str>) {
        if !self.list.borrow().iter().any(|o| Rc::ptr_eq(o, n)) {
            return; // a versão do cartão clicada já foi substituída
        }
        self.popup.close();
        if let Some(f) = &n.own {
            f(action.or(n.actions.first().map(|(k, _)| k.as_str())).unwrap_or_default());
        } else if let (Some(sender), Some(key)) =
            (&n.sender, action.or_else(|| n.actions.iter().any(|(k, _)| k == "default").then_some("default")))
        {
            // Licença para o aplicativo trazer a janela dele para a frente.
            let token = gdk::Display::default().and_then(|d| d.app_launch_context().startup_notify_id(None::<&gio::AppInfo>, &[]));
            if let Some(t) = token {
                self.emit(sender, "ActivationToken", (n.id, t.as_str()).to_variant());
            }
            self.emit(sender, "ActionInvoked", (n.id, key).to_variant());
        } else if let Some(app) = &n.app {
            self.dock.show_app(app);
        }
        if n.resident { self.hide_toast(n.id) } else { self.close(n.id, DISMISSED) }
    }

    fn card(self: &Rc<Self>, n: &Rc<Notice>, toast: bool) -> gtk::Widget {
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(12)).css_classes(["note"]).build();
        if toast {
            root.add_css_class("toast");
        }
        let line = gtk::Box::builder().spacing(px(16)).build();
        let size = px(46);
        let pic: gtk::Widget = match &n.picture {
            Picture::Texture(t) => gtk::Image::builder()
                .paintable(t)
                .pixel_size(size)
                .overflow(gtk::Overflow::Hidden)
                .valign(gtk::Align::Start)
                .build()
                .upcast(),
            Picture::Icon(i) => {
                let img = ui::app_image(Some(i), size);
                img.set_valign(gtk::Align::Start);
                img.upcast()
            }
            Picture::Own(name) => {
                let i = Icon::new(name, px(26));
                i.set_size_request(size, size);
                i.set_valign(gtk::Align::Start);
                i.upcast()
            }
        };
        line.append(&pic);

        let texts =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).valign(gtk::Align::Center).spacing(px(3)).build();
        let head = gtk::Box::builder().spacing(px(10)).build();
        let title = ui::label(&n.title, "note-title");
        title.set_hexpand(true);
        title.set_max_width_chars(1);
        head.append(&title);
        let when = ui::label(&clock::ago(&n.at), "note-time");
        when.set_halign(gtk::Align::End);
        let close = ui::icon_button("close", px(15), tr("Fechar"), "note-close");
        close.set_halign(gtk::Align::End);
        let corner = gtk::Overlay::builder().child(&when).build();
        corner.add_overlay(&close);
        corner.set_measure_overlay(&close, false);
        // Com o teclado no botão, a hora dá o lugar a ele, como com o mouse em cima.
        let time = when.downgrade();
        close.connect_state_flags_changed(move |b, _| {
            if let Some(t) = time.upgrade() {
                t.set_opacity(if b.state_flags().contains(gtk::StateFlags::FOCUS_VISIBLE) { 0.0 } else { 1.0 });
            }
        });
        head.append(&corner);
        texts.append(&head);
        if !n.body.is_empty() {
            let body = ui::label("", "note-body");
            body.set_markup(&n.body);
            body.set_wrap(true);
            body.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            body.set_lines(if toast { 3 } else { 6 });
            body.set_max_width_chars(1);
            body.set_hexpand(true);
            texts.append(&body);
        }
        line.append(&texts);
        root.append(&line);
        if !toast {
            self.times.borrow_mut().push((when, n.at.clone()));
        }

        let buttons: Vec<_> = n.actions.iter().filter(|(k, label)| k != "default" && !label.trim().is_empty()).take(3).collect();
        if !buttons.is_empty() {
            let row = gtk::Box::builder().spacing(px(8)).homogeneous(true).build();
            for (key, label) in buttons {
                let text = gtk::Label::builder().label(label).ellipsize(gtk::pango::EllipsizeMode::End).build();
                let b = gtk::Button::builder().child(&text).css_classes(["pill-button"]).build();
                let (me, n, key) = (Rc::downgrade(self), n.clone(), key.clone());
                b.connect_clicked(move |_| {
                    if let Some(me) = me.upgrade() {
                        me.open(&n, Some(&key));
                    }
                });
                row.append(&b);
            }
            root.append(&row);
        }

        let (me, id) = (Rc::downgrade(self), n.id);
        close.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.close(id, DISMISSED);
            }
        });
        let click = gtk::GestureClick::builder().button(1).build();
        let (me, n) = (Rc::downgrade(self), n.clone());
        click.connect_released(move |g, _, x, y| {
            let inside = g.widget().is_some_and(|w| w.contains(x, y));
            if let (Some(me), true) = (me.upgrade(), inside) {
                me.open(&n, None);
            }
        });
        root.add_controller(click);
        root.upcast()
    }

    // Avisos na tela.

    fn show_toast(self: &Rc<Self>, n: &Rc<Notice>) {
        self.hide_toast(n.id);
        while self.toasts.borrow().len() >= TOASTS {
            let oldest = self.toasts.borrow().iter().find(|t| !t.must_see || n.must_see).map(|t| t.id);
            let Some(oldest) = oldest else { return };
            self.leave(oldest);
        }
        let card = ui::Rise::new(&self.card(n, true));
        let (x, y) = ui::from_bar(px(ui::RISE));
        card.come_from(x, y);
        let round = Rc::new(Cell::new(0));
        let hover = gtk::EventControllerMotion::new();
        let r = round.clone();
        hover.connect_enter(move |_, _, _| r.set(r.get() + 1));
        let (me, id, stay) = (Rc::downgrade(self), n.id, n.stay);
        hover.connect_leave(move |_| {
            if let (Some(me), Some(_)) = (me.upgrade(), stay) {
                me.count(id, Duration::from_secs(3));
            }
        });
        card.add_controller(hover);
        self.toast_box.append(&card);
        self.toasts.borrow_mut().push(Toast { id, must_see: n.must_see, card: card.clone(), round });
        self.toast_window.set_default_size(-1, -1);
        ui::place_corner(&self.toast_window);
        card.show_up();
        self.toast_window.present();
        if let Some(t) = n.stay {
            self.count(n.id, t);
        }
    }

    fn count(self: &Rc<Self>, id: u32, time: Duration) {
        let Some(round) = self.toasts.borrow().iter().find(|t| t.id == id).map(|t| t.round.clone()) else { return };
        round.set(round.get() + 1);
        let (mine, me) = (round.get(), Rc::downgrade(self));
        glib::timeout_add_local_once(time, move || {
            if let (Some(me), true) = (me.upgrade(), round.get() == mine) {
                me.leave(id);
            }
        });
    }

    /// O tempo acabou: sai da tela e continua na lista, a não ser que seja passageiro.
    fn leave(self: &Rc<Self>, id: u32) {
        let transient = self.list.borrow().iter().any(|n| n.id == id && n.transient);
        if transient { self.close(id, EXPIRED) } else { self.hide_toast(id) }
    }

    fn hide_toast(self: &Rc<Self>, id: u32) {
        let gone = {
            let mut all = self.toasts.borrow_mut();
            all.iter().position(|t| t.id == id).map(|i| all.remove(i))
        };
        let Some(t) = gone else { return };
        t.round.set(t.round.get() + 1);
        t.card.set_can_target(false);
        let (me, card) = (Rc::downgrade(self), t.card.clone());
        t.card.go_away(move || {
            let Some(me) = me.upgrade() else { return };
            me.toast_box.remove(&card);
            me.toast_window.set_default_size(-1, -1);
            if me.toast_box.first_child().is_none() {
                me.toast_window.set_visible(false);
                WidgetExt::unrealize(&me.toast_window);
            }
        });
    }

    pub fn hide_all_toasts(self: &Rc<Self>) {
        let ids: Vec<u32> = self.toasts.borrow().iter().map(|t| t.id).collect();
        ids.into_iter().for_each(|id| self.hide_toast(id));
    }

    /// Entrou um jogo em tela cheia: tira da frente o que estava à mostra.
    pub fn windows_changed(self: &Rc<Self>) {
        if !self.toasts.borrow().is_empty() && self.dock.fullscreen() {
            self.hide_all_toasts();
        }
    }
}

/// Quanto tempo o aviso fica na tela.
fn stay(timeout: i32, urgency: i64) -> Option<Duration> {
    match (timeout, urgency) {
        (_, 2..) => None,
        (1.., _) => Some(Duration::from_millis(timeout.clamp(2_000, 30_000) as u64)),
        (0, _) => Some(Duration::from_secs(12)),
        (_, ..=0) => Some(Duration::from_secs(4)),
        _ => Some(Duration::from_secs(6)),
    }
}

/// Imagem do aviso, na ordem do padrão: dados, arquivo, ícone pedido e ícone do aplicativo.
fn picture(hints: &HashMap<String, Variant>, icon: &str, path: Option<String>, app: Option<&str>) -> Picture {
    for k in ["image-data", "image_data"] {
        if let Some(t) = hints.get(k).and_then(images::from_notice) {
            return Picture::Texture(t);
        }
    }
    let theme = gdk::Display::default().map(|d| gtk::IconTheme::for_display(&d));
    for name in [path.as_deref(), Some(icon)].into_iter().flatten().filter(|n| !n.is_empty()) {
        let file = if name.starts_with("file://") { gio::File::for_uri(name).path() } else { name.starts_with('/').then(|| name.into()) };
        if let Some(f) = file {
            if let Some(t) = images::from_file(&f) {
                return Picture::Texture(t);
            }
            if let Some(i) = images::drawing(&f) {
                return Picture::Icon(i);
            }
        } else if theme.as_ref().is_some_and(|t| t.has_icon(name)) {
            return Picture::Icon(gio::ThemedIcon::new(name).upcast());
        }
    }
    if let Some(i) = app.and_then(apps::find).and_then(|a| a.icon()) {
        return Picture::Icon(i);
    }
    match hints.get("icon_data").and_then(images::from_notice) {
        Some(t) => Picture::Texture(t),
        None => Picture::Own("bell"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_na_tela() {
        assert_eq!(stay(-1, 1), Some(Duration::from_secs(6)));
        assert_eq!(stay(-1, 0), Some(Duration::from_secs(4)));
        assert_eq!(stay(100, 2), None);
        assert_eq!(stay(1, 1), Some(Duration::from_secs(2)));
        assert_eq!(stay(i32::MAX, 1), Some(Duration::from_secs(30)));
    }
}
