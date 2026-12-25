//! Ilha do sistema: rede, bateria e hora no canto; som, brilho e botões rápidos ao abrir.

use crate::audio::{self, Audio};
use crate::clock::{self, Clock};
use crate::icon::{self, Icon};
use crate::ui::{self, BAR, Popup, SHADE};
use crate::{bt, bus, net, power};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

const WIDTH: i32 = 304;

/// Botão rápido: a parte da esquerda liga e desliga, a seta abre as opções.
struct Tile {
    root: gtk::Box,
    main: gtk::Button,
    more: Option<gtk::Button>,
    icon: Icon,
    title: gtk::Label,
    /// Falso quando o computador não tem o que este botão controla.
    works: Cell<bool>,
}

impl Tile {
    fn new(icon: &str, title: &str, more: bool) -> Self {
        let root = gtk::Box::builder().css_classes(["tile"]).hexpand(true).build();
        let ic = Icon::new(icon, 18);
        let title_l = ui::label(title, "tile-title");
        let inner = gtk::Box::builder().spacing(8).build();
        inner.append(&ic);
        inner.append(&title_l);
        let main = gtk::Button::builder().child(&inner).css_classes(["tile-main"]).hexpand(true).build();
        root.append(&main);
        let more = more.then(|| {
            let b = ui::icon_button("next", 14, &format!("Opções de {title}"), "tile-more");
            b.set_valign(gtk::Align::Fill);
            root.append(&b);
            b
        });
        Tile { root, main, more, icon: ic, title: title_l, works: Cell::new(false) }
    }

    /// `detail` aparece ao passar o mouse e é lido por leitores de tela.
    fn set(&self, on: bool, detail: &str) {
        self.works.set(true);
        self.main.set_tooltip_text(Some(detail).filter(|d| !d.is_empty()));
        self.main.update_property(&[gtk::accessible::Property::Description(detail)]);
        if on { self.root.add_css_class("on") } else { self.root.remove_css_class("on") }
    }
}

/// Linha com ícone, barra deslizante e seta.
struct Slider {
    root: gtk::Box,
    button: gtk::Button,
    icon: Icon,
    scale: gtk::Scale,
    more: gtk::Button,
    /// Verdadeiro enquanto o valor vem do sistema e não da mão da pessoa.
    quiet: Rc<Cell<bool>>,
}

impl Slider {
    fn new(icon: &str, tip: &str) -> Self {
        let root = gtk::Box::builder().spacing(6).css_classes(["slider-row"]).build();
        let button = ui::icon_button(icon, 18, tip, "slider-icon");
        let ic = button.child().and_downcast::<Icon>().unwrap();
        let scale = gtk::Scale::builder()
            .orientation(gtk::Orientation::Horizontal)
            .hexpand(true)
            .draw_value(false)
            .valign(gtk::Align::Center)
            .build();
        scale.set_range(0.0, 1.0);
        scale.set_increments(0.05, 0.1);
        scale.update_property(&[gtk::accessible::Property::Label(tip)]);
        let more = ui::icon_button("next", 14, "Opções de som", "slider-more");
        root.append(&button);
        root.append(&scale);
        root.append(&more);
        Slider { root, button, icon: ic, scale, more, quiet: Rc::default() }
    }

    fn set(&self, v: f64) {
        self.quiet.set(true);
        self.scale.set_value(v);
        self.quiet.set(false);
    }

    fn on_drag(&self, f: impl Fn(f64) + 'static) {
        let q = self.quiet.clone();
        self.scale.connect_value_changed(move |s| {
            if !q.get() {
                f(s.value());
            }
        });
    }
}

/// Tela interna com título, botão de voltar e uma lista de escolhas.
struct Page {
    list: gtk::Box,
    note: gtk::Label,
}

impl Page {
    fn new(stack: &gtk::Stack, id: &str, title: &str) -> Self {
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).build();
        let head = gtk::Box::builder().spacing(6).build();
        let back = ui::icon_button("back", 14, "Voltar", "round");
        let st = stack.downgrade();
        back.connect_clicked(move |_| {
            if let Some(s) = st.upgrade() {
                s.set_visible_child_name("main");
            }
        });
        head.append(&back);
        let t = ui::label(title, "page-title");
        t.set_hexpand(true);
        head.append(&t);
        root.append(&head);
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).build();
        root.append(
            &gtk::ScrolledWindow::builder()
                .child(&list)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(330)
                .build(),
        );
        let note = ui::label("", "dim");
        note.set_wrap(true);
        note.set_ellipsize(gtk::pango::EllipsizeMode::None);
        note.set_visible(false);
        root.append(&note);
        stack.add_named(&root, Some(id));
        Page { list, note }
    }

    fn say(&self, text: &str) {
        self.note.set_label(text);
        self.note.set_visible(!text.is_empty());
    }

    fn row(&self, icon: &str, text: &str, detail: &str, checked: bool, f: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
        let line = gtk::Box::builder().spacing(9).build();
        line.append(&Icon::new(icon, 18));
        let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
        texts.append(&ui::label(text, "row-name"));
        if !detail.is_empty() {
            texts.append(&ui::label(detail, "row-detail"));
        }
        line.append(&texts);
        if checked {
            line.append(&Icon::new("check", 18));
        }
        let b = gtk::Button::builder().child(&line).css_classes(["choice"]).build();
        b.connect_clicked(f);
        self.list.append(&b);
        b
    }
}

pub struct Island {
    pub popup: Popup,
    pub button: gtk::ToggleButton,
    net_icon: Icon,
    sound_icon: Icon,
    battery: Icon,
    battery_text: gtk::Label,
    time: gtk::Label,
    bus: RefCell<Option<gio::DBusConnection>>,
    audio: RefCell<Option<Rc<Audio>>>,
    stack: gtk::Stack,
    volume: Slider,
    light: Slider,
    light_how: RefCell<Option<power::Light>>,
    light_round: Cell<u32>,
    grid: gtk::Grid,
    note: gtk::Label,
    t_net: Tile,
    t_bt: Tile,
    t_energy: Tile,
    t_mic: Tile,
    t_shot: Tile,
    t_plane: Tile,
    p_sound: Page,
    p_wifi: Page,
    p_bt: Page,
    p_energy: Page,
    net: RefCell<net::Status>,
    bt: RefCell<bt::Status>,
    /// Assinaturas que só existem com o painel aberto.
    live: RefCell<Vec<bus::Watch>>,
    /// Assinaturas permanentes (rede, bateria, volta da suspensão).
    base: RefCell<Vec<bus::Watch>>,
    pub window: gtk::ApplicationWindow,
}

impl Island {
    pub fn new(app: &gtk::Application, clock: &Clock) -> Rc<Self> {
        let window = ui::bar(app, "wind-island", true);
        let line = gtk::Box::builder().spacing(12).valign(gtk::Align::Center).build();
        let net_icon = Icon::new("offline", 18);
        let sound_icon = Icon::new("volume", 18);
        sound_icon.set_visible(false);
        let battery = Icon::new("", 20);
        let battery_text = ui::label("", "island-text");
        let time = ui::label("", "island-time");
        line.append(&net_icon);
        line.append(&sound_icon);
        line.append(&battery);
        line.append(&battery_text);
        line.append(&time);
        time.set_margin_start(3);
        battery.set_visible(false);
        battery_text.set_visible(false);
        let button = gtk::ToggleButton::builder()
            .child(&line)
            .css_classes(["pill", "island"])
            .height_request(BAR + 2 * SHADE)
            .tooltip_text("Sistema")
            .build();
        window.set_child(Some(&button));

        let popup = Popup::new(app, "wind-panel", gtk::Align::End);
        popup.panel.add_css_class("system-panel");
        popup.panel.set_size_request(WIDTH, -1);
        let stack = gtk::Stack::builder()
            .vhomogeneous(false)
            .interpolate_size(true)
            .transition_type(gtk::StackTransitionType::SlideLeftRight)
            .transition_duration(140)
            .build();
        popup.panel.append(&stack);

        let main = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let date = ui::label("", "panel-date");
        date.set_margin_bottom(8);
        main.append(&date);
        let volume = Slider::new("volume", "Volume");
        let light = Slider::new("sun", "Brilho");
        light.more.set_opacity(0.0);
        light.more.set_can_target(false);
        light.more.set_focusable(false);
        light.button.set_can_target(false);
        light.button.set_focusable(false);
        light.root.set_visible(false);
        main.append(&volume.root);
        main.append(&light.root);
        let grid = gtk::Grid::builder().column_homogeneous(true).row_spacing(8).column_spacing(8).margin_top(12).build();
        main.append(&grid);
        // Só aparece quando o sistema recusa um pedido.
        let note = ui::label("", "dim");
        note.set_margin_top(10);
        note.set_wrap(true);
        note.set_ellipsize(gtk::pango::EllipsizeMode::None);
        note.set_visible(false);
        main.append(&note);
        stack.add_named(&main, Some("main"));

        let me = Rc::new(Island {
            popup,
            button,
            net_icon,
            sound_icon,
            battery,
            battery_text,
            time,
            bus: RefCell::default(),
            audio: RefCell::default(),
            volume,
            light,
            light_how: RefCell::default(),
            light_round: Cell::default(),
            grid,
            note,
            t_net: Tile::new("wired", "Internet", true),
            t_bt: Tile::new("bluetooth", "Bluetooth", true),
            t_energy: Tile::new("energy", "Energia", true),
            t_mic: Tile::new("mic", "Microfone", false),
            t_shot: Tile::new("capture", "Capturar", false),
            t_plane: Tile::new("plane", "Modo avião", false),
            p_sound: Page::new(&stack, "sound", "Saída de som"),
            p_wifi: Page::new(&stack, "wifi", "Wi-Fi"),
            p_bt: Page::new(&stack, "bluetooth", "Bluetooth"),
            p_energy: Page::new(&stack, "energy", "Energia"),
            stack,
            net: RefCell::default(),
            bt: RefCell::default(),
            live: RefCell::default(),
            base: RefCell::default(),
            window,
        });
        let (time, c) = (me.time.clone(), clock.clone());
        clock.on_tick(move || {
            time.set_label(&clock::time());
            date.set_label(&clock::date());
        });
        me.t_shot.set(false, "Salva uma imagem da tela inteira");
        me.wire();
        let weak = Rc::downgrade(&me);
        let sound = Audio::new(move |s| {
            if let Some(me) = weak.upgrade() {
                me.show_audio(s);
            }
        });
        sound.connect();
        *me.audio.borrow_mut() = Some(sound);
        let start = me.clone();
        glib::spawn_future_local(async move { start.watch_system(c).await });
        me
    }

    // Partes sempre ligadas: só acordam quando o sistema avisa.

    async fn watch_system(self: Rc<Self>, clock: Clock) {
        let Some(c) = bus::system().await else {
            let up = gio::NetworkMonitor::default().is_network_available();
            self.net_icon.set(if up { "wired" } else { "offline" });
            return;
        };
        *self.bus.borrow_mut() = Some(c.clone());
        let me = Rc::downgrade(&self);
        let net_watch = net::watch(&c, move || {
            if let Some(me) = me.upgrade() {
                me.spawn(|me, c| async move { me.refresh_net(&c).await });
            }
        });
        self.base.borrow_mut().push(net_watch);
        self.base.borrow_mut().push(power::watch_wake(&c, move || clock.sync()));
        self.refresh_net(&c).await;
        if self.refresh_battery(&c).await {
            let me = Rc::downgrade(&self);
            let w = power::watch_battery(&c, move || {
                if let Some(me) = me.upgrade() {
                    me.spawn(|me, c| async move {
                        me.refresh_battery(&c).await;
                    });
                }
            });
            self.base.borrow_mut().push(w);
        }
    }

    fn spawn<F: Future<Output = ()> + 'static>(self: &Rc<Self>, f: impl FnOnce(Rc<Self>, gio::DBusConnection) -> F) {
        let c = self.bus.borrow().clone();
        if let Some(c) = c {
            glib::spawn_future_local(f(self.clone(), c));
        }
    }

    async fn refresh_battery(&self, c: &gio::DBusConnection) -> bool {
        let b = power::battery(c).await;
        self.battery.set_visible(b.is_some());
        self.battery_text.set_visible(b.is_some());
        if let Some((pct, charging)) = b {
            self.battery.set_shape(&icon::battery(pct, charging));
            self.battery_text.set_label(&format!("{pct:.0}%"));
        }
        b.is_some()
    }

    async fn refresh_net(&self, c: &gio::DBusConnection) {
        let s = net::status(c).await;
        let (name, title) = match s.link {
            net::Link::Wifi => ("wifi", "Wi-Fi"),
            net::Link::Wired => ("wired", "Internet"),
            net::Link::Offline if s.wifi_device => ("offline", "Wi-Fi"),
            net::Link::Offline => ("offline", "Internet"),
        };
        self.net_icon.set(name);
        self.t_net.icon.set(if name == "offline" && s.wifi_device { "wifi" } else { name });
        self.t_net.title.set_label(title);
        let detail = match s.link {
            net::Link::Offline if s.wifi_device && !s.wifi_on => "Desligado".into(),
            net::Link::Offline => "Sem conexão".into(),
            _ if s.name.is_empty() => "Conectado".into(),
            net::Link::Wired => format!("Conectado por cabo: {}", s.name),
            _ => format!("Conectado a {}", s.name),
        };
        self.t_net.set(s.link != net::Link::Offline, &detail);
        if let Some(m) = &self.t_net.more {
            m.set_visible(s.wifi_device);
        }
        *self.net.borrow_mut() = s;
        self.layout();
    }

    // Painel.

    fn wire(self: &Rc<Self>) {
        let me = Rc::downgrade(self);
        self.popup.on_change(move |open| {
            if let Some(me) = me.upgrade() {
                if open { me.opened() } else { me.closed() }
            }
        });

        let a = |f: fn(&Rc<Audio>)| {
            let me = Rc::downgrade(self);
            move || {
                if let Some(me) = me.upgrade()
                    && let Some(a) = me.audio.borrow().as_ref()
                {
                    f(a);
                }
            }
        };
        let mute = a(|a| a.toggle_mute());
        self.volume.button.connect_clicked(move |_| mute());
        let mic = a(|a| a.toggle_mic());
        self.t_mic.main.connect_clicked(move |_| mic());
        let me = Rc::downgrade(self);
        self.volume.on_drag(move |v| {
            if let Some(me) = me.upgrade()
                && let Some(a) = me.audio.borrow().as_ref()
            {
                a.set_volume(v);
            }
        });
        let me = Rc::downgrade(self);
        self.light.on_drag(move |v| {
            if let Some(me) = me.upgrade() {
                me.set_light(v);
            }
        });

        self.goto(&self.volume.more, "sound", |_| {});
        for (tile, page) in [(&self.t_net, "wifi"), (&self.t_bt, "bluetooth"), (&self.t_energy, "energy")] {
            let more = tile.more.as_ref().unwrap();
            match page {
                "wifi" => self.goto(more, page, |me| me.open_wifi()),
                _ => self.goto(more, page, |_| {}),
            }
        }

        let me = Rc::downgrade(self);
        self.t_net.main.connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            let (has, on) = (me.net.borrow().wifi_device, me.net.borrow().wifi_on);
            if has {
                me.spawn(move |me, c| async move { me.report(&me.t_net, net::set_wifi(&c, !on).await) });
            }
        });
        let me = Rc::downgrade(self);
        self.t_bt.main.connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            let s = me.bt.borrow().clone();
            if let Some(a) = s.adapter {
                me.spawn(move |me, c| async move {
                    me.report(&me.t_bt, bt::set_power(&c, &a, !s.on).await);
                });
            }
        });
        // O botão de energia liga e desliga o modo desempenho; a seta mostra todos os modos.
        let me = Rc::downgrade(self);
        self.t_energy.main.connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            me.spawn(|me, c| async move {
                let Some(p) = power::profiles(&c).await else { return };
                let next = if p.active == "performance" { "balanced" } else { "performance" };
                if !p.all.iter().any(|x| x == next) {
                    // Nem todo processador oferece os três modos: mostra os que existem.
                    return me.stack.set_visible_child_name("energy");
                }
                me.report(&me.t_energy, power::set_profile(&c, next).await);
                me.refresh_energy(&c).await;
            });
        });
        let me = Rc::downgrade(self);
        self.t_shot.main.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.capture(false);
            }
        });
        let me = Rc::downgrade(self);
        self.t_plane.main.connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            let radios = me.radios_on();
            let (wifi, adapter) = (me.net.borrow().wifi_device, me.bt.borrow().adapter.clone());
            me.spawn(move |me, c| async move {
                if wifi {
                    me.report(&me.t_plane, net::set_wifi(&c, !radios).await);
                }
                if let Some(a) = adapter {
                    me.report(&me.t_plane, bt::set_power(&c, &a, !radios).await);
                }
                me.refresh_net(&c).await;
                me.refresh_bt(&c).await;
            });
        });
    }

    fn goto(self: &Rc<Self>, b: &gtk::Button, page: &'static str, before: impl Fn(&Rc<Self>) + 'static) {
        let me = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                before(&me);
                me.stack.set_visible_child_name(page);
            }
        });
    }

    /// Mostra no próprio botão quando o sistema recusa um pedido.
    fn report(&self, tile: &Tile, r: Result<(), glib::Error>) {
        if let Err(e) = r {
            eprintln!("wind-shell: {}: {}", tile.title.label(), bus::explain(&e));
            self.note.set_label(&format!("{}: o sistema não aceitou o pedido.", tile.title.label()));
            self.note.set_visible(true);
        }
    }

    fn opened(self: &Rc<Self>) {
        self.note.set_visible(false);
        self.stack.set_transition_duration(0);
        self.stack.set_visible_child_name("main");
        self.stack.set_transition_duration(140);
        self.t_net.main.grab_focus();
        self.layout();

        let sound = self.audio.borrow().clone();
        if let Some(a) = sound {
            a.connect();
            self.show_audio(&a.state());
        }

        self.spawn(|me, c| async move {
            let weak = Rc::downgrade(&me);
            let w = bt::watch(&c, move || {
                if let Some(me) = weak.upgrade() {
                    me.spawn(|me, c| async move { me.refresh_bt(&c).await });
                }
            });
            if me.popup.is_open() {
                me.live.borrow_mut().push(w);
            }
            me.refresh_net(&c).await;
            me.refresh_bt(&c).await;
            me.refresh_energy(&c).await;
        });
        let me = self.clone();
        glib::spawn_future_local(async move {
            let l = power::light().await;
            me.light.root.set_visible(l.is_some());
            *me.light_how.borrow_mut() = l.map(|(how, v)| {
                me.light.set(v);
                how
            });
        });
    }

    fn closed(&self) {
        self.live.borrow_mut().clear();
        ui::clear(&self.p_wifi.list);
        self.p_wifi.say("");
        self.p_bt.say("");
    }

    fn radios_on(&self) -> bool {
        let n = self.net.borrow();
        (n.wifi_device && n.wifi_on) || self.bt.borrow().on
    }

    /// Mostra só os botões que têm o que controlar neste computador.
    fn layout(&self) {
        let (wifi, blue) = (self.net.borrow().wifi_device, self.bt.borrow().adapter.is_some());
        self.t_plane.set((wifi || blue) && !self.radios_on(), "Desliga o Wi-Fi e o Bluetooth");
        let show: Vec<&Tile> = [
            (&self.t_net, true),
            (&self.t_bt, blue),
            (&self.t_energy, self.t_energy.works.get()),
            (&self.t_mic, self.t_mic.works.get()),
            (&self.t_plane, wifi || blue),
            (&self.t_shot, true),
        ]
        .into_iter()
        .filter_map(|(t, ok)| ok.then_some(t))
        .collect();
        let mut current = Vec::new();
        let mut child = self.grid.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            current.push(c);
        }
        if current.iter().eq(show.iter().map(|t| t.root.upcast_ref::<gtk::Widget>())) {
            return;
        }
        for c in current {
            self.grid.remove(&c);
        }
        for (i, t) in show.iter().enumerate() {
            let last_alone = i + 1 == show.len() && i % 2 == 0;
            self.grid.attach(&t.root, i as i32 % 2, i as i32 / 2, if last_alone { 2 } else { 1 }, 1);
        }
    }

    // Som.

    fn show_audio(self: &Rc<Self>, s: &audio::State) {
        self.volume.root.set_sensitive(s.current().is_some());
        self.sound_icon.set_visible(s.current().is_some());
        if let Some(c) = s.current() {
            let shown = if c.muted { 0.0 } else { c.volume.min(1.0) };
            // Não briga com a mão de quem está arrastando a barra.
            if (self.volume.scale.value() - shown).abs() > 0.011 {
                self.volume.set(shown);
            }
            let icon = match shown {
                v if v <= 0.0 => "volume-mute",
                v if v < 0.45 => "volume-low",
                _ => "volume",
            };
            self.volume.icon.set(icon);
            self.sound_icon.set(icon);
        }
        match s.mic {
            Some(muted) => {
                self.t_mic.icon.set(if muted { "mic-off" } else { "mic" });
                self.t_mic.set(!muted, if muted { "Desligado" } else { "Ligado" });
            }
            None => self.t_mic.works.set(false),
        }
        self.layout();
        if !self.popup.is_open() {
            return;
        }
        ui::clear(&self.p_sound.list);
        for k in &s.sinks {
            let (me, name) = (Rc::downgrade(self), k.name.clone());
            self.p_sound.row("volume", &k.label, "", k.default, move |_| {
                if let Some(me) = me.upgrade()
                    && let Some(a) = me.audio.borrow().as_ref()
                {
                    a.set_default(&name);
                }
            });
        }
        self.p_sound.say(if s.sinks.is_empty() { "Nenhuma saída de som encontrada." } else { "" });
    }

    // Brilho.

    fn set_light(self: &Rc<Self>, v: f64) {
        self.light_round.set(self.light_round.get() + 1);
        let (mine, me) = (self.light_round.get(), self.clone());
        // Monitor externo demora a responder: manda só o último valor.
        let wait = if matches!(*self.light_how.borrow(), Some(power::Light::Monitor { .. })) { 160 } else { 12 };
        glib::timeout_add_local_once(Duration::from_millis(wait), move || {
            if me.light_round.get() != mine {
                return;
            }
            let how = me.light_how.borrow().clone();
            glib::spawn_future_local(async move {
                if let Some(how) = how
                    && let Err(e) = power::set_light(&how, v).await
                {
                    eprintln!("wind-shell: brilho: {e}");
                }
            });
        });
    }

    // Energia.

    async fn refresh_energy(self: &Rc<Self>, c: &gio::DBusConnection) {
        let Some(p) = power::profiles(c).await else {
            self.t_energy.works.set(false);
            return self.layout();
        };
        self.t_energy.set(p.active == "performance", &format!("Modo atual: {}", power::profile_name(&p.active)));
        self.layout();
        ui::clear(&self.p_energy.list);
        for id in &p.all {
            let detail = match id.as_str() {
                "performance" => "Para jogos e trabalho pesado",
                "balanced" => "Ajusta conforme o uso",
                "power-saver" => "Gasta menos, com desempenho menor",
                _ => "",
            };
            let (me, id2) = (Rc::downgrade(self), id.clone());
            self.p_energy.row("energy", power::profile_name(id), detail, *id == p.active, move |_| {
                let id = id2.clone();
                if let Some(me) = me.upgrade() {
                    me.spawn(move |me, c| async move {
                        me.report(&me.t_energy, power::set_profile(&c, &id).await);
                        me.refresh_energy(&c).await;
                    });
                }
            });
        }
    }

    // Bluetooth.

    async fn refresh_bt(self: &Rc<Self>, c: &gio::DBusConnection) {
        let s = bt::status(c).await;
        let linked: Vec<&str> = s.devices.iter().filter(|d| d.connected).map(|d| d.name.as_str()).collect();
        let detail = match linked.as_slice() {
            _ if !s.on => "Desligado",
            [] => "Ligado",
            [one] => one,
            _ => "Vários conectados",
        };
        self.t_bt.set(s.on, detail);
        ui::clear(&self.p_bt.list);
        for d in s.devices.iter().filter(|_| s.on) {
            let detail = match (d.connected, d.battery) {
                (true, Some(b)) => format!("Conectado, bateria em {b}%"),
                (true, None) => "Conectado".into(),
                _ => String::new(),
            };
            let (me, d2) = (Rc::downgrade(self), d.clone());
            self.p_bt.row("bluetooth", &d.name, &detail, d.connected, move |_| {
                let d = d2.clone();
                if let Some(me) = me.upgrade() {
                    me.p_bt.say(&format!("{} {}…", if d.connected { "Desconectando" } else { "Conectando" }, d.name));
                    me.spawn(move |me, c| async move {
                        let r = bt::toggle_device(&c, &d).await;
                        me.p_bt.say(&r.err().map(|e| format!("Não deu certo: {}", bus::explain(&e))).unwrap_or_default());
                        me.refresh_bt(&c).await;
                    });
                }
            });
        }
        if self.p_bt.list.first_child().is_none() {
            self.p_bt.say(if s.on { "Nenhum aparelho pareado ainda." } else { "O Bluetooth está desligado." });
        }
        *self.bt.borrow_mut() = s;
        self.layout();
    }

    // Wi-Fi.

    fn open_wifi(self: &Rc<Self>) {
        self.p_wifi.list.remove_css_class("typing");
        ui::clear(&self.p_wifi.list);
        self.p_wifi.say("Procurando redes…");
        self.spawn(|me, c| async move {
            me.fill_wifi(&c).await;
            net::scan(&c).await;
            // As redes novas chegam aos poucos depois do pedido de busca.
            for _ in 0..3 {
                glib::timeout_future(Duration::from_secs(2)).await;
                let typing = me.p_wifi.list.has_css_class("typing");
                if !me.popup.is_open() || typing || me.stack.visible_child_name().as_deref() != Some("wifi") {
                    return;
                }
                me.fill_wifi(&c).await;
            }
        });
    }

    async fn fill_wifi(self: &Rc<Self>, c: &gio::DBusConnection) {
        let all = net::networks(c).await;
        if self.p_wifi.list.has_css_class("typing") {
            return;
        }
        ui::clear(&self.p_wifi.list);
        for n in &all {
            let detail = match (n.active, n.security) {
                (true, _) => "Conectado",
                (_, net::Security::Enterprise) => "Rede corporativa ou antiga: ainda não aceita aqui",
                _ if n.is_saved() => "Salva",
                (_, net::Security::Open) => "Aberta, sem senha",
                _ => "",
            };
            let (me, n2) = (Rc::downgrade(self), n.clone());
            let icon = if n.security == net::Security::Open || n.active { "wifi" } else { "lock" };
            let b = self.p_wifi.row(icon, &n.ssid, detail, n.active, move |b| {
                if let Some(me) = me.upgrade() {
                    me.pick_network(b, &n2);
                }
            });
            b.set_sensitive(n.active || n.is_saved() || n.security != net::Security::Enterprise);
        }
        self.p_wifi.say(if !self.net.borrow().wifi_on {
            "O Wi-Fi está desligado."
        } else if all.is_empty() {
            "Nenhuma rede por perto."
        } else {
            ""
        });
    }

    fn pick_network(self: &Rc<Self>, row: &gtk::Button, n: &net::Network) {
        let needs_password = !n.active && !n.is_saved() && n.security != net::Security::Open;
        if !needs_password {
            return self.join(n.clone(), None);
        }
        if self.p_wifi.list.has_css_class("typing") {
            // Outra rede já estava pedindo senha: tira o campo antigo.
            let mut child = self.p_wifi.list.first_child();
            while let Some(w) = child {
                child = w.next_sibling();
                if w.is::<gtk::PasswordEntry>() {
                    self.p_wifi.list.remove(&w);
                }
            }
        }
        let field =
            gtk::PasswordEntry::builder().placeholder_text("Senha da rede e Enter").show_peek_icon(true).css_classes(["password"]).build();
        let (me, n) = (Rc::downgrade(self), n.clone());
        field.connect_activate(move |f| {
            let Some(me) = me.upgrade() else { return };
            let pw = f.text().to_string();
            if pw.len() < 8 {
                return me.p_wifi.say("A senha tem pelo menos 8 caracteres.");
            }
            me.p_wifi.list.remove_css_class("typing");
            me.join(n.clone(), Some(pw));
        });
        self.p_wifi.list.add_css_class("typing");
        self.p_wifi.list.insert_child_after(&field, Some(row));
        self.p_wifi.say("");
        field.grab_focus();
    }

    fn join(self: &Rc<Self>, n: net::Network, password: Option<String>) {
        self.p_wifi.say(&format!("{} {}…", if n.active { "Desconectando de" } else { "Conectando a" }, n.ssid));
        self.spawn(move |me, c| async move {
            let r = if n.active { net::disconnect(&c, &n).await } else { net::connect(&c, &n, password.as_deref()).await };
            if let Err(e) = r {
                return me.p_wifi.say(&format!("Não deu certo: {}", bus::explain(&e)));
            }
            glib::timeout_future(Duration::from_millis(1200)).await;
            me.fill_wifi(&c).await;
        });
    }

    // Captura de tela.

    pub fn capture(self: &Rc<Self>, area: bool) {
        self.popup.close();
        let me = self.clone();
        glib::spawn_future_local(async move {
            // Dá tempo de o painel sair da imagem.
            glib::timeout_future(Duration::from_millis(260)).await;
            let dir = glib::user_special_dir(glib::UserDirectory::Pictures).unwrap_or_else(glib::home_dir).join("Capturas de tela");
            let name =
                glib::DateTime::now_local().and_then(|d| d.format("Captura de %Y-%m-%d %H-%M-%S.png")).unwrap_or("Captura.png".into());
            let file = dir.join(name.as_str());
            let saved = gio::spawn_blocking(move || {
                std::fs::create_dir_all(&dir).ok()?;
                let mut grim = std::process::Command::new("grim");
                if area {
                    let out = std::process::Command::new("slurp").output().ok()?;
                    if !out.status.success() {
                        return Some(false);
                    }
                    grim.arg("-g").arg(String::from_utf8_lossy(&out.stdout).trim());
                }
                grim.arg(&file).status().ok().filter(|s| s.success()).map(|_| true)
            })
            .await
            .ok()
            .flatten();
            match saved {
                Some(true) => me.flash("Captura salva"),
                Some(false) => {}
                None => me.flash("A captura falhou"),
            }
        });
    }

    /// Troca a hora por um aviso curto dentro da própria ilha.
    fn flash(self: &Rc<Self>, text: &str) {
        self.time.set_label(text);
        let me = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(1800), move || {
            me.time.set_label(&clock::time());
            me.window.set_default_size(-1, -1);
        });
    }
}
