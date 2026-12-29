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

/// As áreas que existem e em qual cada janela está.
///
/// O compositor tem sempre o mesmo número de áreas, e a Wind mostra só as que estão em uso, como no COSMIC: começa com
/// uma, há sempre uma vazia no fim quando a última tem janelas, e uma vazia some quando a pessoa sai dela. Assim uma
/// área nasce e some sem o compositor ler a configuração de novo, e nenhuma janela troca de lugar.
#[derive(Default)]
pub struct Places {
    /// Todas as do compositor.
    areas: RefCell<Vec<wl::Area>>,
    /// As que existem para a pessoa, na ordem em que aparecem.
    order: RefCell<Vec<u32>>,
    homes: RefCell<HashMap<u32, u32>>,
    round: Cell<u32>,
    /// A janela que acabou de ser levada para outra área. O compositor ainda pode dizer por um tempo que ela está em
    /// uso, e isso não quer dizer que ela esteja aqui.
    sent: Cell<Option<u32>>,
    /// A área para onde se está indo, com o número da troca. Durante o caminho o compositor mostra outra, vazia.
    going: Cell<Option<(u32, u32)>>,
    /// Chamada quando a pessoa passa a ver outra área, com a posição dela e quantas existem.
    on_change: RefCell<Option<Box<dyn Fn(usize, usize)>>>,
    /// O que valia antes de a interface ser reiniciada, até as janelas aparecerem de novo.
    past: RefCell<Option<Past>>,
}

/// Quais áreas existem: `order` é como estava, `all` são todas as do compositor e `busy` as que têm janela.
fn existing(order: &[u32], all: &[u32], busy: impl Fn(u32) -> bool, active: Option<u32>) -> Vec<u32> {
    let known = order.iter().filter(|a| all.contains(a));
    let new = all.iter().filter(|a| !order.contains(a));
    let mut out: Vec<u32> = known.chain(new).copied().filter(|a| busy(*a) || active == Some(*a)).collect();
    // A vazia do fim. A que já estava lá continua sendo ela.
    if out.last().is_none_or(|last| busy(*last)) {
        let spare = order.iter().rev().chain(all).copied().find(|a| all.contains(a) && !out.contains(a));
        out.extend(spare);
    }
    out
}

/// As áreas guardadas para quando a interface reinicia, pela posição de cada uma no compositor.
#[derive(Default, PartialEq, Debug)]
struct Past {
    order: Vec<usize>,
    /// Área, aplicativo e título de cada janela.
    windows: Vec<(usize, String, String)>,
}

impl Past {
    fn write(&self) -> String {
        let order: Vec<_> = self.order.iter().map(usize::to_string).collect();
        let clean = |t: &str| t.replace(['\t', '\n'], " ");
        let lines = self.windows.iter().map(|(a, app, title)| format!("{a}\t{}\t{}\n", clean(app), clean(title)));
        format!("{}\n{}", order.join(" "), lines.collect::<String>())
    }

    fn read(text: &str) -> Self {
        let mut lines = text.lines();
        let order = lines.next().unwrap_or_default().split(' ').filter_map(|n| n.parse().ok()).collect();
        let window = |l: &str| {
            let mut p = l.splitn(3, '\t');
            Some((p.next()?.parse().ok()?, p.next()?.to_string(), p.next()?.to_string()))
        };
        Past { order, windows: lines.filter_map(window).collect() }
    }

    /// Fica na pasta da sessão, que some quando ela acaba.
    fn file() -> std::path::PathBuf {
        glib::user_runtime_dir().join("wind-areas")
    }
}

impl Places {
    pub fn set_areas(&self, areas: Vec<wl::Area>) {
        if self.areas.borrow().is_empty() {
            let past = std::fs::read_to_string(Past::file()).map(|t| Past::read(&t)).unwrap_or_default();
            *self.order.borrow_mut() = past.order.iter().filter_map(|i| areas.get(*i)).map(|a| a.id).collect();
            *self.past.borrow_mut() = Some(past);
        }
        let before = self.now();
        *self.areas.borrow_mut() = areas;
        self.changed(before);
    }

    fn changed(&self, before: Option<u32>) {
        if self.now() == before {
            return;
        }
        self.sent.set(None);
        // A primeira notícia não é uma troca.
        if before.is_some()
            && let Some(f) = self.on_change.borrow().as_ref()
        {
            let shown = self.shown();
            let at = shown.iter().position(|a| a.active);
            f(at.map_or(shown.len() + 1, |i| i + 1), shown.len().max(1));
        }
    }

    pub fn on_change(&self, f: impl Fn(usize, usize) + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(f));
    }

    /// Começa a ir para uma área: a interface já conta como se estivesse nela. Responde o número da troca.
    fn leave_for(&self, area: u32) -> u32 {
        thread_local!(static COUNT: Cell<u32> = const { Cell::new(0) });
        let before = self.now();
        let n = COUNT.get() + 1;
        COUNT.set(n);
        self.going.set(Some((area, n)));
        self.changed(before);
        n
    }

    /// Chegou, se outra troca não começou no meio.
    fn arrived(&self, n: u32) {
        if self.going.get().is_some_and(|g| g.1 == n) {
            self.going.set(None);
        }
    }

    /// Um número que muda quando mudam as janelas de uma área, ou `None` se ela está vazia.
    fn mark(&self, area: u32, windows: &[(u32, String, wl::Window)]) -> Option<u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let homes = self.homes.borrow();
        let mut all: Vec<_> = windows.iter().filter(|w| homes.get(&w.0) == Some(&area) && !w.2.minimized).collect();
        all.sort_by_key(|w| w.0);
        let mut h = DefaultHasher::new();
        all.iter().for_each(|(id, _, w)| (id, w.maximized, w.fullscreen, &w.output).hash(&mut h));
        (!all.is_empty()).then(|| h.finish())
    }

    /// Uma área sem janelas que não é nenhuma destas.
    fn empty(&self, not: [u32; 2]) -> Option<wl::Area> {
        let homes = self.homes.borrow();
        self.areas.borrow().iter().rev().find(|a| !not.contains(&a.id) && !homes.values().any(|h| *h == a.id)).cloned()
    }

    /// Janela que acabou de abrir: nasce na área em uso. As que já estavam abertas antes da interface esperam o `tidy`.
    pub fn born(&self, window: u32) {
        if self.past.borrow().is_none() && !self.areas.borrow().is_empty() && !self.homes.borrow().contains_key(&window) {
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

    fn now(&self) -> Option<u32> {
        if let Some((area, _)) = self.going.get() {
            return Some(area);
        }
        self.areas.borrow().iter().find(|a| a.active).map(|a| a.id)
    }

    /// `active` é a janela em uso.
    pub fn learn(&self, active: Option<u32>) {
        // No meio de uma troca, a janela em uso ainda pode ser a de antes.
        if self.going.get().is_some() {
            return;
        }
        let (Some(w), Some(a)) = (active, self.now()) else { return };
        if self.sent.get() == Some(w) {
            return;
        }
        self.sent.set(None);
        self.homes.borrow_mut().insert(w, a);
    }

    /// Depois de cada mudança: dá uma área às janelas que não têm e refaz a lista das áreas que existem.
    pub fn tidy(&self, windows: &[(u32, String, wl::Window)]) {
        let Some(now) = self.now() else { return };
        let ids: Vec<u32> = self.areas.borrow().iter().map(|a| a.id).collect();
        {
            let mut homes = self.homes.borrow_mut();
            let mut past = self.past.take().unwrap_or_default().windows;
            for (id, _, w) in windows {
                if !homes.contains_key(id) {
                    let same = past.iter().position(|(_, app, title)| *app == w.app_id && *title == w.title);
                    let same = same.or_else(|| past.iter().position(|(_, app, _)| *app == w.app_id));
                    let home = same.and_then(|i| ids.get(past.remove(i).0).copied());
                    homes.insert(*id, home.unwrap_or(now));
                }
            }
            homes.retain(|id, _| windows.iter().any(|w| w.0 == *id));
            let busy = |a: u32| homes.values().any(|h| *h == a);
            let order = existing(&self.order.borrow(), &ids, busy, Some(now));
            *self.order.borrow_mut() = order;
        }
        self.save(&ids, windows);
    }

    fn save(&self, ids: &[u32], windows: &[(u32, String, wl::Window)]) {
        thread_local!(static WRITTEN: RefCell<Past> = RefCell::default());
        let at = |a: &u32| ids.iter().position(|i| i == a);
        let homes = self.homes.borrow();
        let of = |w: &(u32, String, wl::Window)| Some((at(homes.get(&w.0)?)?, w.2.app_id.clone(), w.2.title.clone()));
        let past = Past { order: self.order.borrow().iter().filter_map(at).collect(), windows: windows.iter().filter_map(of).collect() };
        WRITTEN.with_borrow_mut(|old| {
            if *old != past {
                let _ = std::fs::write(Past::file(), past.write());
                *old = past;
            }
        });
    }

    /// As áreas que existem para a pessoa, em ordem.
    pub fn shown(&self) -> Vec<wl::Area> {
        let (all, now) = (self.areas.borrow(), self.now());
        let one = |id: &u32| {
            let mut a = all.iter().find(|a| a.id == *id)?.clone();
            a.active = Some(a.id) == now;
            Some(a)
        };
        self.order.borrow().iter().filter_map(one).collect()
    }

    /// A área ao lado da atual, para frente ou para trás.
    pub fn beside(&self, forward: bool) -> Option<wl::Area> {
        let shown = self.shown();
        let at = shown.iter().position(|a| a.active)?;
        shown.get(if forward { at + 1 } else { at.checked_sub(1)? }).cloned()
    }

    /// O número da área no compositor, que é o que as teclas de levar janela conhecem.
    pub fn number(&self, area: u32) -> Option<usize> {
        self.areas.borrow().iter().position(|a| a.id == area)
    }

    /// A janela foi levada para outra área.
    pub fn moved(&self, window: u32, area: u32) {
        self.homes.borrow_mut().insert(window, area);
        self.sent.set(Some(window));
    }

    /// A janela está na área em uso?
    pub fn here(&self, window: u32) -> bool {
        self.now().is_none_or(|now| self.of(window).is_none_or(|a| a == now))
    }

    /// A área da janela.
    fn of(&self, window: u32) -> Option<u32> {
        self.homes.borrow().get(&window).copied().or_else(|| self.now())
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

/// Primeira das teclas que levam a janela em uso para uma área; as de antes são dos layouts.
const FIRST_KEY: usize = 20;

/// As teclas de levar janela, para a configuração do compositor.
pub fn labwc() -> String {
    let line = |(i, key): (usize, u32)| {
        let action = format!("<action name=\"SendToDesktop\" to=\"{}\" follow=\"no\" />", i + 1);
        format!("    <keybind key=\"{key:#x}\" layoutDependent=\"yes\">{action}</keybind>\n")
    };
    let keys: String = wl::KEYS.skip(FIRST_KEY).take(crate::config::Windows::AREAS as usize).enumerate().map(line).collect();
    format!("  <keyboard>\n{keys}  </keyboard>\n")
}

/// Andar entre as áreas e levar janelas de uma para outra.
pub struct Steps {
    config: Config,
    dock: Rc<Dock>,
    screen: wl::Commands,
    /// Onde estão os ícones da área de trabalho.
    icons: Box<dyn Fn() -> Vec<(Option<String>, crate::slide::Rect)>>,
}

impl Steps {
    pub fn new(
        config: Config,
        dock: Rc<Dock>,
        screen: wl::Commands,
        icons: impl Fn() -> Vec<(Option<String>, crate::slide::Rect)> + 'static,
    ) -> Rc<Self> {
        Rc::new(Steps { config, dock, screen, icons: Box::new(icons) })
    }

    /// Vai para a área ao lado.
    pub fn go(&self, forward: bool) {
        self.dock.places.tidy(&self.dock.all_windows());
        if let Some(area) = self.dock.places.beside(forward) {
            self.enter(area, forward);
        }
    }

    /// Troca de área com as janelas andando, quando dá.
    fn enter(&self, area: wl::Area, forward: bool) {
        let moves = !self.config.get().look.still && gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations());
        let places = &self.dock.places;
        // Em tela cheia não há papel de parede à vista, e a tela de áreas já mostra para onde se foi.
        let (Some(from), true) = (places.now(), moves && !self.dock.fullscreen() && !ui::screen_busy()) else {
            return area.activate();
        };
        let all = self.dock.all_windows();
        crate::slide::keep_only(&places.shown().iter().map(|a| a.id).collect::<Vec<_>>());
        let trip = crate::slide::Trip {
            from: (from, places.mark(from, &all).unwrap_or(0)),
            there: places.mark(area.id, &all),
            empty: places.empty([from, area.id]),
            forward,
            fixed: ui::pieces_on_screen().into_iter().chain((self.icons)()).collect(),
            wallpaper: self.config.get().look.wallpaper.clone(),
            to: area.clone(),
            pointer: self.config.get().input.pointer,
        };
        let n = places.leave_for(area.id);
        let (tx, rx) = async_channel::bounded(1);
        crate::slide::go(trip, move || {
            let _ = tx.try_send(());
        });
        let dock = self.dock.clone();
        glib::spawn_future_local(async move {
            let _ = rx.recv().await;
            // A notícia da área nova chega por outro caminho, um instante depois.
            glib::timeout_future(SETTLE).await;
            dock.places.arrived(n);
            dock.settle();
        });
    }

    /// Leva a janela em uso para a área ao lado e vai junto.
    pub fn take(&self, forward: bool) {
        let places = &self.dock.places;
        places.tidy(&self.dock.all_windows());
        let (Some(id), Some(area)) = (self.dock.active(), places.beside(forward)) else { return };
        // Como no Mint, a janela levada não anda: quem muda é o que está em volta dela.
        self.send(id, area.id, Some(area));
    }

    /// Leva uma janela para uma área. `then`: a área para mostrar depois disso.
    fn send(&self, window: u32, area: u32, then: Option<wl::Area>) {
        let all = self.dock.all_windows();
        let (Some((_, _, w)), Some(n)) = (all.iter().find(|w| w.0 == window), self.dock.places.number(area)) else { return };
        self.dock.places.moved(window, area);
        self.screen.send(wl::Command::Press(Box::new(w.clone()), FIRST_KEY + n, then));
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
    steps: Rc<Steps>,
    search: Box<dyn Fn(&str)>,
}

impl Areas {
    /// `search` abre o menu iniciar já pesquisando o que foi digitado.
    pub fn new(app: &gtk::Application, config: Config, dock: Rc<Dock>, steps: Rc<Steps>, search: impl Fn(&str) + 'static) -> Rc<Self> {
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
        // O fundo clareia no lugar, e o que está na frente sobe.
        let rise = ui::Rise::new(&column);
        rise.come_from(0, px(40));
        over.add_overlay(&rise);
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
            steps,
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
            if open {
                rise.show_up();
            }
        });
        me.popup.on_gone(move || {
            // Fechou: solta as imagens.
            if let Some(me) = weak.upgrade() {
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
        let areas = places.shown();
        let all = self.dock.all_windows();

        ui::clear(&self.strip);
        let many = self.config.get().windows.use_areas;
        self.strip.set_visible(many);
        if many && !areas.is_empty() {
            // Com muitas áreas as miniaturas encolhem para caber.
            let most = (w - px(80)) / areas.len() as i32 - px(18);
            for (i, a) in areas.iter().enumerate() {
                let own: Vec<_> = all.iter().filter(|w| places.of(w.0) == Some(a.id)).collect();
                self.strip.append(&self.area(a, i + 1, &own, px(AREA.0).min(most)));
            }
        }

        ui::clear(&self.middle);
        let bar = ui::look();
        let foot = if bar.side == crate::config::Side::Bottom { px(bar.size) + px(60) } else { px(60) };
        if let Some(pill) = self.middle.next_sibling() {
            pill.set_margin_bottom(foot);
        }
        let used = px(50) + foot + if many { px(40 + AREA.1) } else { 0 };
        let mine: Vec<_> = all.iter().filter(|w| places.here(w.0)).collect();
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
    fn area(self: &Rc<Self>, a: &wl::Area, number: usize, windows: &[&(u32, String, wl::Window)], width: i32) -> gtk::Button {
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
        let name = tf!("Área {}", number);
        let b = gtk::Button::builder().child(&desk).css_classes(["area"]).tooltip_text(&name).valign(gtk::Align::Start).build();
        if a.active {
            b.add_css_class("active");
        }
        let count = match windows.len() {
            0 => tr("vazia").into(),
            1 => tr("1 janela").into(),
            n => tf!("{} janelas", n),
        };
        b.update_property(&[gtk::accessible::Property::Label(&format!("{name}, {count}"))]);
        // Soltar uma janela em outra área leva ela para lá.
        if !a.active {
            let drop = gtk::DropTarget::new(glib::Type::U32, gdk::DragAction::MOVE);
            let (area, weak) = (a.id, Rc::downgrade(self));
            drop.connect_drop(move |_, value, _, _| match (weak.upgrade(), value.get::<u32>()) {
                (Some(me), Ok(window)) => {
                    me.send(window, area);
                    true
                }
                _ => false,
            });
            b.add_controller(drop);
        }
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

    /// Leva uma janela para outra área com esta tela aberta.
    fn send(self: &Rc<Self>, window: u32, area: u32) {
        use gtk4_layer_shell::{KeyboardMode, LayerShell};
        // A janela só fica em uso, para a tecla valer nela, depois que o compositor tirou o teclado desta tela.
        self.popup.window.set_keyboard_mode(KeyboardMode::None);
        let (me, tries) = (self.clone(), Cell::new(0));
        glib::timeout_add_local(Duration::from_millis(12), move || {
            tries.set(tries.get() + 1);
            if me.popup.window.is_active() && tries.get() < 40 {
                return glib::ControlFlow::Continue;
            }
            me.steps.send(window, area, None);
            let me = me.clone();
            glib::timeout_add_local_once(Duration::from_millis(120), move || {
                if me.popup.is_open() {
                    me.popup.window.set_keyboard_mode(KeyboardMode::Exclusive);
                    me.dock.places.tidy(&me.dock.all_windows());
                    me.fill();
                }
            });
            glib::ControlFlow::Break
        });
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
        if self.config.get().windows.use_areas {
            let drag = gtk::DragSource::builder().actions(gdk::DragAction::MOVE).build();
            // Antes do botão, que ficaria com o clique para ele.
            drag.set_propagation_phase(gtk::PropagationPhase::Capture);
            drag.set_content(Some(&gdk::ContentProvider::for_value(&id.to_value())));
            let small = self.pictures.show(id, key, (px(140), px(140) * h / w.max(1)), "area-shot");
            drag.connect_drag_begin(move |_, d| {
                d.set_hotspot(px(70), px(40));
                if let Ok(icon) = gtk::DragIcon::for_drag(d).downcast::<gtk::DragIcon>() {
                    icon.set_child(Some(&small));
                }
            });
            button.add_controller(drag);
        }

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
    fn areas_como_no_cosmic() {
        let all: Vec<u32> = (1..=9).collect();
        let see = |order: &[u32], busy: &[u32], active| existing(order, &all, |a| busy.contains(&a), Some(active));
        // Começa com uma. Com a primeira janela, nasce uma vazia no fim.
        assert_eq!(see(&[], &[], 1), [1]);
        assert_eq!(see(&[1], &[1], 1), [1, 2]);
        // Na vazia do fim não nasce outra até ela ter janela.
        assert_eq!(see(&[1, 2], &[1], 2), [1, 2]);
        assert_eq!(see(&[1, 2], &[1, 2], 2), [1, 2, 3]);
        // Uma vazia no meio fica enquanto a pessoa está nela, e some depois, sem mexer nas outras.
        assert_eq!(see(&[1, 2, 3, 4], &[1, 3], 2), [1, 2, 3, 4]);
        assert_eq!(see(&[1, 2, 3, 4], &[1, 3], 3), [1, 3, 4]);
        // A que sumiu volta a servir, mas no fim.
        assert_eq!(see(&[1, 3, 4], &[1, 3, 4], 4), [1, 3, 4, 2]);
        // Fechou tudo: volta a ser uma.
        assert_eq!(see(&[1, 3, 4], &[], 3), [3]);
        // Todas ocupadas: não há de onde tirar outra.
        assert_eq!(see(&all, &all, 9), all);
    }

    #[test]
    fn areas_voltam_depois_de_reiniciar() {
        let past = Past { order: vec![0, 4, 2], windows: vec![(4, "a.b".into(), "Um\ttítulo".into()), (0, String::new(), String::new())] };
        let back = Past::read(&past.write());
        assert_eq!(back.order, past.order);
        assert_eq!(back.windows, [(4, "a.b".into(), "Um título".into()), (0, String::new(), String::new())]);
        assert_eq!(Past::read(""), Past::default());
    }

    #[test]
    fn janela_pequena_nao_cresce() {
        assert_eq!(arrange(&[(300, 200)], 1680, 640, 56, 60).1, [(300, 200)]);
        // Num espaço alto, uma embaixo da outra ficam maiores.
        assert_eq!(arrange(&[(1000, 500), (1000, 500)], 1000, 1200, 56, 60).0, 1);
    }
}
