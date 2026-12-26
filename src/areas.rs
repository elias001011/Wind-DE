//! Tela de áreas de trabalho: as áreas em cima, as janelas da área em uso no meio e a pesquisa embaixo.
//!
//! O compositor não diz em que área cada janela está. A Wind descobre pelo que ele diz: a janela em uso
//! está sempre na área em uso. As que ela ainda não viu em uso aparecem na área atual.

use crate::config::Config;
use crate::dock::Dock;
use crate::i18n::tr;
use crate::icon::Icon;
use crate::ui::{self, Popup, px};
use crate::{shots, wl};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// Espera o compositor terminar de contar uma mudança, que chega em pedaços.
const SETTLE: Duration = Duration::from_millis(60);
/// Quanto a tela espera pelas imagens antes de abrir sem elas.
const READY: Duration = Duration::from_millis(300);
/// Miniatura de cada área.
const AREA: (i32, i32) = (208, 117);
/// Espaço embaixo de cada janela, para o ícone e o nome.
const CAPTION: i32 = 60;
const GAP: i32 = 56;

/// Em que área cada janela está.
#[derive(Default)]
pub struct Places {
    areas: RefCell<Vec<wl::Area>>,
    homes: RefCell<HashMap<u32, u32>>,
    round: Cell<u32>,
}

impl Places {
    pub fn set_areas(&self, areas: Vec<wl::Area>) {
        *self.areas.borrow_mut() = areas;
    }

    /// Janela que acabou de abrir: nasce na área em uso.
    pub fn born(&self, window: u32) {
        if !self.homes.borrow().contains_key(&window) {
            self.learn(Some(window));
        }
    }

    pub fn forget(&self, window: u32) {
        self.homes.borrow_mut().remove(&window);
    }

    /// Chama `f` quando as mudanças em andamento acabarem.
    pub fn settle(self: &Rc<Self>, f: impl FnOnce() + 'static) {
        self.round.set(self.round.get() + 1);
        let (me, mine) = (self.clone(), self.round.get());
        glib::timeout_add_local_once(SETTLE, move || {
            if me.round.get() == mine {
                f();
            }
        });
    }

    /// `active` é a janela em uso.
    pub fn learn(&self, active: Option<u32>) {
        let now = self.areas.borrow().iter().find(|a| a.active).map(|a| a.id);
        if let (Some(w), Some(a)) = (active, now) {
            self.homes.borrow_mut().insert(w, a);
        }
    }

    /// A janela está na área em uso?
    pub fn here(&self, window: u32) -> bool {
        self.areas.borrow().iter().position(|a| a.active).unwrap_or(0) == self.of(window)
    }

    /// Posição da área da janela na lista.
    fn of(&self, window: u32) -> usize {
        let areas = self.areas.borrow();
        let home = self.homes.borrow().get(&window).and_then(|h| areas.iter().position(|a| a.id == *h));
        home.or_else(|| areas.iter().position(|a| a.active)).unwrap_or(0)
    }
}

/// Imagem de uma janela e o tamanho que ela tem de verdade.
type Shot = (gdk::Texture, (i32, i32));

/// As imagens das janelas abertas, enquanto uma tela que as mostra estiver aberta.
pub struct Pictures {
    dock: Rc<Dock>,
    shots: RefCell<HashMap<u32, Shot>>,
}

impl Pictures {
    pub fn new(dock: Rc<Dock>) -> Self {
        Pictures { dock, shots: RefCell::default() }
    }

    /// Solta as imagens.
    pub fn clear(&self) {
        self.shots.borrow_mut().clear();
    }

    pub fn has(&self, id: u32) -> bool {
        self.shots.borrow().contains_key(&id)
    }

    /// Descobre de qual janela é a imagem: mesmo aplicativo e título, ou só o mesmo aplicativo.
    pub fn keep(&self, s: shots::Shot) {
        let mut shots = self.shots.borrow_mut();
        let all = self.dock.all_windows();
        let free = |w: &&(u32, String, wl::Window)| !shots.contains_key(&w.0) && w.2.app_id == s.app_id;
        let found = all.iter().filter(free).find(|w| w.2.title == s.title).or_else(|| all.iter().find(free)).map(|w| w.0);
        if let Some(id) = found {
            shots.insert(id, (s.picture, s.size));
        }
    }

    pub fn size_of(&self, id: u32) -> (i32, i32) {
        self.shots.borrow().get(&id).map_or((720, 450), |s| s.1)
    }

    /// Imagem da janela ou, sem ela, o ícone do aplicativo sobre um fundo liso.
    pub fn show(&self, id: u32, key: &str, (w, h): (i32, i32), class: &str) -> gtk::Widget {
        match self.shots.borrow().get(&id) {
            Some((t, _)) => {
                // A imagem vai por cima de uma caixa do tamanho certo, porque sozinha ela pediria o tamanho dela.
                let p = gtk::Picture::builder().paintable(t).content_fit(gtk::ContentFit::Fill).build();
                let o = gtk::Overlay::builder().child(&gtk::Box::new(gtk::Orientation::Vertical, 0)).css_classes([class]).build();
                o.add_overlay(&p);
                o.set_overflow(gtk::Overflow::Hidden);
                o.set_size_request(w, h);
                o.upcast()
            }
            None => {
                let b = gtk::CenterBox::builder().css_classes([class, "area-plain"]).build();
                b.set_size_request(w, h);
                b.set_center_widget(Some(&ui::app_image(Some(&self.icon(key)), (h * 4 / 10).clamp(8, px(96)))));
                b.upcast()
            }
        }
    }

    pub fn icon(&self, key: &str) -> gio::Icon {
        crate::apps::find(key).and_then(|i| i.icon()).unwrap_or_else(|| crate::apps::icon_for_unknown(key))
    }
}

pub struct Areas {
    pub popup: Popup,
    config: Config,
    dock: Rc<Dock>,
    back: gtk::Picture,
    strip: gtk::Box,
    middle: gtk::Box,
    pictures: Pictures,
    /// Papel de parede pequeno, das miniaturas.
    small: RefCell<Option<gdk::Texture>>,
    /// A janela com o foco, para ele voltar a ela quando a tela é refeita.
    focus: Cell<Option<u32>>,
    opening: Cell<bool>,
    search: Box<dyn Fn(&str)>,
}

impl Areas {
    /// `search` abre o menu iniciar já pesquisando o que foi digitado.
    pub fn new(app: &gtk::Application, config: Config, dock: Rc<Dock>, search: impl Fn(&str) + 'static) -> Rc<Self> {
        let popup = Popup::new(app, "wind-areas", ui::Spot::Screen);
        let back = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_target(false).build();
        let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let strip = gtk::Box::builder().spacing(px(18)).halign(gtk::Align::Center).margin_top(px(40)).build();
        let middle = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .vexpand(true)
            .build();
        let inner = gtk::Box::builder().spacing(px(14)).build();
        inner.append(&Icon::new("search", px(20)));
        inner.append(&ui::label(tr("Pesquisar"), "dim"));
        let pill = gtk::Button::builder().child(&inner).css_classes(["area-search"]).halign(gtk::Align::Center).build();
        pill.set_width_request(px(460));
        column.append(&strip);
        column.append(&middle);
        column.append(&pill);
        let over = gtk::Overlay::builder().child(&back).hexpand(true).vexpand(true).build();
        over.add_overlay(&column);
        popup.panel.append(&over);

        let me = Rc::new(Areas {
            popup,
            config,
            pictures: Pictures::new(dock.clone()),
            dock,
            back,
            strip,
            middle,
            small: RefCell::default(),
            focus: Cell::new(None),
            opening: Cell::new(false),
            search: Box::new(search),
        });
        let weak = Rc::downgrade(&me);
        pill.connect_clicked(move |_| {
            if let Some(me) = weak.upgrade() {
                (me.search)("");
            }
        });
        // Clicar no fundo volta para onde estava.
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(&me);
        click.connect_released(move |_, _, _, _| {
            if let Some(me) = weak.upgrade() {
                me.popup.close();
            }
        });
        column.add_controller(click);

        // Digitar já pesquisa.
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(&me);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(me) = weak.upgrade() else { return glib::Propagation::Proceed };
            let shortcut = mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK);
            match key.to_unicode() {
                Some(c) if !shortcut && !c.is_control() && c != ' ' => {
                    (me.search)(&c.to_string());
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        me.popup.window.add_controller(keys);

        let weak = Rc::downgrade(&me);
        me.popup.on_change(move |open| {
            // Fechou: solta as imagens.
            if let (false, Some(me)) = (open, weak.upgrade()) {
                me.back.set_paintable(gdk::Paintable::NONE);
                ui::clear(&me.strip);
                ui::clear(&me.middle);
                me.pictures.clear();
                me.small.take();
                me.focus.set(None);
            }
        });
        let weak = Rc::downgrade(&me);
        me.dock.on_windows(move || {
            if let Some(me) = weak.upgrade()
                && me.popup.is_open()
            {
                me.fill();
            }
        });
        me
    }

    pub fn toggle(self: &Rc<Self>) {
        if self.popup.is_open() {
            self.popup.close();
        } else if !self.opening.replace(true) {
            let me = self.clone();
            glib::spawn_future_local(async move { me.open().await });
        }
    }

    /// Junta as imagens primeiro, para a tela já abrir pronta.
    async fn open(self: Rc<Self>) {
        let k = gdk::Display::default().and_then(|d| d.monitors().item(0)).and_downcast::<gdk::Monitor>().map_or(1.0, |m| m.scale());
        let size = ui::screen().unwrap_or((1920, 1080));
        let real = |n: i32| (n as f64 * k).ceil() as i32;
        let most = real(size.0 * 6 / 10);
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || shots::take(most, tx));
        let path = self.config.get().look.wallpaper.clone();
        let (w, h) = (real(size.0), real(size.1));
        let (sw, sh) = (real(px(AREA.0)), real(px(AREA.1)));
        let picture = gio::spawn_blocking(move || {
            wl::backdrop(&path, (w, h), 0.55, (sw, sh))
                .or_else(|_| wl::backdrop(&crate::config::default_wallpaper(), (w, h), 0.55, (sw, sh)))
                .ok()
        });

        let me = self.clone();
        let collect = glib::spawn_future_local(async move {
            if let Ok(Some((back, small))) = picture.await {
                me.back.set_paintable(Some(&back));
                *me.small.borrow_mut() = Some(small);
            }
            while let Ok(s) = rx.recv().await {
                me.pictures.keep(s);
            }
            // Demorou e a tela já abriu: completa o que faltava.
            if me.popup.is_open() {
                me.fill();
            }
        });
        let _ = glib::future_with_timeout(READY, collect).await;
        self.opening.set(false);
        self.focus.set(self.dock.active());
        self.fill();
        self.popup.open();
        // No monitor em que abriu a medida pode ser outra.
        let me = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(50), move || {
            if me.popup.is_open() && (me.popup.window.width(), me.popup.window.height()) != size {
                me.fill();
            }
        });
    }

    fn fill(self: &Rc<Self>) {
        let (w, h) = match (self.popup.window.width(), self.popup.window.height()) {
            (w, h) if self.popup.is_open() && w > 1 && h > 1 => (w, h),
            _ => ui::screen().unwrap_or((1920, 1080)),
        };
        let places = &self.dock.places;
        let areas = places.areas.borrow().clone();
        let all = self.dock.all_windows();
        let now = areas.iter().position(|a| a.active).unwrap_or(0);

        ui::clear(&self.strip);
        self.strip.set_visible(areas.len() > 1);
        if areas.len() > 1 {
            // Com muitas áreas as miniaturas encolhem para caber.
            let most = (w - px(80)) / areas.len() as i32 - px(18);
            for (i, a) in areas.iter().enumerate() {
                let own: Vec<_> = all.iter().filter(|w| places.of(w.0) == i).collect();
                self.strip.append(&self.area(a, &own, px(AREA.0).min(most)));
            }
        }

        ui::clear(&self.middle);
        let bar = ui::look();
        let foot = if bar.side == crate::config::Side::Bottom { px(bar.size) + px(60) } else { px(60) };
        if let Some(pill) = self.middle.next_sibling() {
            pill.set_margin_bottom(foot);
        }
        let used = px(50) + foot + if areas.len() > 1 { px(40 + AREA.1) } else { 0 };
        let mine: Vec<_> = all.iter().filter(|w| places.of(w.0) == now).collect();
        if mine.is_empty() {
            self.middle.append(&ui::label(tr("Nenhuma janela aberta aqui"), "area-empty"));
            self.strip.child_focus(gtk::DirectionType::TabForward);
            return;
        }
        let sizes: Vec<_> = mine.iter().map(|w| self.pictures.size_of(w.0)).collect();
        let (cols, fit) = arrange(&sizes, w - 2 * px(120), h - used - 2 * px(40), px(GAP), px(CAPTION));
        self.middle.set_spacing(px(GAP) / 2);
        let mut focus = None;
        for (line, sizes) in mine.chunks(cols).zip(fit.chunks(cols)) {
            let row = gtk::Box::builder().spacing(px(GAP)).halign(gtk::Align::Center).build();
            for ((id, key, win), size) in line.iter().map(|w| (w.0, &w.1, &w.2)).zip(sizes) {
                let (card, button) = self.card(id, key, win, *size);
                row.append(&card);
                if focus.is_none() || self.focus.get() == Some(id) {
                    focus = Some(button);
                }
            }
            self.middle.append(&row);
        }
        if let Some(b) = focus {
            b.grab_focus();
        }
    }

    /// Miniatura de uma área, com as janelas dela.
    fn area(self: &Rc<Self>, a: &wl::Area, windows: &[&(u32, String, wl::Window)], width: i32) -> gtk::Button {
        let height = width * AREA.1 / AREA.0;
        let desk = gtk::Overlay::builder().overflow(gtk::Overflow::Hidden).css_classes(["area-desk"]).build();
        desk.set_size_request(width, height);
        let paper = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).build();
        paper.set_paintable(self.small.borrow().as_ref());
        desk.set_child(Some(&paper));
        let sizes: Vec<_> = windows.iter().map(|w| self.pictures.size_of(w.0)).collect();
        if !sizes.is_empty() {
            let grid = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(6)).build();
            grid.set_halign(gtk::Align::Center);
            grid.set_valign(gtk::Align::Center);
            let (cols, fit) = arrange(&sizes, width * 8 / 10, height * 7 / 10, px(6), 0);
            for (line, sizes) in windows.chunks(cols).zip(fit.chunks(cols)) {
                let row = gtk::Box::builder().spacing(px(6)).halign(gtk::Align::Center).build();
                line.iter().zip(sizes).for_each(|(w, size)| row.append(&self.pictures.show(w.0, &w.1, *size, "area-mini")));
                grid.append(&row);
            }
            desk.add_overlay(&grid);
        }
        let b = gtk::Button::builder().child(&desk).css_classes(["area"]).tooltip_text(&a.name).valign(gtk::Align::Start).build();
        if a.active {
            b.add_css_class("active");
        }
        let count = match windows.len() {
            0 => "vazia".into(),
            1 => tr("1 janela").into(),
            n => tf!("{} janelas", n),
        };
        b.update_property(&[gtk::accessible::Property::Label(&format!("{}, {count}", a.name))]);
        let (area, weak) = (a.clone(), Rc::downgrade(self));
        b.connect_clicked(move |_| match weak.upgrade() {
            // A área em que já se está: volta para ela.
            Some(me) if area.active => me.popup.close(),
            Some(me) => {
                me.focus.set(None);
                area.activate();
            }
            None => {}
        });
        b
    }

    fn card(self: &Rc<Self>, id: u32, key: &str, win: &wl::Window, (w, h): (i32, i32)) -> (gtk::Overlay, gtk::Button) {
        let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        column.append(&self.pictures.show(id, key, (w, h), "area-shot"));
        let name = if win.title.is_empty() { key } else { &win.title };
        let title = ui::label(name, "area-title");
        title.set_halign(gtk::Align::Center);
        title.set_max_width_chars(1);
        title.set_hexpand(true);
        title.set_margin_top(px(28));
        title.set_xalign(0.5);
        title.set_halign(gtk::Align::Fill);
        column.append(&title);
        let inner = gtk::Overlay::builder().child(&column).build();
        if self.pictures.has(id) {
            let icon = ui::app_image(Some(&self.pictures.icon(key)), px(48));
            icon.set_halign(gtk::Align::Center);
            icon.set_valign(gtk::Align::Start);
            icon.set_margin_top(h - px(24));
            inner.add_overlay(&icon);
        }
        let button = gtk::Button::builder().child(&inner).css_classes(["area-window"]).valign(gtk::Align::Start).build();
        button.update_property(&[gtk::accessible::Property::Label(name)]);
        let (window, weak) = (win.clone(), Rc::downgrade(self));
        button.connect_clicked(move |_| {
            window.activate();
            if let Some(me) = weak.upgrade() {
                me.popup.close();
            }
        });
        let weak = Rc::downgrade(self);
        button.connect_has_focus_notify(move |b| {
            if let (true, Some(me)) = (b.has_focus(), weak.upgrade()) {
                me.focus.set(Some(id));
            }
        });
        let keys = gtk::EventControllerKey::new();
        let window = win.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Delete {
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        button.add_controller(keys);

        let card = gtk::Overlay::builder().child(&button).css_classes(["area-card"]).valign(gtk::Align::Center).build();
        let close = ui::icon_button("close", px(16), tr("Fechar"), "area-close");
        close.set_halign(gtk::Align::End);
        close.set_valign(gtk::Align::Start);
        close.set_focusable(false);
        let window = win.clone();
        close.connect_clicked(move |_| window.close());
        card.add_overlay(&close);
        (card, button)
    }
}

/// Escolhe quantas colunas deixam as janelas maiores no espaço dado. Devolve o tamanho de cada uma.
/// Nenhuma aparece maior do que é.
pub fn arrange(sizes: &[(i32, i32)], w: i32, h: i32, gap: i32, caption: i32) -> (usize, Vec<(i32, i32)>) {
    let mut best = (1, Vec::new(), -1.0);
    for cols in 1..=sizes.len().max(1) {
        let rows = sizes.len().div_ceil(cols) as i32;
        let cell_w = ((w - gap * (cols as i32 - 1)) / cols as i32).max(8) as f64;
        // As linhas ficam separadas por meio espaço, porque já têm a legenda entre elas.
        let cell_h = ((h - gap / 2 * (rows - 1)) / rows.max(1) - caption).max(8) as f64;
        let mut area = 0.0;
        let fit: Vec<_> = sizes
            .iter()
            .map(|(sw, sh)| {
                let (sw, sh) = ((*sw).max(1) as f64, (*sh).max(1) as f64);
                let k = (cell_w / sw).min(cell_h / sh).min(1.0);
                area += sw * k * sh * k;
                (((sw * k) as i32).max(4), ((sh * k) as i32).max(4))
            })
            .collect();
        if area > best.2 {
            best = (cols, fit, area);
        }
    }
    (best.0, best.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn janelas_cabem_no_espaco() {
        for n in 1..=14usize {
            let sizes: Vec<_> = (0..n).map(|i| if i % 3 == 0 { (1920, 1000) } else { (700, 500) }).collect();
            let (cols, fit) = arrange(&sizes, 1680, 640, 56, 60);
            assert_eq!(fit.len(), n);
            for line in fit.chunks(cols) {
                assert!(line.iter().map(|s| s.0).sum::<i32>() + 56 * (line.len() as i32 - 1) <= 1680, "{n}");
            }
            let rows: Vec<_> = fit.chunks(cols).map(|l| l.iter().map(|s| s.1).max().unwrap() + 60).collect();
            assert!(rows.iter().sum::<i32>() + 28 * (rows.len() as i32 - 1) <= 640, "{n} {rows:?}");
        }
    }

    #[test]
    fn janela_pequena_nao_cresce() {
        assert_eq!(arrange(&[(300, 200)], 1680, 640, 56, 60).1, [(300, 200)]);
        // Num espaço alto, uma embaixo da outra ficam maiores.
        assert_eq!(arrange(&[(1000, 500), (1000, 500)], 1000, 1200, 56, 60).0, 1);
    }
}
