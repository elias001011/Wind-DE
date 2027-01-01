//! Ilha do sistema: ícones de um lado e hora do outro. A setinha abre a bandeja, o sino abre as
//! notificações e o resto abre o painel de som, brilho e botões rápidos.

use crate::audio::{self, Audio};
use crate::clock::{self, Clock};
use crate::colors::Theme;
use crate::config::Config;
use crate::drives::{Drive, Drives};
use crate::i18n::tr;
use crate::icon::{self, Icon};
use crate::keys::Own;
use crate::level::Level;
use crate::media::Media;
use crate::notices::Notices;
use crate::opening::Opening;
use crate::tray::Tray;
use crate::ui::{self, Popup, px};
use crate::vpn::{self, Vpn};
use crate::{apps, bt, bus, config, games, keys, net, night, power, quick, space, support, system};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

const WIDTH: i32 = 396;
/// O vão entre os botões do painel.
const GAP: i32 = 10;
pub const PANEL_TILES: [&str; 12] = [
    "internet", "bluetooth", "energia", "microfone", "aviao", "vpn", "captura",
    "nao_perturbe", "luz_noturna", "tema_escuro", "gamemode", "teclado_na_tela",
];
/// Os primeiros vêm de fábrica; os outros a pessoa adiciona. Depois deles, na mesma conta, vêm os atalhos dela.
const FACTORY: usize = 7;
const OWN: usize = PANEL_TILES.len();
const PER_PAGE: usize = 6;

fn panel_order(saved: Option<Vec<String>>, own: &[Own]) -> Vec<usize> {
    let Some(saved) = saved else { return (0..FACTORY).collect() };
    let mut order = Vec::new();
    for key in saved {
        let known = PANEL_TILES.iter().position(|k| *k == key).or_else(|| own.iter().position(|o| o.group == key).map(|i| OWN + i));
        if let Some(id) = known
            && !order.contains(&id)
        {
            order.push(id);
        }
    }
    order
}

fn read_panel_order(own: &[Own]) -> Vec<usize> {
    let saved = crate::config::read().string_list("painel", "botoes").ok();
    panel_order(saved.map(|list| list.iter().map(ToString::to_string).collect()), own)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorAction {
    Up,
    Down,
    Toggle,
}

/// Botão rápido: a parte da esquerda liga e desliga, a seta abre as opções.
struct Tile {
    root: gtk::Box,
    main: gtk::Button,
    more: Option<gtk::Button>,
    icon: Icon,
    title: gtk::Label,
    subtitle: gtk::Label,
    /// Falso quando o computador não tem o que este botão controla.
    works: Cell<bool>,
}

impl Tile {
    fn new(icon: &str, title: &str, more: bool) -> Self {
        let ic = Icon::new(icon, px(21));
        Self::with(ic.clone().upcast(), ic, title, more)
    }

    /// Um atalho da pessoa: abre um aplicativo ou roda um comando, sem estado de ligado.
    fn own(own: &Own) -> Self {
        let name = quick::title(own);
        let picture = quick::image(own, px(21), |i| Icon::new(i, px(21)).upcast());
        let tile = Self::with(picture, Icon::new("", px(21)), &name, false);
        tile.set(false, &name);
        tile
    }

    fn with(picture: gtk::Widget, ic: Icon, title: &str, more: bool) -> Self {
        let root = gtk::Box::builder().css_classes(["tile"]).hexpand(true).build();
        let title_l = ui::label(title, "tile-title");
        let inner = gtk::Box::builder().spacing(px(8)).build();
        inner.append(&picture);
        let labels = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
        let subtitle = ui::label("", "tile-subtitle");
        subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);
        subtitle.set_max_width_chars(1);
        subtitle.set_visible(false);
        title_l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        labels.append(&title_l);
        labels.append(&subtitle);
        inner.append(&labels);
        let main = gtk::Button::builder().child(&inner).css_classes(["tile-main"]).hexpand(true).build();
        root.append(&main);
        let more = more.then(|| {
            let b = ui::icon_button("next", px(16), &tf!("Opções de {}", title), "tile-more");
            b.set_valign(gtk::Align::Center);
            b.add_css_class("turns");
            root.append(&b);
            b
        });
        Tile { root, main, more, icon: ic, title: title_l, subtitle, works: Cell::new(false) }
    }

    /// Nome curto da rede ou aparelho no próprio botão; o nome completo fica na descrição.
    fn name(&self, name: &str) {
        self.subtitle.set_label(name);
        self.subtitle.set_visible(!name.is_empty());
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
        let root = gtk::Box::builder().spacing(px(7)).css_classes(["slider-row"]).build();
        let button = ui::icon_button(icon, px(21), tip, "slider-icon");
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
        let more = ui::icon_button("next", px(16), tr("Opções de som"), "slider-more");
        more.add_css_class("turns");
        root.append(&button);
        root.append(&scale);
        root.append(&more);
        Slider { root, button, icon: ic, scale, more, quiet: Rc::default() }
    }

    /// Sem a seta de opções. O espaço dela fica, para as barras terem o mesmo tamanho.
    fn plain(self) -> Self {
        self.more.set_opacity(0.0);
        self.more.set_can_target(false);
        self.more.set_focusable(false);
        self.root.set_visible(false);
        self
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

/// As opções de um botão: uma gaveta que se abre embaixo dele, dentro do próprio painel.
struct Page {
    id: &'static str,
    root: gtk::Revealer,
    /// Rola quando não cabe na tela.
    scroll: gtk::ScrolledWindow,
    list: gtk::Box,
    /// Perguntas do pareamento, acima da lista.
    ask: gtk::Box,
    note: gtk::Label,
}

impl Page {
    fn new(id: &'static str, title: &str) -> Self {
        let inside = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["drawer"]).build();
        inside.append(&ui::label(title, "drawer-title"));
        let ask = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(12)).visible(false).build();
        inside.append(&ask);
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).build();
        let scroll = gtk::ScrolledWindow::builder()
            .overlay_scrolling(false)
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(px(320))
            .build();
        inside.append(&scroll);
        let note = ui::label("", "dim");
        note.set_wrap(true);
        // Recado comprido quebra a linha em vez de alargar o painel.
        note.set_max_width_chars(1);
        note.set_hexpand(true);
        note.set_ellipsize(gtk::pango::EllipsizeMode::None);
        note.set_visible(false);
        inside.append(&note);
        // O vão de cima faz parte da gaveta: fechada, ela não ocupa nada.
        inside.set_margin_top(px(GAP));
        let root = gtk::Revealer::builder()
            .child(&inside)
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(100)
            .visible(false)
            .build();
        root.connect_child_revealed_notify(|r| r.set_visible(r.reveals_child()));
        Page { id, root, scroll, list, ask, note }
    }

    fn open(&self, on: bool) {
        if on {
            self.root.set_visible(true);
        }
        self.root.set_reveal_child(on);
    }

    /// Fecha sem animação, com o painel já fora da tela.
    fn shut(&self) {
        self.root.set_reveal_child(false);
        self.root.set_visible(false);
    }

    fn say(&self, text: &str) {
        self.note.set_label(text);
        self.note.set_visible(!text.is_empty());
    }

    fn group(&self, text: &str) {
        self.list.append(&ui::label(text, "group"));
    }

    fn row(&self, icon: &str, text: &str, detail: &str, checked: bool, f: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
        let line = gtk::Box::builder().spacing(px(12)).build();
        line.append(&Icon::new(icon, px(21)));
        let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
        texts.append(&ui::label(text, "row-name"));
        if !detail.is_empty() {
            texts.append(&ui::label(detail, "row-detail"));
        }
        line.append(&texts);
        if checked {
            line.append(&Icon::new("check", px(19)));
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
    /// Mostra e esconde o teclado na tela. Só existe com a opção ligada.
    /// Aparece enquanto um aplicativo vê a tela.
    share: gtk::ToggleButton,
    keys: gtk::ToggleButton,
    net_icon: Icon,
    sound_icon: Icon,
    battery: Icon,
    battery_round: Cell<u32>,
    battery_now: Cell<Option<(f64, bool)>>,
    profile_round: Cell<u32>,
    energy_mode: Cell<Option<icon::BatteryMode>>,
    battery_group: gtk::Box,
    battery_text: gtk::Label,
    profile: Icon,
    charge: gtk::Box,
    charge_icon: Icon,
    charge_text: gtk::Label,
    tune: gtk::ToggleButton,
    /// Só o tocador está aberto, sem o painel.
    alone: Cell<bool>,
    bus: RefCell<Option<gio::DBusConnection>>,
    audio: RefCell<Option<Rc<Audio>>>,
    /// A gaveta aberta, ou nada.
    page: Cell<&'static str>,
    /// Os botões que estão no painel, na ordem.
    shown: RefCell<Vec<usize>>,
    tile_order: RefCell<Vec<usize>>,
    tile_page: Cell<usize>,
    pager: gtk::Box,
    previous_tiles: gtk::Button,
    next_tiles: gtk::Button,
    tiles_count: gtk::Label,
    edit_tiles: gtk::Button,
    tile_editor: gtk::ScrolledWindow,
    tile_list: gtk::Box,
    t_quiet: Tile,
    t_night: Tile,
    t_dark: Tile,
    t_boost: Tile,
    t_touch: Tile,
    /// Os atalhos da pessoa, na ordem do `wind.conf`.
    own: RefCell<Vec<(Own, Tile)>>,
    notices: Rc<Notices>,
    config: Config,
    volume: Slider,
    light: Slider,
    light_how: RefCell<Option<power::Light>>,
    light_round: Cell<u32>,
    /// Brilho lido e pedido enquanto uma tecla ou barra espera o logind responder.
    light_pending: Cell<Option<(f64, f64)>>,
    /// Luz do teclado.
    glow: Slider,
    glow_round: Cell<u32>,
    /// Último nível que a Wind viu, para saber se o próprio notebook já atendeu a tecla.
    glow_seen: Cell<Option<u32>>,
    /// O indicador das teclas.
    level: Rc<Level>,
    /// O volume pedido pela última tecla e quando: com a tecla segura, o sistema ainda não contou a mudança.
    asked: Cell<Option<(f64, std::time::Instant)>>,
    /// Último nível aceso, para onde a tecla de ligar volta.
    glow_lit: Cell<u32>,
    glow_id: RefCell<Option<String>>,
    glow_hardware: Cell<Option<std::time::Instant>>,
    grid: gtk::Box,
    media: Rc<Media>,
    /// Vive com a ilha: é quem avisa quando um pendrive chega.
    _drives: Rc<Drives>,
    note: gtk::Label,
    t_net: Tile,
    t_bt: Tile,
    t_energy: Tile,
    t_mic: Tile,
    t_shot: Tile,
    t_plane: Tile,
    t_vpn: Tile,
    p_sound: Page,
    p_wifi: Page,
    p_bt: Page,
    p_energy: Page,
    p_vpn: Page,
    vpns: RefCell<Vec<Vpn>>,
    net: RefCell<net::Status>,
    net_round: Cell<u64>,
    bt_round: Cell<u64>,
    vpn_round: Cell<u64>,
    wifi_round: Cell<u64>,
    /// O que deu errado ao entrar na última rede. Fica à vista enquanto a lista se atualiza.
    wifi_error: RefCell<String>,
    bt: RefCell<bt::Status>,
    /// Procura de aparelhos e agente de pareamento, só com a página de Bluetooth aberta.
    agent: RefCell<Option<bt::Agent>>,
    pairing: bt::Target,
    /// Assinaturas que só existem com o painel aberto.
    live: RefCell<Vec<bus::Watch>>,
    /// Assinaturas permanentes (rede, bateria, volta da suspensão).
    base: RefCell<Vec<bus::Watch>>,
    pub window: gtk::ApplicationWindow,
    pub shell: gtk::Box,
    /// Abre a barra de captura.
    pub shoot: RefCell<Option<Box<dyn Fn()>>>,
    pub pill: gtk::Box,
    line: gtk::Box,
    time: gtk::Label,
}

fn sound_icon(volume: f64) -> &'static str {
    match volume {
        v if v <= 0.0 => "volume-mute",
        v if v < 0.45 => "volume-low",
        _ => "volume",
    }
}

/// Uma linha por pendrive ligado: o clique abre a pasta, o botão libera para tirar.
fn fill_drives(root: &gtk::Box, drives: &Rc<Drives>, list: &[Drive], popup: &Popup) {
    ui::clear(root);
    root.set_visible(!list.is_empty());
    for d in list {
        for (i, p) in d.parts.iter().enumerate() {
            let row = gtk::Box::builder().spacing(px(2)).css_classes(["media", "drive"]).build();
            let line = gtk::Box::builder().spacing(px(12)).build();
            line.append(&Icon::new("usb", px(21)));
            let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
            texts.append(&ui::label(&p.name, "row-name"));
            let state = match (d.stuck, p.at.is_some()) {
                (true, _) => tr("Em uso: feche os arquivos dele").into(),
                (_, true) => tf!("{}, aberto", space::size(p.size)),
                _ => space::size(p.size),
            };
            texts.append(&ui::label(&state, "row-detail"));
            line.append(&texts);
            let open = gtk::Button::builder().child(&line).css_classes(["choice"]).hexpand(true).build();
            let (me, id, pop) = (drives.clone(), p.id().to_string(), popup.clone());
            open.connect_clicked(move |_| {
                pop.close();
                me.open(&id);
            });
            row.append(&open);
            if i == 0 {
                let eject = ui::icon_button("eject", px(19), &tf!("Ejetar {}", p.name), "round");
                eject.set_valign(gtk::Align::Center);
                let (me, id) = (drives.clone(), d.id().to_string());
                eject.connect_clicked(move |b| {
                    b.set_sensitive(false);
                    me.eject(&id);
                });
                row.append(&eject);
            }
            root.append(&row);
        }
    }
}

/// Tira da caixa em que está, para entrar em outra.
trait Loose {
    fn unparent_from_box(&self);
}

impl<T: IsA<gtk::Widget>> Loose for T {
    fn unparent_from_box(&self) {
        if let Some(b) = self.parent().and_downcast::<gtk::Box>() {
            b.remove(self);
        }
    }
}

impl Island {
    /// Alguém está vendo a tela.
    pub fn show_share(&self, on: bool) {
        if self.share.get_visible() != on {
            self.share.set_visible(on);
            ui::fit_bar(&self.window);
        }
    }

    pub fn show_keys(&self, on: bool) {
        if self.keys.get_visible() != on {
            self.keys.set_visible(on);
            ui::fit_bar(&self.window);
        }
    }

    pub fn new(app: &gtk::Application, clock: &Clock, config: Config, notices: Rc<Notices>, tray: Rc<Tray>, drives: Rc<Drives>) -> Rc<Self> {
        let window = ui::bar(app, "wind-island");
        let shell = gtk::Box::builder().build();
        let pill = gtk::Box::builder().css_classes(["pill", "island"]).build();
        let part = |child: &gtk::Widget, tip: &str| {
            // Sem dica ao passar o mouse: ela cobriria a janela que abre logo acima.
            let b = gtk::ToggleButton::builder().child(child).css_classes(["island-part"]).build();
            b.set_halign(gtk::Align::Center);
            b.set_valign(gtk::Align::Center);
            b.update_property(&[gtk::accessible::Property::Label(tip)]);
            pill.append(&b);
            b
        };
        let share = part(ui::bar_icon("monitor", 22).upcast_ref(), tr("Parar de compartilhar a tela"));
        share.add_css_class("sharing");
        share.set_visible(false);
        let keys = part(ui::bar_icon("keyboard", 22).upcast_ref(), tr("Teclado na tela"));
        keys.set_visible(false);
        let a = app.clone();
        keys.connect_clicked(move |b| {
            b.set_active(false);
            a.activate_action("teclado", None);
        });
        let arrow = part(ui::bar_icon("up", 22).upcast_ref(), tr("Aplicativos em segundo plano"));
        arrow.set_visible(false);
        let bell_icon = ui::bar_icon("bell", 22);
        let dot = gtk::Box::builder().css_classes(["news"]).halign(gtk::Align::End).valign(gtk::Align::Start).can_target(false).build();
        let over = gtk::Overlay::builder().child(&bell_icon).build();
        over.add_overlay(&dot);
        let bell = part(over.upcast_ref(), tr("Notificações"));

        // Só enquanto algo toca. Abre o tocador sozinho, sem o painel.
        let tune = part(ui::bar_icon("music", 22).upcast_ref(), tr("Música"));
        tune.set_visible(false);

        let line = gtk::Box::builder().halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        let net_icon = ui::bar_icon("offline", 22);
        let sound_icon = ui::bar_icon("volume", 22);
        sound_icon.set_visible(false);
        let battery = ui::bar_icon("", 22);
        let battery_group = gtk::Box::builder().spacing(ui::bar_px(4)).valign(gtk::Align::Center).visible(false).build();
        let battery_text = ui::label("", "island-battery");
        battery_text.set_visible(false);
        battery_group.append(&battery);
        battery_group.append(&battery_text);
        let profile = ui::bar_icon("", 22);
        profile.set_visible(false);
        let time = ui::label("", "island-time");
        time.set_justify(gtk::Justification::Center);
        for w in [
            net_icon.upcast_ref::<gtk::Widget>(),
            sound_icon.upcast_ref(),
            profile.upcast_ref(),
            battery_group.upcast_ref(),
            time.upcast_ref(),
        ] {
            line.append(w);
        }
        let button = part(line.upcast_ref(), tr("Sistema"));
        button.add_css_class("island-main");
        window.set_child(Some(&Opening::new(&shell)));

        let (b, i) = (bell.clone(), bell_icon.clone());
        notices.on_state(move |news, quiet| {
            i.set(if quiet { "bell-off" } else { "bell" });
            dot.set_visible(news);
            b.update_property(&[gtk::accessible::Property::Label(match (news, quiet) {
                (true, _) => tr("Notificações novas"),
                (_, true) => tr("Notificações: não perturbe"),
                _ => tr("Notificações"),
            })]);
        });
        for (b, p) in [(&arrow, &tray.popup), (&bell, &notices.popup)] {
            let p2 = p.clone();
            b.connect_clicked(move |b| {
                b.set_active(false);
                p2.toggle();
            });
            let b = b.clone();
            p.on_change(move |open| b.set_active(open));
        }
        let (a, w) = (arrow.clone(), window.clone());
        tray.on_count(move |n| {
            if a.get_visible() != (n > 0) {
                a.set_visible(n > 0);
                ui::fit_bar(&w);
            }
        });
        let popup = Popup::new(app, "wind-panel", ui::Spot::Corner);
        for p in [&tray.popup, &popup] {
            let n = notices.clone();
            p.on_change(move |open| {
                if open {
                    n.hide_all_toasts();
                }
            });
        }
        // A caixa da bandeja nasce acima da setinha.
        let (t, p) = (tray.clone(), pill.clone());
        tray.popup.on_change(move |open| {
            if open {
                let axis = ui::axis();
                let length = if axis == gtk::Orientation::Vertical { p.height() } else { p.width() };
                t.popup.shift(length - t.popup.panel.measure(axis, -1).1 + px(6));
            }
        });

        popup.panel.add_css_class("system-panel");
        popup.panel.set_size_request(px(WIDTH), -1);
        let main = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let head = gtk::Box::builder().spacing(px(10)).margin_bottom(px(9)).build();
        let date = ui::label("", "panel-date");
        date.set_hexpand(true);
        // O mesmo desenho da ilha, com o número ao lado.
        let charge = gtk::Box::builder().spacing(px(6)).css_classes(["panel-battery"]).visible(false).build();
        let (charge_icon, charge_text) = (Icon::new("", px(21)), ui::label("", ""));
        charge.append(&charge_icon);
        charge.append(&charge_text);
        head.append(&date);
        head.append(&charge);
        main.append(&head);
        let volume = Slider::new("volume", tr("Volume"));
        let light = Slider::new("sun", tr("Brilho")).plain();
        light.button.set_can_target(false);
        light.button.set_focusable(false);
        let glow = Slider::new("glow", tr("Luz do teclado")).plain();
        glow.scale.set_round_digits(0);
        // O GTK mede cada botão pelo desenho que está dentro dele. Reserva os mesmos
        // espaços de ponta a ponta, mesmo nos controles que não têm uma gaveta.
        let leading = gtk::SizeGroup::new(gtk::SizeGroupMode::Both);
        let trailing = gtk::SizeGroup::new(gtk::SizeGroupMode::Both);
        for slider in [&volume, &light, &glow] {
            leading.add_widget(&slider.button);
            trailing.add_widget(&slider.more);
        }
        let (t, w, p) = (tune.clone(), window.clone(), popup.clone());
        // Pausar não tira o botão de baixo do mouse: com o tocador aberto, ele só sai quando fechar.
        let playing = Rc::new(Cell::new(false));
        let show = move |on: bool| {
            if t.get_visible() != on {
                t.set_visible(on);
                ui::fit_bar(&w);
            }
        };
        let (s, on_now) = (show.clone(), playing.clone());
        let media = Media::new(move |on| {
            on_now.set(on);
            if on || !p.is_open() {
                s(on);
            }
        });
        popup.on_gone(move || show(playing.get()));
        media.root.set_size_request(px(WIDTH) - px(48), -1);
        popup.set_float(&media.root, "music-card");
        main.append(&volume.root);
        let p_sound = Page::new("sound", tr("Som"));
        main.append(&p_sound.root);
        main.append(&light.root);
        main.append(&glow.root);
        let grid = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(px(15 - GAP)).build();
        main.append(&grid);
        let controls = gtk::Box::builder().spacing(px(6)).margin_top(px(8)).build();
        let pager = gtk::Box::builder().spacing(px(6)).visible(false).build();
        let previous_tiles = ui::icon_button("back", px(16), tr("Página anterior"), "round");
        let next_tiles = ui::icon_button("next", px(16), tr("Próxima página"), "round");
        let tiles_count = ui::label("", "dim");
        pager.append(&previous_tiles);
        pager.append(&tiles_count);
        pager.append(&next_tiles);
        let edit_tiles = gtk::Button::builder()
            .label(tr("Editar botões"))
            .css_classes(["round", "tile-edit"])
            .halign(gtk::Align::End)
            .hexpand(true)
            .build();
        controls.append(&pager);
        controls.append(&edit_tiles);
        main.append(&controls);
        let tile_list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(4)).margin_top(px(8)).build();
        let tile_editor = gtk::ScrolledWindow::builder()
            .child(&tile_list)
            .overlay_scrolling(false)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(px(330))
            .visible(false)
            .build();
        main.append(&tile_editor);
        let sticks = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(9)).margin_top(px(12)).build();
        main.append(&sticks);
        let (d, p) = (Rc::downgrade(&drives), popup.clone());
        drives.on_change(move |list| {
            if let Some(d) = d.upgrade() {
                fill_drives(&sticks, &d, list, &p);
            }
        });
        // Só aparece quando o sistema recusa um pedido.
        let note = ui::label("", "dim");
        note.set_margin_top(px(12));
        note.set_wrap(true);
        // Recado comprido quebra a linha em vez de alargar o painel.
        note.set_max_width_chars(1);
        note.set_hexpand(true);
        note.set_ellipsize(gtk::pango::EllipsizeMode::None);
        note.set_visible(false);
        main.append(&note);
        popup.panel.append(&main);

        let asked = Rc::new(std::cell::Cell::new(false));
        share.connect_clicked(move |b| {
            b.set_active(false);
            if asked.replace(true) {
                return;
            }
            let asked = asked.clone();
            glib::spawn_future_local(async move {
                let lines = [tr("Quem está vendo deixa de ver na hora.").to_string()];
                if crate::dialog::ask("wind-compartilhar", "monitor", tr("Parar de compartilhar a tela?"), &lines, &[], tr("Parar")).await {
                    crate::share::stop().await;
                }
                asked.set(false);
            });
        });
        let me = Rc::new(Island {
            popup,
            button,
            share,
            keys,
            net_icon,
            sound_icon,
            battery,
            battery_round: Cell::default(),
            battery_now: Cell::default(),
            profile_round: Cell::default(),
            energy_mode: Cell::default(),
            battery_group,
            battery_text,
            profile,
            charge,
            charge_icon,
            charge_text,
            tune,
            alone: Cell::default(),
            bus: RefCell::default(),
            audio: RefCell::default(),
            volume,
            light,
            light_how: RefCell::default(),
            light_round: Cell::default(),
            light_pending: Cell::default(),
            glow,
            glow_round: Cell::default(),
            level: Level::new(app),
            asked: Cell::default(),
            glow_seen: Cell::new(power::glow().and_then(|g| g.now())),
            glow_lit: Cell::default(),
            glow_id: RefCell::default(),
            glow_hardware: Cell::default(),
            grid,
            media,
            _drives: drives,
            note,
            t_net: Tile::new("wired", tr("Internet"), true),
            t_bt: Tile::new("bluetooth", "Bluetooth", true),
            t_energy: Tile::new("energy", tr("Energia"), true),
            t_mic: Tile::new("mic", tr("Microfone"), false),
            t_shot: Tile::new("capture", tr("Capturar"), false),
            t_plane: Tile::new("plane", tr("Modo avião"), false),
            t_vpn: Tile::new("shield", "VPN", true),
            p_sound,
            p_wifi: Page::new("wifi", "Wi-Fi"),
            p_bt: Page::new("bluetooth", "Bluetooth"),
            p_energy: Page::new("energy", tr("Energia")),
            p_vpn: Page::new("vpn", "VPN"),
            vpns: RefCell::default(),
            page: Cell::new(""),
            shown: RefCell::default(),
            tile_order: RefCell::new(read_panel_order(&config.get().keys.own)),
            own: RefCell::new(config.get().keys.own.iter().map(|o| (o.clone(), Tile::own(o))).collect()),
            t_quiet: Tile::new("bell-off", tr("Não perturbe"), false),
            t_night: Tile::new("sun", tr("Luz noturna"), false),
            t_dark: Tile::new("moon", tr("Tema escuro"), false),
            t_boost: Tile::new("gamepad", "GameMode", false),
            t_touch: Tile::new("keyboard", tr("Teclado na tela"), false),
            notices,
            config: config.clone(),
            tile_page: Cell::default(),
            pager,
            previous_tiles,
            next_tiles,
            tiles_count,
            edit_tiles,
            tile_editor,
            tile_list,
            net: RefCell::default(),
            net_round: Cell::default(),
            bt_round: Cell::default(),
            vpn_round: Cell::default(),
            wifi_round: Cell::default(),
            wifi_error: RefCell::default(),
            bt: RefCell::default(),
            agent: RefCell::default(),
            pairing: bt::Target::default(),
            live: RefCell::default(),
            base: RefCell::default(),
            window,
            shell,
            shoot: RefCell::default(),
            pill,
            line,
            time,
        });
        let (c, t) = (clock.clone(), me.time.clone());
        clock.on_tick(move || {
            // Na barra em pé, a hora fica em cima dos minutos.
            let now = clock::time();
            t.set_label(&if ui::look().side.vertical() { now.replace(':', "\n") } else { now });
            date.set_label(&clock::short_date());
        });
        me.t_shot.set(false, tr("Foto ou vídeo da tela"));
        me.wire();
        me.wire_extras();
        let weak = Rc::downgrade(&me);
        let sound = Audio::new(false, move |s| {
            if let Some(me) = weak.upgrade() {
                me.show_audio(s);
            }
        });
        sound.connect();
        *me.audio.borrow_mut() = Some(sound);
        if let Some(g) = power::glow() {
            let weak = Rc::downgrade(&me);
            let light = g.clone();
            g.watch(move || {
                if let (Some(me), Some(now)) = (weak.upgrade(), light.now()) {
                    // O aviso é da própria tecla do aparelho, não de uma escrita nossa.
                    me.glow_hardware.set(Some(std::time::Instant::now()));
                    me.glow_round.set(me.glow_round.get().wrapping_add(1));
                    me.seen_glow(&light, now);
                    me.show_glow(&light, now);
                    me.level.show("glow", now as f64 / light.max as f64);
                }
            });
        }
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
        self.base.borrow_mut().extend(bt::remember_power(&c));
        let me = Rc::downgrade(&self);
        let net_watch = net::watch(&c, move || {
            if let Some(me) = me.upgrade() {
                me.spawn(|me, c| async move {
                    if me.popup.is_open() {
                        me.refresh_vpn(&c).await;
                    }
                    me.refresh_net(&c).await;
                });
            }
        });
        self.base.borrow_mut().push(net_watch);
        self.base.borrow_mut().push(power::watch_wake(&c, move || clock.sync()));
        // Também sem bateria: ela pode chegar depois, e quem não tem não recebe aviso nenhum.
        let me = Rc::downgrade(&self);
        let w = power::watch_battery(&c, move || {
            if let Some(me) = me.upgrade() {
                me.spawn(|me, c| async move { me.refresh_battery(&c).await });
            }
        });
        self.base.borrow_mut().push(w);
        // O serviço pode entrar depois da Wind, ou reiniciar. Não o ligamos nem fazemos polling.
        let me = Rc::downgrade(&self);
        self.base.borrow_mut().push(power::watch_battery_owner(&c, move || {
            if let Some(me) = me.upgrade() {
                me.spawn(|me, c| async move { me.refresh_battery(&c).await });
            }
        }));
        self.spawn(|me, c| async move { me.refresh_battery(&c).await });
        self.refresh_net(&c).await;
        let me = Rc::downgrade(&self);
        self.base.borrow_mut().push(power::watch_profiles(&c, move || {
            if let Some(me) = me.upgrade() {
                me.spawn(|me, c| async move { me.refresh_energy(&c).await });
            }
        }));
        let me = Rc::downgrade(&self);
        self.base.borrow_mut().push(power::watch_profile_owner(&c, move || {
            if let Some(me) = me.upgrade() {
                me.spawn(|me, c| async move { me.refresh_energy(&c).await });
            }
        }));
        self.refresh_energy(&c).await;
    }

    fn spawn<F: Future<Output = ()> + 'static>(self: &Rc<Self>, f: impl FnOnce(Rc<Self>, gio::DBusConnection) -> F) {
        let c = self.bus.borrow().clone();
        if let Some(c) = c {
            glib::spawn_future_local(f(self.clone(), c));
        }
    }

    async fn refresh_battery(&self, c: &gio::DBusConnection) {
        // Uma resposta antiga não deve sumir com a bateria depois de o serviço voltar.
        let mine = self.battery_round.get().wrapping_add(1);
        self.battery_round.set(mine);
        let b = power::battery(c).await;
        if self.battery_round.get() != mine {
            return;
        }
        self.battery_now.set(b);
        self.draw_energy_indicator();
    }

    /// Um único indicador com a bateria. Sem bateria, só Economia ou Desempenho precisam de ícone.
    fn draw_energy_indicator(&self) {
        let b = self.battery_now.get();
        let mode = self.energy_mode.get();
        let before = (self.battery_group.get_visible(), self.profile.get_visible());
        let profile = mode.map(power::indicator_profile);
        let detail = profile.map(|id| tf!("Modo atual: {}", power::profile_name(id)));
        let separate = b.is_none() && matches!(mode, Some(icon::BatteryMode::Economy | icon::BatteryMode::Performance));
        self.profile.set_visible(separate);
        self.battery_group.set_visible(b.is_some());
        self.charge.set_visible(b.is_some());
        if separate {
            self.profile.set(power::profile_icon(profile.unwrap_or("balanced")));
            self.profile.set_can_target(true);
            self.profile.set_tooltip_text(detail.as_deref());
            if let Some(text) = &detail {
                self.profile.update_property(&[gtk::accessible::Property::Label(text)]);
            }
        }
        if let Some((pct, charging)) = b {
            let shape = icon::battery_indicator(pct, charging, mode.unwrap_or_default());
            for i in [&self.battery, &self.charge_icon] {
                i.set_shape(&shape);
            }
            let percent = format!("{pct:.0}%");
            self.charge_text.set_label(&percent);
            self.battery_text.set_label(&percent);
            let mut text = format!("{}{pct:.0}%", if charging { tr("Carregando, ") } else { tr("Bateria ") });
            if let Some(detail) = detail {
                text.push_str(&format!(". {detail}"));
            }
            self.charge_text.update_property(&[gtk::accessible::Property::Label(&text)]);
            self.battery_group.update_property(&[gtk::accessible::Property::Label(&text)]);
            self.battery_group.set_tooltip_text(Some(&text));
        }
        if before != (self.battery_group.get_visible(), self.profile.get_visible()) {
            if let Some(window) = self.pill.root().and_downcast::<gtk::ApplicationWindow>() {
                ui::fit_bar(&window);
            }
        }
    }

    async fn refresh_net(&self, c: &gio::DBusConnection) {
        let round = self.net_round.get().wrapping_add(1);
        self.net_round.set(round);
        let s = net::status(c).await;
        if self.net_round.get() != round {
            return;
        }
        let (name, title) = match s.link {
            net::Link::Wifi => ("wifi", "Wi-Fi"),
            net::Link::Wired => ("wired", tr("Internet")),
            net::Link::Offline if s.wifi_device => ("offline", "Wi-Fi"),
            net::Link::Offline => ("offline", tr("Internet")),
        };
        self.net_icon.set(name);
        self.t_net.icon.set(if name == "offline" && s.wifi_device { "wifi" } else { name });
        self.t_net.title.set_label(title);
        let detail = match s.link {
            net::Link::Offline if s.wifi_device && !s.wifi_on => tr("Desligado").into(),
            net::Link::Offline => tr("Sem conexão").into(),
            _ if s.name.is_empty() => tr("Conectado").into(),
            net::Link::Wired => tf!("Conectado por cabo: {}", s.name),
            _ => tf!("Conectado a {}", s.name),
        };
        self.t_net.name(if s.link == net::Link::Wifi { &s.name } else { "" });
        self.t_net.set(s.link != net::Link::Offline, &detail);
        if let Some(m) = &self.t_net.more {
            // Sem Wi-Fi e sem nenhuma VPN, a seta é o caminho para adicionar uma.
            m.set_visible(s.wifi_device || (s.managed && self.vpns.borrow().is_empty()));
        }
        if !s.wifi_device {
            self.leave("wifi");
        }
        *self.net.borrow_mut() = s;
        self.layout();
    }

    // Painel.

    fn wire(self: &Rc<Self>) {
        for (button, forward) in [(&self.previous_tiles, false), (&self.next_tiles, true)] {
            let me = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    if me.page.get() == "bluetooth" {
                        me.close_bt();
                    }
                    me.show_page("");
                    let page = me.tile_page.get();
                    me.tile_page.set(if forward { page + 1 } else { page.saturating_sub(1) });
                    me.layout();
                }
            });
        }
        let me = Rc::downgrade(self);
        self.edit_tiles.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.edit_panel(!me.tile_editor.get_visible());
            }
        });
        let me = Rc::downgrade(self);
        self.popup.on_change(move |open| {
            if let Some(me) = me.upgrade() {
                if open {
                    me.media.start();
                    if me.alone.get() { me.media.focus() } else { me.opened() }
                }
                me.mark();
            }
        });
        let me = Rc::downgrade(self);
        self.popup.on_gone(move || {
            if let Some(me) = me.upgrade() {
                me.closed();
                me.alone.set(false);
                me.popup.show_panel(true);
                me.mark();
            }
        });
        let me = Rc::downgrade(self);
        self.tune.connect_clicked(move |b| {
            b.set_active(false);
            if let Some(me) = me.upgrade() {
                me.toggle_music();
            }
        });
        // O tocador fechou: sozinho, não sobra nada para mostrar.
        let me = Rc::downgrade(self);
        self.media.root.connect_visible_notify(move |r| {
            if let Some(me) = me.upgrade().filter(|me| !r.get_visible() && me.alone.get()) {
                me.popup.close();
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

        let me = Rc::downgrade(self);
        self.glow.on_drag(move |v| {
            if let Some(me) = me.upgrade() {
                me.set_glow(v.round() as u32);
            }
        });
        let me = Rc::downgrade(self);
        self.glow.button.connect_clicked(move |_| {
            if let Some(me) = me.upgrade()
                && let Some(g) = power::glow()
                && let Some(now) = g.now()
            {
                me.seen_glow(&g, now);
                let next = g.turn(now, me.glow_lit.get(), power::Turn::Toggle);
                me.show_glow(&g, next);
                me.set_glow(next);
            }
        });

        self.goto(&self.volume.more, "sound", |_| {});
        self.goto(self.t_vpn.more.as_ref().unwrap(), "vpn", |me| me.fill_vpn());
        let me = Rc::downgrade(self);
        self.t_net.more.as_ref().unwrap().connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            let page = if me.net.borrow().wifi_device { "wifi" } else { "vpn" };
            if me.toggle_page(page) {
                if page == "wifi" { me.open_wifi() } else { me.fill_vpn() }
            }
        });
        let me = Rc::downgrade(self);
        self.t_vpn.main.connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            me.note.set_visible(false);
            me.spawn(|me, c| async move {
                let all = me.vpns.borrow().clone();
                let on: Vec<&Vpn> = all.iter().filter(|v| v.state != vpn::State::Off).collect();
                if on.is_empty() {
                    if let Some(v) = vpn::favourite(&all) {
                        me.t_vpn.set(false, &tf!("Conectando a {}", v.name));
                        me.start_vpn(&c, v).await;
                    }
                } else {
                    for v in on {
                        me.report(&me.t_vpn, vpn::turn_off(&c, v).await);
                    }
                }
                me.refresh_vpn(&c).await;
            });
        });
        for (tile, page) in [(&self.t_bt, "bluetooth"), (&self.t_energy, "energy")] {
            let more = tile.more.as_ref().unwrap();
            match page {
                "bluetooth" => self.goto(more, page, |me| me.open_bt()),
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
        // O botão alterna a economia e o último modo escolhido; só a seta abre as opções.
        let me = Rc::downgrade(self);
        self.t_energy.main.connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            me.spawn(|me, c| async move {
                let Some(p) = power::profiles(&c).await else { return };
                let remembered = crate::config::text("energia", "ultimo_modo");
                let Some(next) = power::toggle_profile(&p, remembered.as_deref()) else { return };
                me.report(&me.t_energy, power::set_profile(&c, next).await);
                me.refresh_energy(&c).await;
            });
        });
        let me = Rc::downgrade(self);
        self.t_shot.main.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.popup.close();
                if let Some(f) = &*me.shoot.borrow() {
                    f();
                }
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

    fn pages(&self) -> [&Page; 5] {
        [&self.p_sound, &self.p_wifi, &self.p_bt, &self.p_energy, &self.p_vpn]
    }

    /// Abre uma gaveta e fecha a que estava aberta. Vazio fecha todas.
    fn show_page(&self, page: &'static str) {
        if self.page.replace(page) == page {
            return;
        }
        let room = self.room();
        for p in self.pages() {
            let on = p.id == page;
            if on {
                p.scroll.set_max_content_height(room);
            }
            p.open(on);
        }
        self.point();
    }

    /// Clicar na seta de novo fecha. Diz se abriu.
    fn toggle_page(&self, page: &'static str) -> bool {
        let open = self.page.get() != page;
        self.show_page(if open { page } else { "" });
        open
    }

    /// A seta de quem está aberto aponta para baixo.
    fn point(&self) {
        let page = self.page.get();
        let net = if self.net.borrow().wifi_device { "wifi" } else { "vpn" };
        let arrows = [
            (Some(&self.volume.more), "sound"),
            (self.t_net.more.as_ref(), net),
            (self.t_bt.more.as_ref(), "bluetooth"),
            (self.t_energy.more.as_ref(), "energy"),
            (self.t_vpn.more.as_ref(), "vpn"),
        ];
        for (b, id) in arrows {
            let Some(b) = b else { continue };
            let on = id == page;
            if on {
                b.add_css_class("open")
            } else {
                b.remove_css_class("open")
            }
            b.update_state(&[gtk::accessible::State::Expanded(Some(on))]);
        }
    }

    /// Quanto a lista de uma gaveta pode crescer sem o painel sair da tela.
    fn room(&self) -> i32 {
        let Some((_, high)) = ui::screen() else { return px(320) };
        let tall = |w: &gtk::Widget| if w.is_visible() { w.measure(gtk::Orientation::Vertical, -1).1 } else { 0 };
        let open: i32 = self.pages().iter().map(|p| tall(p.root.upcast_ref())).sum();
        let player = tall(self.media.root.upcast_ref()) + px(50);
        let used = tall(self.popup.panel.upcast_ref()) - open + if self.media.root.is_visible() { player } else { 0 };
        // A barra, os vãos e o que a gaveta tem além da lista.
        (high - used - px(68 + 36 + 60)).clamp(px(130), px(340))
    }

    /// O aparelho saiu com a gaveta dele aberta.
    fn leave(&self, page: &str) {
        if self.page.get() == page {
            self.show_page("");
        }
    }

    fn goto(self: &Rc<Self>, b: &gtk::Button, page: &'static str, before: impl Fn(&Rc<Self>) + 'static) {
        let me = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(me) = me.upgrade()
                && me.toggle_page(page)
            {
                before(&me);
            }
        });
    }

    /// Mostra no próprio botão quando o sistema recusa um pedido.
    fn report(&self, tile: &Tile, r: Result<(), glib::Error>) {
        if let Err(e) = r {
            eprintln!("wind-shell: {}: {}", tile.title.label(), bus::explain(&e));
            self.note.set_label(&tf!("{}: o sistema não aceitou o pedido.", tile.title.label()));
            self.note.set_visible(true);
        }
    }

    /// Abre e fecha o painel. Com o tocador aberto sozinho, o painel aparece embaixo dele.
    pub fn toggle(self: &Rc<Self>) {
        if self.popup.is_open() && self.alone.replace(false) {
            self.popup.show_panel(true);
            self.opened();
            return self.mark();
        }
        self.popup.toggle();
    }

    fn toggle_music(&self) {
        if self.popup.is_open() {
            return self.popup.close();
        }
        self.alone.set(true);
        self.popup.show_panel(false);
        self.popup.open();
    }

    /// O botão de quem está aberto fica marcado.
    fn mark(&self) {
        let (open, alone) = (self.popup.is_open(), self.alone.get());
        self.button.set_active(open && !alone);
        self.tune.set_active(open && alone);
    }

    fn opened(self: &Rc<Self>) {
        self.note.set_visible(false);
        self.page.set("");
        self.pages().iter().for_each(|p| p.shut());
        self.point();
        self.tile_page.set(0);
        self.edit_panel(false);
        self.show_extras();
        self.layout();
        // Sem Wi-Fi ou se todos os botões estiverem ocultos, outro controle recebe o teclado.
        let first = self.shown.borrow().first().and_then(|id| self.tile(*id));
        if !first.is_some_and(|(_, main)| main.grab_focus()) {
            self.popup.panel.child_focus(gtk::DirectionType::TabForward);
        }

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
                me.live.borrow_mut().extend(w);
            }
            me.refresh_vpn(&c).await;
            me.refresh_net(&c).await;
            me.refresh_bt(&c).await;
            me.refresh_energy(&c).await;
        });
        match power::glow().and_then(|g| Some((g.now()?, g))) {
            Some((now, g)) => {
                self.seen_glow(&g, now);
                self.show_glow(&g, now);
            }
            None => self.glow.root.set_visible(false),
        }
        let (me, mine) = (self.clone(), self.light_round.get());
        glib::spawn_future_local(async move {
            let l = power::light().await;
            if me.light_round.get() != mine {
                return;
            }
            me.light.root.set_visible(l.is_some());
            *me.light_how.borrow_mut() = l.map(|(how, v)| {
                me.light.set(v);
                how
            });
        });
    }

    fn closed(self: &Rc<Self>) {
        self.live.borrow_mut().clear();
        self.media.stop();
        ui::clear(&self.p_wifi.list);
        self.p_wifi.say("");
        self.close_bt();
    }

    fn radios_on(&self) -> bool {
        let n = self.net.borrow();
        (n.wifi_device && n.wifi_on) || self.bt.borrow().on
    }

    fn tiles(&self) -> [&Tile; OWN] {
        [
            &self.t_net, &self.t_bt, &self.t_energy, &self.t_mic, &self.t_plane, &self.t_vpn, &self.t_shot,
            &self.t_quiet, &self.t_night, &self.t_dark, &self.t_boost, &self.t_touch,
        ]
    }

    /// O botão de um número, fixo ou da pessoa: a peça inteira e a parte que se aperta.
    fn tile(&self, id: usize) -> Option<(gtk::Box, gtk::Button)> {
        match self.tiles().get(id) {
            Some(t) => Some((t.root.clone(), t.main.clone())),
            None => self.own.borrow().get(id - OWN).map(|(_, t)| (t.root.clone(), t.main.clone())),
        }
    }

    fn available_tiles(&self) -> Vec<bool> {
        let (wifi, blue) = (self.net.borrow().wifi_device, self.bt.borrow().adapter.is_some());
        let mut all = vec![true, blue, self.t_energy.works.get(), self.t_mic.works.get(), wifi || blue, !self.vpns.borrow().is_empty(), true];
        all.extend([true, true, true, self.t_boost.works.get(), true]);
        all.extend(self.own.borrow().iter().map(|(o, _)| !matches!(&o.run, keys::Run::App(id) if apps::find(id).is_none())));
        all
    }

    /// Os botões que só espelham uma preferência. O GameMode é perguntado a quem cuida dele.
    fn show_extras(self: &Rc<Self>) {
        let d = self.config.get();
        self.t_quiet.set(d.quiet, tr("Os avisos vão direto para a lista"));
        let time = |m: i32| format!("{:02}:{:02}", m / 60, m % 60);
        let hours = tf!("{} até {}", time(d.night.from), time(d.night.to));
        self.t_night.set(d.night.on, &hours);
        self.t_night.name(if d.night.on { &hours } else { "" });
        self.t_dark.set(d.look.theme.is_dark(), "");
        self.t_touch.set(d.touch_keys, "");
        drop(d);
        if !games::boost_ready() {
            self.t_boost.works.set(false);
            return;
        }
        self.t_boost.works.set(true);
        let me = self.clone();
        glib::spawn_future_local(async move {
            let (on, ours) = games::held().await;
            me.show_boost(on, ours);
        });
    }

    fn show_boost(&self, on: bool, ours: bool) {
        self.t_boost.set(on, tr("Desempenho máximo enquanto estiver ligado"));
        self.t_boost.name(if on && !ours { tr("Ligado por um jogo") } else { "" });
    }

    /// Grava uma preferência que outra parte da Wind aplica.
    fn prefer(&self, group: &str, key: &str, on: bool) {
        config::save(group, key, if on { "true" } else { "false" });
        crate::tell("recarregar");
    }

    fn wire_extras(self: &Rc<Self>) {
        let on = |tile: &Tile, f: fn(&Rc<Self>)| {
            let me = Rc::downgrade(self);
            tile.main.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    f(&me);
                }
            });
        };
        on(&self.t_quiet, |me| {
            me.notices.toggle_quiet();
            me.show_extras();
        });
        // Os programas destes dois são baixados na página deles, na primeira vez.
        on(&self.t_night, |me| {
            if system::has(night::PROGRAM) {
                me.prefer("luz_noturna", "ligada", !me.config.get().night.on);
            } else {
                me.popup.close();
                crate::settings_page("tela");
            }
        });
        on(&self.t_touch, |me| {
            if system::has(support::KEYBOARD) {
                me.prefer("acessibilidade", "teclado_na_tela", !me.config.get().touch_keys);
            } else {
                me.popup.close();
                crate::settings_page("acessibilidade");
            }
        });
        on(&self.t_dark, |me| {
            let theme = me.config.get().look.theme;
            if theme.is_dark() {
                // No claro a escolha do preto não aparece, e não pode se perder.
                let black = theme == Theme::Dark { black: true };
                config::save("aparencia", "preto_absoluto", if black { "true" } else { "false" });
            }
            config::save("aparencia", "tema", if theme.is_dark() { "claro" } else { "escuro" });
            crate::tell("recarregar");
        });
        on(&self.t_boost, |me| {
            let me = me.clone();
            glib::spawn_future_local(async move {
                let (_, ours) = games::held().await;
                if !games::hold(!ours).await {
                    me.say_note(tr("O GameMode não respondeu."));
                }
                let (on, ours) = games::held().await;
                me.show_boost(on, ours);
            });
        });
        self.wire_own();
    }

    fn wire_own(self: &Rc<Self>) {
        for (own, tile) in self.own.borrow().iter() {
            let (me, own) = (Rc::downgrade(self), own.clone());
            tile.main.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    me.popup.close();
                    quick::run(&own);
                }
            });
        }
    }

    fn say_note(&self, text: &str) {
        self.note.set_label(text);
        self.note.set_visible(!text.is_empty());
    }

    /// O `wind.conf` mudou: a ordem dos botões e, se for o caso, os atalhos da pessoa.
    fn read_order(self: &Rc<Self>) {
        let now = self.config.get().keys.own.clone();
        let same = self.own.borrow().iter().map(|(o, _)| o).eq(now.iter());
        let order = read_panel_order(&now);
        if same && *self.tile_order.borrow() == order {
            return;
        }
        if !same {
            ui::clear(&self.grid);
            self.shown.borrow_mut().clear();
            self.own.replace(now.iter().map(|o| (o.clone(), Tile::own(o))).collect());
            self.wire_own();
        }
        self.tile_order.replace(order);
        self.layout();
        self.fill_tile_editor(None);
    }

    /// Mostra só os botões escolhidos que têm o que controlar neste computador.
    fn layout(&self) {
        let (wifi, blue) = (self.net.borrow().wifi_device, self.bt.borrow().adapter.is_some());
        self.t_plane.set((wifi || blue) && !self.radios_on(), tr("Desliga o Wi-Fi e o Bluetooth"));
        let available = self.available_tiles();
        let order: Vec<usize> = self.tile_order.borrow().iter().copied().filter(|&id| available[id]).collect();
        let count = order.len().div_ceil(PER_PAGE).max(1);
        let at = self.tile_page.get().min(count - 1);
        self.tile_page.set(at);
        self.pager.set_visible(count > 1 && !self.tile_editor.get_visible());
        self.previous_tiles.set_sensitive(at > 0);
        self.next_tiles.set_sensitive(at + 1 < count);
        self.tiles_count.set_label(&tf!("Página {} de {}", at + 1, count));
        let now = order.into_iter().skip(at * PER_PAGE).take(PER_PAGE).collect::<Vec<_>>();
        if let Some(m) = &self.t_net.more {
            m.set_visible(wifi || (self.net.borrow().managed && !now.contains(&5)));
        }
        if *self.shown.borrow() == now {
            return;
        }
        // Refazer a grade tira o foco do botão em que o teclado estava.
        let focused = GtkWindowExt::focus(&self.popup.window).filter(|f| f.is_ancestor(&self.grid));
        // Quem saiu da página não deixa a gaveta aberta ou o pareamento sem dono.
        for id in ["wifi", "bluetooth", "energy", "vpn"] {
            let tile = match id {
                "wifi" => 0,
                "bluetooth" => 1,
                "energy" => 2,
                _ => 5,
            };
            if !now.contains(&tile) && !(id == "vpn" && now.contains(&0) && !self.net.borrow().wifi_device) {
                self.leave(id);
            }
        }
        let net = if now.contains(&5) { vec![&self.p_wifi] } else { vec![&self.p_wifi, &self.p_vpn] };
        let pages = |id: usize| match id {
            0 => net.clone(),
            1 => vec![&self.p_bt],
            2 => vec![&self.p_energy],
            5 => vec![&self.p_vpn],
            _ => vec![],
        };
        let tile = |id: usize| self.tile(id).map(|(root, _)| root);
        for t in (0..available.len()).filter_map(tile) {
            t.unparent_from_box();
        }
        for p in [&self.p_wifi, &self.p_bt, &self.p_energy, &self.p_vpn] {
            p.root.unparent_from_box();
        }
        ui::clear(&self.grid);
        for pair in now.chunks(2) {
            let row = gtk::Box::builder().homogeneous(true).spacing(px(GAP)).margin_top(px(GAP)).build();
            pair.iter().filter_map(|&id| tile(id)).for_each(|t| row.append(&t));
            self.grid.append(&row);
            pair.iter().flat_map(|&id| pages(id)).for_each(|p| self.grid.append(&p.root));
        }
        if let Some(f) = focused.filter(|f| f.is_ancestor(&self.grid)) {
            f.grab_focus();
        }
        self.shown.replace(now);
    }

    fn edit_panel(self: &Rc<Self>, on: bool) {
        if on {
            self.close_bt();
            self.show_page("");
        }
        self.tile_editor.set_visible(on);
        self.grid.set_visible(!on);
        self.edit_tiles.set_label(if on { tr("Concluir") } else { tr("Editar botões") });
        if on {
            self.fill_tile_editor(None);
        }
        self.layout();
    }

    fn fill_tile_editor(self: &Rc<Self>, focus: Option<(usize, EditorAction)>) {
        if !self.tile_editor.get_visible() {
            return;
        }
        ui::clear(&self.tile_list);
        let mut focus_to = None;
        let order = self.tile_order.borrow().clone();
        let available = self.available_tiles();
        let selected: Vec<usize> = order.iter().copied().filter(|&id| available[id]).collect();
        let others = (0..available.len()).filter(|&id| available[id] && !selected.contains(&id));
        let mut names: Vec<String> = [tr("Internet"), "Bluetooth", tr("Energia"), tr("Microfone"), tr("Modo avião"), "VPN", tr("Capturar")]
            .into_iter()
            .chain([tr("Não perturbe"), tr("Luz noturna"), tr("Tema escuro"), "GameMode", tr("Teclado na tela")])
            .map(String::from)
            .collect();
        names.extend(self.own.borrow().iter().map(|(o, _)| quick::title(o)));
        let count = selected.len();
        for (n, id) in selected.iter().copied().chain(others).enumerate() {
            if n == count {
                let title = ui::label(tr("Para adicionar"), "group");
                title.set_margin_top(px(if count > 0 { 10 } else { 0 }));
                self.tile_list.append(&title);
            }
            let row = gtk::Box::builder().spacing(px(6)).css_classes(["tile-edit-row"]).build();
            let name = ui::label(&names[id], "tile-title");
            name.set_hexpand(true);
            row.append(&name);
            if let Some(at) = selected.iter().position(|&i| i == id) {
                for (action, icon, tip, other) in [
                    (EditorAction::Up, "up", tr("Mover para cima"), at.checked_sub(1).map(|i| selected[i])),
                    (EditorAction::Down, "down", tr("Mover para baixo"), selected.get(at + 1).copied()),
                ] {
                    let b = ui::icon_button(icon, px(16), tip, "round");
                    b.update_property(&[gtk::accessible::Property::Label(&format!("{}: {tip}", names[id]))]);
                    b.set_sensitive(other.is_some());
                    if focus == Some((id, action)) && other.is_some() {
                        focus_to = Some(b.clone());
                    }
                    let me = Rc::downgrade(self);
                    b.connect_clicked(move |_| {
                        if let (Some(me), Some(other)) = (me.upgrade(), other) {
                            {
                                let mut ids = me.tile_order.borrow_mut();
                                if let (Some(a), Some(b)) = (ids.iter().position(|&i| i == id), ids.iter().position(|&i| i == other)) {
                                    ids.swap(a, b);
                                }
                            }
                            me.save_tile_order((id, action));
                        }
                    });
                    row.append(&b);
                }
            }
            let included = order.contains(&id);
            let tip = if included { tr("Remover") } else { tr("Adicionar") };
            let b = ui::icon_button(if included { "minus" } else { "plus" }, px(17), tip, "round");
            b.update_property(&[gtk::accessible::Property::Label(&format!("{}: {tip}", names[id]))]);
            // Se o botão de mover ficou desativado, conserva o foco na linha.
            if focus.is_some_and(|(target, _)| target == id) && focus_to.is_none() {
                focus_to = Some(b.clone());
            }
            let me = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    {
                        let mut ids = me.tile_order.borrow_mut();
                        if included {
                            ids.retain(|&i| i != id);
                        } else if !ids.contains(&id) {
                            ids.push(id);
                        }
                    }
                    me.save_tile_order((id, EditorAction::Toggle));
                }
            });
            row.append(&b);
            self.tile_list.append(&row);
        }
        // Os da pessoa são os atalhos dela: um lugar só para criar, e servem também ao teclado e ao botão de atalhos.
        let row = gtk::Box::builder().spacing(px(6)).css_classes(["tile-edit-row"]).build();
        let name = ui::label(tr("Um app ou comando seu"), "tile-title");
        name.set_hexpand(true);
        row.append(&name);
        let new = ui::icon_button("next", px(16), tr("Criar nos atalhos"), "round");
        let popup = self.popup.clone();
        new.connect_clicked(move |_| {
            popup.close();
            crate::settings_page("atalhos");
        });
        row.append(&new);
        self.tile_list.append(&row);
        if let Some(button) = focus_to {
            button.grab_focus();
        } else if focus.is_some() {
            self.edit_tiles.grab_focus();
        }
    }

    fn save_tile_order(self: &Rc<Self>, focus: (usize, EditorAction)) {
        let own = self.own.borrow();
        let key = |&id: &usize| PANEL_TILES.get(id).map(|k| k.to_string()).or_else(|| own.get(id - OWN).map(|(o, _)| o.group.clone()));
        let keys = self.tile_order.borrow().iter().filter_map(key).collect::<Vec<_>>();
        drop(own);
        crate::config::save("painel", "botoes", &crate::config::join(&keys));
        self.layout();
        // Espera o clique terminar antes de substituir a linha em que ele aconteceu.
        let me = self.clone();
        glib::idle_add_local_once(move || me.fill_tile_editor(Some(focus)));
    }

    // Som.

    fn show_audio(self: &Rc<Self>, s: &audio::State) {
        self.volume.root.set_visible(!s.sinks.is_empty() || !s.sources.is_empty());
        self.volume.button.set_sensitive(s.current().is_some());
        self.volume.scale.set_sensitive(s.current().is_some());
        self.sound_icon.set_visible(s.current().is_some());
        if let Some(c) = s.current() {
            let shown = if c.muted { 0.0 } else { c.volume.min(1.0) };
            // Não briga com a mão de quem está arrastando a barra.
            if (self.volume.scale.value() - shown).abs() > 0.011 {
                self.volume.set(shown);
            }
            let icon = sound_icon(shown);
            self.volume.icon.set(icon);
            self.sound_icon.set(icon);
        }
        match s.mic {
            Some(muted) => {
                self.t_mic.icon.set(if muted { "mic-off" } else { "mic" });
                self.t_mic.set(!muted, if muted { tr("Desligado") } else { tr("Ligado") });
            }
            None => self.t_mic.works.set(false),
        }
        self.layout();
        if !self.popup.is_open() {
            return;
        }
        ui::clear(&self.p_sound.list);
        if !s.sinks.is_empty() {
            self.p_sound.group(tr("Saída"));
        }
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
        if !s.sinks.is_empty() && !s.sources.is_empty() {
            self.p_sound.group(tr("Microfone"));
        }
        for (name, label, default) in &s.sources {
            let (me, name) = (Rc::downgrade(self), name.clone());
            self.p_sound.row("mic", label, "", *default, move |_| {
                if let Some(me) = me.upgrade()
                    && let Some(a) = me.audio.borrow().as_ref()
                {
                    a.set_default_source(&name);
                }
            });
        }
        self.p_sound.say(if s.sinks.is_empty() { tr("Nenhuma saída de som encontrada.") } else { "" });
    }

    /// Teclas de volume do teclado. Sem degrau, tira ou devolve o som.
    pub fn step_sound(&self, step: Option<f64>) {
        let audio = self.audio.borrow();
        let Some((a, c)) = audio.as_ref().and_then(|a| Some((a, a.state().current()?.clone()))) else { return };
        let Some(step) = step else {
            self.asked.set(None);
            a.toggle_mute();
            let v = if c.muted { c.volume.min(1.0) } else { 0.0 };
            return self.level.show(sound_icon(v), v);
        };
        let recent = self.asked.get().filter(|(_, at)| at.elapsed() < Duration::from_millis(400)).map(|(v, _)| v);
        // Baixar o volume de quem está sem som não devolve o som.
        let now = recent.unwrap_or(if c.muted && step < 0.0 { 0.0 } else { c.volume });
        let v = (now + step).clamp(0.0, 1.0);
        if !(c.muted && step < 0.0) {
            self.asked.set(Some((v, std::time::Instant::now())));
            a.set_volume(v);
        }
        self.level.show(sound_icon(v), v);
    }

    /// Diz em qual área de trabalho se está.
    pub fn show_area(&self, now: usize, all: usize) {
        self.level.area(now, all);
    }

    /// A tecla do microfone.
    pub fn turn_mic(&self) {
        let audio = self.audio.borrow();
        let Some((a, muted)) = audio.as_ref().and_then(|a| Some((a, a.state().mic?))) else { return };
        a.toggle_mic();
        let (icon, text) = if muted { ("mic", tr("Microfone ligado")) } else { ("mic-off", tr("Microfone desligado")) };
        self.level.say(icon, text);
    }

    // Brilho.

    fn set_light(self: &Rc<Self>, v: f64) {
        let Some(how) = self.light_how.borrow().clone() else { return };
        self.light_round.set(self.light_round.get().wrapping_add(1));
        let (mine, me) = (self.light_round.get(), self.clone());
        self.light_pending.set(power::panel_light().filter(|(p, _)| p == &how).map(|(_, now)| (now, v)));
        // Monitor externo demora a responder: manda só o último valor.
        let wait = if matches!(how, power::Light::Monitor { .. }) { 160 } else { 12 };
        glib::timeout_add_local_once(Duration::from_millis(wait), move || {
            if me.light_round.get() != mine || me.light_how.borrow().as_ref() != Some(&how) {
                return;
            }
            // Não manda um pedido antigo para um aparelho que saiu no meio.
            if matches!(how, power::Light::Panel { .. }) && !power::panel_light().is_some_and(|(p, _)| p == how) {
                me.light_pending.set(None);
                return;
            }
            glib::spawn_future_local(async move {
                if me.light_round.get() != mine {
                    return;
                }
                if let Err(e) = power::set_light(&how, v).await {
                    eprintln!("wind-shell: brilho: {e}");
                }
                if me.light_round.get() == mine {
                    me.light_pending.set(None);
                    if let Some((_, now)) = power::panel_light().filter(|(p, _)| p == &how) {
                        me.light.set(now);
                    }
                }
            });
        });
    }

    // Luz do teclado.

    fn show_glow(&self, g: &power::Glow, level: u32) {
        self.glow.quiet.set(true);
        self.glow.scale.set_range(0.0, g.max as f64);
        self.glow.scale.set_increments(g.step() as f64, g.step() as f64);
        self.glow.scale.set_value(level as f64);
        self.glow.quiet.set(false);
        self.glow.root.set_visible(true);
    }

    fn seen_glow(&self, g: &power::Glow, level: u32) {
        let key = g.memory_key();
        if *self.glow_id.borrow() != key {
            let last =
                key.as_ref().and_then(|k| crate::config::text("teclado e mouse", k)).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
            self.glow_lit.set(last.min(g.max));
            self.glow_id.replace(key.clone());
            self.glow_seen.set(None);
        }
        let old = self.glow_seen.replace(Some(level));
        if level > 0 {
            self.glow_lit.set(level);
        } else if let (Some(key), Some(last)) = (key, old.filter(|v| *v > 0)) {
            // Só a memória do botão de ligar (não o brilho atual): guarda ao desligar.
            // O valor atual é salvo e restaurado uma única vez pelo systemd-backlight.
            let value = last.to_string();
            if crate::config::text("teclado e mouse", &key).as_deref() != Some(value.as_str()) {
                crate::config::save("teclado e mouse", &key, &value);
            }
        }
    }

    fn set_glow(self: &Rc<Self>, level: u32) {
        let Some(g) = power::glow() else { return };
        if let Some(now) = g.now() {
            let same = *self.glow_id.borrow() == g.memory_key();
            self.seen_glow(&g, now);
            if !same {
                self.show_glow(&g, now);
                return;
            }
        }
        self.glow_round.set(self.glow_round.get().wrapping_add(1));
        let (mine, me) = (self.glow_round.get(), self.clone());
        // Arrastando a barra, só o último valor vai para o aparelho.
        glib::timeout_add_local_once(Duration::from_millis(12), move || {
            if me.glow_round.get() != mine || power::glow().as_ref() != Some(&g) {
                return;
            }
            glib::spawn_future_local(async move {
                if me.glow_round.get() != mine {
                    return;
                }
                if let Err(e) = g.set(level).await {
                    eprintln!("wind-shell: luz do teclado: {e}");
                }
                if me.glow_round.get() == mine {
                    if let Some(now) = g.now() {
                        me.seen_glow(&g, now);
                        me.show_glow(&g, now);
                    }
                }
            });
        });
    }

    /// Teclas de luz do teclado.
    pub fn turn_glow(self: &Rc<Self>, turn: power::Turn) {
        let me = self.clone();
        let pressed = std::time::Instant::now();
        // Dá tempo para o notebook que muda a luz sozinho.
        glib::timeout_add_local_once(Duration::from_millis(40), move || {
            let Some((g, now)) = power::glow().and_then(|g| Some((g.clone(), g.now()?))) else { return };
            let hardware = power::hardware_key_change(pressed, me.glow_hardware.get());
            if g.by_itself() && (hardware || me.glow_seen.get().is_some_and(|seen| seen != now)) {
                me.seen_glow(&g, now);
                me.show_glow(&g, now);
                return me.level.show("glow", now as f64 / g.max as f64);
            }
            me.seen_glow(&g, now);
            let next = g.turn(now, me.glow_lit.get(), turn);
            me.show_glow(&g, next);
            me.set_glow(next);
            me.level.show("glow", next as f64 / g.max as f64);
        });
    }

    /// Leva o teclado para a ilha, começando pela bandeja quando ela existe.
    pub fn focus(&self) {
        // Na barra de ponta a ponta, a ilha mora na janela da dock.
        let Some(window) = self.pill.root().and_downcast::<gtk::ApplicationWindow>() else { return };
        ui::focus_bar(&window, &self.pill);
    }

    /// Refaz a ilha para a aparência em uso.
    pub fn lay(&self) {
        let axis = ui::axis();
        self.pill.set_orientation(axis);
        self.line.set_orientation(axis);
        self.battery_group.set_orientation(axis);
        self.show_percent();
        self.line.set_spacing(ui::bar_px(13));
        // Os ícones ficam de um lado e a hora do outro.
        let (start, top) = if axis == gtk::Orientation::Vertical { (0, 4) } else { (22, 0) };
        self.time.set_margin_start(ui::bar_px(start));
        self.time.set_margin_top(ui::bar_px(top));
        let now = clock::time();
        self.time.set_label(&if axis == gtk::Orientation::Vertical { now.replace(':', "\n") } else { now });
    }

    /// Preferências que afetam a ilha sem precisar refazer toda a barra.
    pub fn preferences_changed(self: &Rc<Self>) {
        self.read_order();
        self.show_extras();
        self.show_percent();
    }

    fn show_percent(&self) {
        let show = crate::config::text("energia", "porcentagem_ilha").as_deref() == Some("true");
        if self.battery_text.get_visible() != show {
            self.battery_text.set_visible(show);
            if let Some(window) = self.pill.root().and_downcast::<gtk::ApplicationWindow>() {
                ui::fit_bar(&window);
            }
        }
    }

    /// As teclas de música do teclado.
    pub fn music(&self, method: &'static str) {
        self.media.press(method);
    }

    /// Teclas de brilho do teclado.
    pub fn step_light(self: &Rc<Self>, step: f64) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            // A luz interna é uma leitura barata do kernel; nunca usa um valor velho da barra aberta.
            if let Some((how, now)) = power::panel_light() {
                let base =
                    if me.light_how.borrow().as_ref() == Some(&how) { power::brightness_base(now, me.light_pending.get()) } else { now };
                *me.light_how.borrow_mut() = Some(how);
                let v = (base + step).clamp(0.0, 1.0);
                me.light.set(v);
                me.set_light(v);
                me.level.show("sun", v);
                return;
            }
            // O DDC é mais lento. Com o painel fechado, lê de novo.
            let known = matches!(*me.light_how.borrow(), Some(power::Light::Monitor { .. })) && me.light_round.get() != 0;
            if !known || !me.popup.is_open() {
                let Some((how, now)) = power::light().await else { return };
                *me.light_how.borrow_mut() = Some(how);
                me.light.set(now);
            }
            let v = (me.light.scale.value() + step).clamp(0.0, 1.0);
            me.light.set(v);
            me.set_light(v);
            me.level.show("sun", v);
        });
    }

    // Energia.

    async fn refresh_energy(self: &Rc<Self>, c: &gio::DBusConnection) {
        let mine = self.profile_round.get().wrapping_add(1);
        self.profile_round.set(mine);
        let profiles = power::profiles(c).await;
        if self.profile_round.get() != mine {
            return;
        }
        let Some(p) = profiles else {
            self.energy_mode.set(None);
            self.draw_energy_indicator();
            self.t_energy.works.set(false);
            self.leave("energy");
            return self.layout();
        };
        let detail = tf!("Modo atual: {}", power::profile_name(&p.active));
        self.energy_mode.set(power::indicator_mode(&p));
        self.draw_energy_indicator();
        self.t_energy.icon.set(power::profile_icon(&p.active));
        self.t_energy.set(p.active != "power-saver", &detail);
        self.layout();
        ui::clear(&self.p_energy.list);
        for id in &p.all {
            let detail = match id.as_str() {
                "performance" => tr("Para jogos e trabalho pesado"),
                "balanced" => tr("Ajusta conforme o uso"),
                "power-saver" => tr("Gasta menos, com desempenho menor"),
                _ => "",
            };
            let (me, id2) = (Rc::downgrade(self), id.clone());
            self.p_energy.row(power::profile_icon(id), power::profile_name(id), detail, *id == p.active, move |_| {
                let id = id2.clone();
                if let Some(me) = me.upgrade() {
                    me.spawn(move |me, c| async move {
                        let result = power::set_profile(&c, &id).await;
                        if result.is_ok() && id != "power-saver" {
                            crate::config::save("energia", "ultimo_modo", &id);
                        }
                        me.report(&me.t_energy, result);
                        me.refresh_energy(&c).await;
                    });
                }
            });
        }
    }

    // Bluetooth.

    async fn refresh_bt(self: &Rc<Self>, c: &gio::DBusConnection) {
        let round = self.bt_round.get().wrapping_add(1);
        self.bt_round.set(round);
        let s = bt::status(c).await;
        if self.bt_round.get() != round {
            return;
        }
        if s.adapter.is_none() {
            self.leave("bluetooth");
        }
        let linked: Vec<&str> = s.devices.iter().filter(|d| d.connected).map(|d| d.name.as_str()).collect();
        let detail = match linked.as_slice() {
            _ if !s.on => tr("Desligado"),
            [] => tr("Ligado"),
            [one] => one,
            _ => tr("Vários conectados"),
        };
        let names = linked.join(", ");
        self.t_bt.name(&names);
        self.t_bt.set(s.on, if names.is_empty() { detail } else { &names });
        ui::clear(&self.p_bt.list);
        let (known, near): (Vec<_>, Vec<_>) = s.devices.iter().filter(|_| s.on).partition(|d| d.paired);
        let searching = self.agent.borrow().is_some();
        if !known.is_empty() && !near.is_empty() {
            self.p_bt.group(tr("Seus aparelhos"));
        }
        for d in known {
            let detail = match (d.connected, d.battery) {
                (true, Some(b)) => tf!("Conectado, bateria em {}%", b),
                (true, None) => tr("Conectado").into(),
                _ => String::new(),
            };
            let (me, d2) = (Rc::downgrade(self), d.clone());
            let row = self.p_bt.row(d.icon(), &d.name, &detail, d.connected, move |_| {
                let d = d2.clone();
                if let Some(me) = me.upgrade() {
                    me.p_bt.say(&format!("{} {}…", if d.connected { tr("Desconectando") } else { tr("Conectando") }, d.name));
                    me.spawn(move |me, c| async move {
                        let r = bt::toggle_device(&c, &d).await;
                        me.p_bt.say(&r.err().map(|e| bt::explain(&e)).unwrap_or_default());
                        me.refresh_bt(&c).await;
                    });
                }
            });
            let (me, d, anchor) = (Rc::downgrade(self), d.clone(), row.downgrade());
            ui::on_right_click(&row, move || {
                let (me, d) = (me.clone(), d.clone());
                let forget = move || {
                    let (Some(me), d) = (me.upgrade(), d.clone()) else { return };
                    let adapter = me.bt.borrow().adapter.clone().unwrap_or_default();
                    me.spawn(move |me, c| async move {
                        me.p_bt.say(&bt::forget(&c, &adapter, &d).await.err().map(|e| bt::explain(&e)).unwrap_or_default());
                        me.refresh_bt(&c).await;
                    });
                };
                if let Some(a) = anchor.upgrade() {
                    ui::menu(&a, gtk::PositionType::Bottom, vec![(tr("Esquecer aparelho").into(), Box::new(forget))]);
                }
            });
        }
        if searching && s.on {
            self.p_bt.group(if near.is_empty() { tr("Procurando aparelhos por perto…") } else { tr("Por perto") });
        }
        for d in near.into_iter().filter(|_| searching).take(30) {
            let (me, d2) = (Rc::downgrade(self), d.clone());
            let row = self.p_bt.row(d.icon(), &d.name, "", false, move |_| {
                if let Some(me) = me.upgrade() {
                    me.pair(d2.clone());
                }
            });
            row.set_sensitive(self.pairing.borrow().is_none());
        }
        if !s.on {
            self.p_bt.say(tr("O Bluetooth está desligado."));
        } else if self.bt.borrow().adapter.is_some() && !self.bt.borrow().on {
            self.p_bt.say("");
        }
        let turned_on = s.on && !self.bt.borrow().on && self.agent.borrow().is_some();
        *self.bt.borrow_mut() = s;
        self.layout();
        let adapter = self.bt.borrow().adapter.clone();
        if turned_on && let Some(a) = adapter {
            bt::discover(c, &a, true).await;
        }
    }

    /// Com a página aberta, procura aparelhos novos e responde às perguntas do pareamento.
    fn open_bt(self: &Rc<Self>) {
        self.p_bt.say(if self.bt.borrow().on { "" } else { tr("O Bluetooth está desligado.") });
        self.spawn(|me, c| async move {
            let weak = Rc::downgrade(&me);
            let agent = bt::agent(&c, me.pairing.clone(), move |q, reply| {
                if let Some(me) = weak.upgrade() {
                    me.pair_question(q, reply);
                }
            })
            .await;
            if !me.popup.is_open() || me.page.get() != "bluetooth" {
                return;
            }
            *me.agent.borrow_mut() = agent;
            let adapter = me.bt.borrow().adapter.clone();
            if let Some(a) = adapter {
                bt::discover(&c, &a, true).await;
            }
            me.refresh_bt(&c).await;
        });
    }

    fn close_bt(self: &Rc<Self>) {
        self.p_bt.say("");
        self.end_question();
        if self.agent.borrow_mut().take().is_none() {
            return;
        }
        let adapter = self.bt.borrow().adapter.clone();
        self.spawn(|_, c| async move {
            if let Some(a) = adapter {
                bt::discover(&c, &a, false).await;
            }
        });
    }

    fn pair(self: &Rc<Self>, d: bt::Device) {
        if self.pairing.borrow().is_some() {
            return;
        }
        *self.pairing.borrow_mut() = Some(d.path.clone());
        self.p_bt.say(&tf!("Pareando com {}…", d.name));
        self.spawn(move |me, c| async move {
            let adapter = me.bt.borrow().adapter.clone().unwrap_or_default();
            // A procura atrapalha a conexão em alguns adaptadores.
            bt::discover(&c, &adapter, false).await;
            let r = bt::pair(&c, &d).await;
            *me.pairing.borrow_mut() = None;
            me.end_question();
            if me.agent.borrow().is_some() {
                bt::discover(&c, &adapter, true).await;
            }
            me.refresh_bt(&c).await;
            me.p_bt.say(&r.err().map(|e| bt::explain(&e)).unwrap_or_default());
        });
    }

    fn end_question(&self) {
        ui::clear(&self.p_bt.ask);
        self.p_bt.ask.set_visible(false);
    }

    fn pair_question(self: &Rc<Self>, q: bt::Question, reply: bt::Reply) {
        self.end_question();
        let ask = &self.p_bt.ask;
        let text = match &q {
            bt::Question::Over => return,
            bt::Question::Same(_) => tr("O aparelho mostra este mesmo código?"),
            bt::Question::Type(_) => tr("Digite este código no aparelho e aperte Enter nele."),
            bt::Question::Code { .. } => tr("Digite o código que aparece no aparelho ou no manual dele."),
        };
        self.p_bt.say("");
        let l = ui::label(text, "menu-text");
        l.set_wrap(true);
        l.set_max_width_chars(1);
        ask.append(&l);
        let reply = Rc::new(RefCell::new(Some(reply)));
        let me = Rc::downgrade(self);
        let answer = Rc::new(move |r: Option<String>| {
            let f = reply.borrow_mut().take();
            if let Some(f) = f {
                f(r);
            }
            if let Some(me) = me.upgrade() {
                me.end_question();
                me.p_bt.say(tr("Pareando…"));
            }
        });
        let mut yes = tr("Confirmar");
        let mut value: Rc<dyn Fn() -> Option<String>> = Rc::new(|| Some(String::new()));
        let mut focus: Option<gtk::Widget> = None;
        let type_there = matches!(q, bt::Question::Type(_));
        match q {
            bt::Question::Same(code) | bt::Question::Type(code) => {
                ask.append(&gtk::Label::builder().label(&code).css_classes(["pair-code"]).selectable(false).build());
                if type_there {
                    yes = "";
                }
            }
            bt::Question::Code { digits } => {
                let e = gtk::Entry::builder().css_classes(["password"]).max_length(16).build();
                if digits {
                    e.set_input_purpose(gtk::InputPurpose::Digits);
                }
                ask.append(&e);
                let (a, e2) = (answer.clone(), e.clone());
                e.connect_activate(move |_| a(Some(e2.text().to_string())));
                focus = Some(e.clone().upcast());
                value = Rc::new(move || Some(e.text().to_string()));
            }
            bt::Question::Over => {}
        }
        let buttons = gtk::Box::builder().spacing(px(10)).homogeneous(true).build();
        let no = gtk::Button::builder().label(tr("Cancelar")).css_classes(["pill-button"]).build();
        let (a, me) = (answer.clone(), Rc::downgrade(self));
        no.connect_clicked(move |_| {
            a(None);
            if let Some(me) = me.upgrade() {
                let d = me.pairing.borrow().clone().and_then(|p| me.bt.borrow().devices.iter().find(|d| d.path == p).cloned());
                me.spawn(move |_, c| async move {
                    if let Some(d) = d {
                        bt::cancel_pair(&c, &d);
                    }
                });
            }
        });
        buttons.append(&no);
        if !yes.is_empty() {
            let ok = gtk::Button::builder().label(yes).css_classes(["pill-button", "strong"]).build();
            ok.connect_clicked(move |_| answer(value()));
            buttons.append(&ok);
        }
        ask.append(&buttons);
        ask.set_visible(true);
        if let Some(f) = focus {
            f.grab_focus();
        }
    }

    // VPN.

    async fn refresh_vpn(self: &Rc<Self>, c: &gio::DBusConnection) {
        let round = self.vpn_round.get().wrapping_add(1);
        self.vpn_round.set(round);
        let all = vpn::all(c).await;
        if self.vpn_round.get() != round {
            return;
        }
        let on = all.iter().find(|v| v.state == vpn::State::On);
        let detail = match on.or_else(|| all.iter().find(|v| v.state == vpn::State::Turning)) {
            Some(v) if v.state == vpn::State::On => tf!("Conectado a {}", v.name),
            Some(v) => tf!("Conectando a {}", v.name),
            None => tr("Desligada").into(),
        };
        self.t_vpn.set(on.is_some(), &detail);
        let changed = *self.vpns.borrow() != all;
        *self.vpns.borrow_mut() = all;
        self.layout();
        if changed && self.page.get() == "vpn" {
            self.fill_vpn();
        }
    }

    /// Liga e mostra o que deu errado. Sem a senha certa, abre a janela que pergunta.
    async fn start_vpn(self: &Rc<Self>, c: &gio::DBusConnection, v: &Vpn) {
        match vpn::turn_on(c, v).await {
            Ok(()) => {}
            Err(vpn::Failed::Login) => {
                self.popup.close();
                vpn::open_login(v);
            }
            Err(vpn::Failed::Other(e)) => {
                self.p_vpn.say(&e);
                self.note.set_label(&e);
                self.note.set_visible(true);
            }
        }
    }

    fn fill_vpn(self: &Rc<Self>) {
        ui::clear(&self.p_vpn.list);
        self.p_vpn.say("");
        for v in self.vpns.borrow().iter() {
            let detail = match v.state {
                vpn::State::On => tr("Conectado"),
                vpn::State::Turning => tr("Conectando…"),
                vpn::State::Off => tr("Desligada"),
            };
            let (me, one) = (Rc::downgrade(self), v.clone());
            let b = self.p_vpn.row("shield", &v.name, detail, v.state == vpn::State::On, move |_| {
                let (Some(me), v) = (me.upgrade(), one.clone()) else { return };
                me.p_vpn.say(&format!(
                    "{} {}…",
                    if v.state == vpn::State::Off { tr("Conectando a") } else { tr("Desconectando de") },
                    v.name
                ));
                me.spawn(move |me, c| async move {
                    if v.state == vpn::State::Off {
                        me.start_vpn(&c, &v).await;
                    } else {
                        me.report(&me.t_vpn, vpn::turn_off(&c, &v).await);
                        me.p_vpn.say("");
                    }
                    me.refresh_vpn(&c).await;
                });
            });
            let (me, v, anchor) = (Rc::downgrade(self), v.clone(), b.downgrade());
            ui::on_right_click(&b, move || {
                let Some(a) = anchor.upgrade() else { return };
                let mut entries: Vec<ui::Entry> = Vec::new();
                if v.login {
                    let (me, v) = (me.clone(), v.clone());
                    let ask = move || {
                        me.upgrade().inspect(|me| me.popup.close());
                        vpn::open_login(&v);
                    };
                    entries.push((tr("Mudar o usuário e a senha").into(), Box::new(ask)));
                }
                let (me, v) = (me.clone(), v.clone());
                let remove = move || {
                    let (Some(me), v) = (me.upgrade(), v.clone()) else { return };
                    me.spawn(move |me, c| async move {
                        me.report(&me.t_vpn, vpn::remove(&c, &v).await);
                        me.refresh_vpn(&c).await;
                    });
                };
                entries.push((tr("Remover esta VPN").into(), Box::new(remove)));
                ui::menu(&a, gtk::PositionType::Bottom, entries);
            });
        }
        let me = Rc::downgrade(self);
        self.p_vpn.row("plus", tr("Adicionar de um arquivo"), tr("WireGuard ou OpenVPN"), false, move |_| {
            me.upgrade().inspect(|me| me.popup.close());
            vpn::open_add();
        });
    }

    // Wi-Fi.

    fn open_wifi(self: &Rc<Self>) {
        let round = self.wifi_round.get().wrapping_add(1);
        self.wifi_round.set(round);
        self.p_wifi.list.remove_css_class("typing");
        self.wifi_error.borrow_mut().clear();
        ui::clear(&self.p_wifi.list);
        self.p_wifi.say(tr("Procurando redes…"));
        self.spawn(move |me, c| async move {
            me.fill_wifi(&c).await;
            if me.wifi_round.get() != round || !me.popup.is_open() || me.page.get() != "wifi" {
                return;
            }
            net::scan(&c).await;
            // As redes novas chegam aos poucos depois do pedido de busca.
            for _ in 0..3 {
                glib::timeout_future(Duration::from_secs(2)).await;
                let typing = me.p_wifi.list.has_css_class("typing");
                if me.wifi_round.get() != round || !me.popup.is_open() || typing || me.page.get() != "wifi" {
                    return;
                }
                me.fill_wifi(&c).await;
            }
        });
    }

    async fn fill_wifi(self: &Rc<Self>, c: &gio::DBusConnection) {
        let round = self.wifi_round.get();
        let all = net::networks(c).await;
        if self.wifi_round.get() != round || !self.popup.is_open() || self.page.get() != "wifi" || self.p_wifi.list.has_css_class("typing")
        {
            return;
        }
        ui::clear(&self.p_wifi.list);
        for n in &all {
            let detail = match (n.active, n.security) {
                (true, _) => tr("Conectado"),
                (_, net::Security::Enterprise) => tr("Rede corporativa ou antiga: ainda não aceita aqui"),
                _ if n.is_saved() => tr("Salva"),
                (_, net::Security::Open) => tr("Aberta, sem senha"),
                _ => "",
            };
            let (me, n2) = (Rc::downgrade(self), n.clone());
            let secure = n.security != net::Security::Open && !n.active && !n.is_saved();
            let detail = if secure && detail.is_empty() { tr("Com senha") } else { detail };
            let icon = n.icon();
            let b = self.p_wifi.row(icon, &n.ssid, detail, n.active, move |b| {
                if let Some(me) = me.upgrade() {
                    me.pick_network(b, &n2);
                }
            });
            if n.is_saved() {
                let (me, n, anchor) = (Rc::downgrade(self), n.clone(), b.downgrade());
                ui::on_right_click(&b, move || {
                    let (me, n) = (me.clone(), n.clone());
                    let forget = move || {
                        let (Some(me), n) = (me.upgrade(), n.clone()) else { return };
                        me.spawn(move |me, c| async move {
                            let r = net::forget(&c, &n).await;
                            me.fill_wifi(&c).await;
                            if let Err(e) = r {
                                me.p_wifi.say(&tf!("Não deu certo: {}", bus::explain(&e)));
                            }
                        });
                    };
                    if let Some(a) = anchor.upgrade() {
                        ui::menu(&a, gtk::PositionType::Bottom, vec![(tr("Esquecer rede").into(), Box::new(forget))]);
                    }
                });
            }
            b.set_sensitive(n.active || n.is_saved() || n.security != net::Security::Enterprise);
        }
        // Com uma VPN salva, ela tem o seu próprio botão no painel.
        if self.vpns.borrow().is_empty() {
            let me = Rc::downgrade(self);
            self.p_wifi.row("shield", "VPN", tr("Adicionar de um arquivo"), false, move |_| {
                if let Some(me) = me.upgrade() {
                    me.fill_vpn();
                    me.show_page("vpn");
                }
            });
        }
        let error = self.wifi_error.borrow().clone();
        self.p_wifi.say(if !self.net.borrow().wifi_on {
            tr("O Wi-Fi está desligado.")
        } else if all.is_empty() {
            tr("Nenhuma rede por perto.")
        } else {
            &error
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
        let field = gtk::PasswordEntry::builder()
            .placeholder_text(tr("Senha da rede e Enter"))
            .show_peek_icon(true)
            .css_classes(["password"])
            .build();
        let (me, n) = (Rc::downgrade(self), n.clone());
        field.connect_activate(move |f| {
            let Some(me) = me.upgrade() else { return };
            let pw = f.text().to_string();
            // Redes comuns pedem de 8 a 63 letras; as mais novas (WPA3) aceitam qualquer tamanho.
            if pw.is_empty() || (pw.len() < 8 && n.security == net::Security::Personal) {
                return me.p_wifi.say(tr("A senha tem pelo menos 8 caracteres."));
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
        self.wifi_error.borrow_mut().clear();
        self.p_wifi.say(&format!("{} {}…", if n.active { tr("Desconectando de") } else { tr("Conectando a") }, n.ssid));
        self.spawn(move |me, c| async move {
            let r = if n.active {
                net::disconnect(&c, &n).await.map_err(|e| tf!("Não deu certo: {}", bus::explain(&e)))
            } else {
                net::connect(&c, &n, password.as_deref()).await
            };
            if !me.popup.is_open() {
                return;
            }
            *me.wifi_error.borrow_mut() = r.err().unwrap_or_default();
            me.fill_wifi(&c).await;
        });
    }
}

#[cfg(test)]
mod panel_order_tests {
    use super::*;

    #[test]
    fn order_is_backward_compatible_and_ignores_unknown_or_duplicate_keys() {
        let own = |n: u32| Own { group: format!("atalho {n}"), keys: keys::NONE.into(), run: keys::Run::Command("true".into()), name: None, icon: None, quick: false };
        let own = [own(1), own(4)];
        assert_eq!(panel_order(None, &own), (0..7).collect::<Vec<_>>());
        assert!(panel_order(Some(Vec::new()), &own).is_empty());
        let saved = ["captura", "internet", "unknown", "captura", "atalho 4", "gamemode", "atalho 9"].map(String::from).to_vec();
        assert_eq!(panel_order(Some(saved), &own), [6, 0, OWN + 1, 10]);
    }
}
