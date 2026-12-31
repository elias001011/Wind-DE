//! Barra de captura (Print): foto ou vídeo da tela, de uma janela ou de uma área.
//!
//! A imagem é tirada antes de a barra aparecer: menus abertos saem na foto, e ela mostra o momento em que se apertou
//! a tecla. No vídeo a tela continua viva. Fechou a barra, a memória volta.

use crate::areas::arrange;
use crate::clips::Clips;
use crate::config::{Config, Shots};
use crate::i18n::tr;
use crate::icon::Icon;
use crate::notices::Notices;
use crate::record::{Recorder, Request};
use crate::shots::{self, Shot};
use crate::ui::{self, px};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

/// Maior lado das imagens de janela: na prática, sem limite.
const WHOLE: i32 = 16384;
const RAW_MAX: usize = 96 << 20;
/// Menor área que dá para escolher, e o tamanho do alvo de cada alça.
const LEAST: f32 = 16.0;
const GRIP: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum What {
    #[default]
    Screen,
    Window,
    Area,
}

/// O que a pessoa ligou na barra. Tudo começa desligado e vale até sair da sessão.
#[derive(Clone, Copy, Default)]
struct Options {
    pointer: bool,
    sound: bool,
    mic: bool,
}

// Imagens.

/// Uma imagem crua, em RGB.
#[derive(Clone)]
struct Raw {
    w: i32,
    h: i32,
    data: glib::Bytes,
}

impl Raw {
    /// Lê o formato PPM, que o grim entrega sem gastar tempo comprimindo.
    fn read(all: Vec<u8>) -> Option<Self> {
        let mut at = 0;
        let mut word = || {
            let from = at + all.get(at..)?.iter().position(|b| !b.is_ascii_whitespace())?;
            let to = from + all.get(from..)?.iter().position(|b| b.is_ascii_whitespace())?;
            at = to;
            std::str::from_utf8(&all[from..to]).ok().map(str::to_string)
        };
        let (kind, w, h, top) = (word()?, word()?.parse().ok()?, word()?.parse().ok()?, word()?);
        let from = at + 1;
        let size = usize::try_from(w).ok()?.checked_mul(usize::try_from(h).ok()?)?.checked_mul(3)?;
        if kind != "P6" || top != "255" || w < 1 || h < 1 || size > RAW_MAX || all.len() < from.checked_add(size)? {
            return None;
        }
        let all = glib::Bytes::from_owned(all);
        Some(Raw { w, h, data: glib::Bytes::from_bytes(&all, from..from + size) })
    }

    fn take(output: Option<&str>, pointer: bool) -> Option<Self> {
        let mut grim = Command::new("grim");
        grim.args(["-t", "ppm"]);
        if pointer {
            grim.arg("-c");
        }
        if let Some(o) = output {
            grim.args(["-o", o]);
        }
        let mut child = grim.arg("-").stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn().ok()?;
        let mut stdout = Vec::new();
        let read = child.stdout.take().unwrap().take((RAW_MAX + 4097) as u64).read_to_end(&mut stdout);
        if read.is_err() || stdout.len() > RAW_MAX + 4096 {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        child.wait().ok()?.success().then(|| Self::read(stdout)).flatten()
    }

    fn texture(&self) -> gdk::Texture {
        self.part(0, 0, self.w, self.h)
    }

    /// Um pedaço, sem copiar nada.
    fn part(&self, x: i32, y: i32, w: i32, h: i32) -> gdk::Texture {
        let (x, y) = (x.clamp(0, self.w - 1), y.clamp(0, self.h - 1));
        let (w, h) = (w.clamp(1, self.w - x), h.clamp(1, self.h - y));
        let line = self.w as usize * 3;
        let from = y as usize * line + x as usize * 3;
        let data = glib::Bytes::from_bytes(&self.data, from..from + (h as usize - 1) * line + w as usize * 3);
        gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::R8g8b8, &data, line).upcast()
    }
}

/// Um monitor como estava, sem e com o ponteiro.
struct Frozen {
    output: Option<String>,
    plain: Raw,
    pointed: Option<Raw>,
}

fn freeze(outputs: Vec<Option<String>>) -> Vec<Frozen> {
    std::thread::scope(|s| {
        let work: Vec<_> = outputs
            .into_iter()
            .map(|output| {
                s.spawn(move || {
                    let o = output.as_deref();
                    let (plain, pointed) = std::thread::scope(|s| {
                        let other = s.spawn(move || Raw::take(o, true));
                        (Raw::take(o, false), other.join().ok().flatten())
                    });
                    Some(Frozen { plain: plain?, output, pointed })
                })
            })
            .collect();
        work.into_iter().filter_map(|w| w.join().ok().flatten()).collect()
    })
}

#[cfg(test)]
fn free_name(dir: &Path, name: &str, end: &str) -> PathBuf {
    let first = dir.join(format!("{name}.{end}"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| dir.join(format!("{name} ({n}).{end}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// Onde ficam as fotos ou os vídeos da tela, se a pessoa não escolheu outro lugar.
pub fn usual_folder(kind: glib::UserDirectory, folder: &str) -> PathBuf {
    // Sem as pastas do sistema definidas, usa os nomes de sempre.
    let usual = || glib::home_dir().join(if kind == glib::UserDirectory::Videos { tr("Vídeos") } else { tr("Imagens") });
    glib::user_special_dir(kind).unwrap_or_else(usual).join(folder)
}

/// O arquivo novo de uma captura ou gravação, com a data no nome. Cria a pasta.
pub fn new_file(dir: &Path, name: &str, end: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let name = glib::DateTime::now_local().and_then(|d| d.format(name)).map_or_else(|_| "Wind".to_string(), |n| n.to_string());
    for n in 1.. {
        let file = if n == 1 { dir.join(format!("{name}.{end}")) } else { dir.join(format!("{name} ({n}).{end}")) };
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file) {
            Ok(_) => return Ok(file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

/// Grava na pasta escolhida. Se ela sumiu, como a de um pendrive que saiu, ou não aceita arquivos, grava na de sempre.
fn store(picture: &gdk::Texture, chosen: Option<PathBuf>) -> Option<(PathBuf, bool)> {
    let write = |dir: &Path| {
        let file = new_file(dir, tr("Captura de %Y-%m-%d %H-%M-%S"), "png").ok()?;
        if picture.save_to_png(&file).is_ok() {
            Some(file)
        } else {
            let _ = std::fs::remove_file(&file);
            None
        }
    };
    // A escolhida não é criada de novo: no lugar de um disco desligado apareceria uma pasta comum.
    if let Some(file) = chosen.as_deref().filter(|d| d.is_dir()).and_then(write) {
        return Some((file, true));
    }
    let file = write(&usual_folder(glib::UserDirectory::Pictures, tr("Capturas de tela")))?;
    Some((file, chosen.is_none()))
}

// A área escolhida.

/// Que parte da área o mouse pegou. Nenhuma borda é a área inteira.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Grip {
    left: bool,
    top: bool,
    right: bool,
    bottom: bool,
}

type Rect = graphene::Rect;

/// `None` é fora da área.
fn grip_at(r: &Rect, x: f32, y: f32) -> Option<Grip> {
    let near = |a: f32, b: f32| (a - b).abs() <= GRIP;
    let (x1, y1) = (r.x() + r.width(), r.y() + r.height());
    if x < r.x() - GRIP || x > x1 + GRIP || y < r.y() - GRIP || y > y1 + GRIP {
        return None;
    }
    let (left, top) = (near(x, r.x()), near(y, r.y()));
    Some(Grip { left, top, right: near(x, x1) && !left, bottom: near(y, y1) && !top })
}

impl Grip {
    fn cursor(self) -> &'static str {
        match self {
            Grip { left: true, top: true, .. } | Grip { right: true, bottom: true, .. } => "nwse-resize",
            Grip { left: true, bottom: true, .. } | Grip { right: true, top: true, .. } => "nesw-resize",
            Grip { left: true, .. } | Grip { right: true, .. } => "ew-resize",
            Grip { top: true, .. } | Grip { bottom: true, .. } => "ns-resize",
            _ => "move",
        }
    }

    /// A área depois de arrastar, sempre dentro da tela.
    fn drag(self, r: &Rect, dx: f32, dy: f32, (w, h): (f32, f32)) -> Rect {
        if self == Grip::default() {
            let x = (r.x() + dx).clamp(0.0, (w - r.width()).max(0.0));
            let y = (r.y() + dy).clamp(0.0, (h - r.height()).max(0.0));
            return Rect::new(x, y, r.width(), r.height());
        }
        let edge = |on: bool, v: f32, d: f32, most: f32| if on { (v + d).clamp(0.0, most) } else { v };
        let (x0, x1) = (edge(self.left, r.x(), dx, w), edge(self.right, r.x() + r.width(), dx, w));
        let (y0, y1) = (edge(self.top, r.y(), dy, h), edge(self.bottom, r.y() + r.height(), dy, h));
        // Passar de um lado para o outro vira a área do avesso.
        Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Shade {
        pub what: Cell<What>,
        pub video: Cell<bool>,
        pub area: Cell<Option<Rect>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Shade {
        const NAME: &'static str = "WindShade";
        type Type = super::Shade;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Shade {}

    impl WidgetImpl for Shade {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let o = self.obj();
            let (w, h) = (o.width() as f32, o.height() as f32);
            let white = gdk::RGBA::WHITE;
            let line = |x: f32, y: f32, w: f32, h: f32| s.append_color(&white, &Rect::new(x, y, w, h));
            let frame = |r: &Rect, n: f32| {
                line(r.x() - n, r.y() - n, r.width() + 2.0 * n, n);
                line(r.x() - n, r.y() + r.height(), r.width() + 2.0 * n, n);
                line(r.x() - n, r.y(), n, r.height());
                line(r.x() + r.width(), r.y(), n, r.height());
            };
            match self.what.get() {
                What::Screen => frame(&Rect::new(4.0, 4.0, w - 8.0, h - 8.0), 4.0),
                What::Window => s.append_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.82), &Rect::new(0.0, 0.0, w, h)),
                What::Area => {
                    let dark = gdk::RGBA::new(0.0, 0.0, 0.0, 0.5);
                    let Some(r) = self.area.get() else { return s.append_color(&dark, &Rect::new(0.0, 0.0, w, h)) };
                    let (x, y, x1, y1) = (r.x(), r.y(), r.x() + r.width(), r.y() + r.height());
                    for (x, y, w, h) in [(0.0, 0.0, w, y), (0.0, y1, w, h - y1), (0.0, y, x, r.height()), (x1, y, w - x1, r.height())] {
                        s.append_color(&dark, &Rect::new(x, y, w.max(0.0), h.max(0.0)));
                    }
                    frame(&r, 2.0);
                    let (cx, cy) = (x + r.width() / 2.0, y + r.height() / 2.0);
                    let round = px(8) as f32;
                    for (x, y) in [(x, y), (cx, y), (x1, y), (x, cy), (x1, cy), (x, y1), (cx, y1), (x1, y1)] {
                        let b = Rect::new(x - round, y - round, 2.0 * round, 2.0 * round);
                        s.push_rounded_clip(&gtk::gsk::RoundedRect::from_rect(b, round));
                        s.append_color(&white, &b);
                        s.pop();
                    }
                }
            }
        }
    }
}

glib::wrapper! {
    /// O que escurece a tela e mostra a área escolhida. Só desenha retângulos, então arrastar não pesa.
    pub struct Shade(ObjectSubclass<imp::Shade>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

// A barra.

pub struct Capture {
    app: gtk::Application,
    notices: Rc<Notices>,
    clips: Rc<Clips>,
    recorder: Rc<Recorder>,
    config: Config,
    view: RefCell<Option<Rc<View>>>,
    opening: Cell<bool>,
    options: Cell<Options>,
    area: Cell<Option<Rect>>,
}

struct View {
    main: Rc<Capture>,
    window: gtk::ApplicationWindow,
    back: gtk::Picture,
    shade: Shade,
    size: gtk::Label,
    windows: gtk::Box,
    bar: gtk::Box,
    frozen: Vec<Frozen>,
    shots: RefCell<Vec<Shot>>,
    /// Qual janela está escolhida.
    chosen: Cell<usize>,
    kinds: [gtk::ToggleButton; 2],
    picks: [gtk::ToggleButton; 3],
    /// Ponteiro, som do computador e microfone.
    extras: [gtk::ToggleButton; 3],
    go: gtk::Button,
}

impl Capture {
    pub fn new(app: &gtk::Application, notices: Rc<Notices>, clips: Rc<Clips>, recorder: Rc<Recorder>, config: Config) -> Rc<Self> {
        Rc::new(Capture {
            app: app.clone(),
            notices,
            clips,
            recorder,
            config,
            view: RefCell::default(),
            opening: Cell::default(),
            options: Cell::default(),
            area: Cell::default(),
        })
    }

    /// Abre a barra. Se já estiver aberta, fecha. Durante uma gravação, para de gravar.
    pub fn toggle(self: &Rc<Self>, what: What) {
        if self.recorder.stop() {
            return;
        }
        if let Some(v) = self.view.take() {
            return v.window.destroy();
        }
        if self.opening.replace(true) {
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            let (tx, rx) = async_channel::unbounded();
            std::thread::spawn(move || shots::take(WHOLE, tx));
            let frozen = me.freeze().await;
            me.opening.set(false);
            if frozen.is_empty() {
                return me.failed();
            }
            let view = View::new(&me, frozen, what);
            *me.view.borrow_mut() = Some(view.clone());
            // Só agora, para um menu aberto da Wind também sair na foto.
            ui::close_popups();
            while let Ok(s) = rx.recv().await {
                view.shots.borrow_mut().push(s);
                view.picks[1].set_visible(!view.kinds[1].is_active());
                if view.what() == What::Window {
                    view.fill();
                }
            }
        });
    }

    /// A partir de um menu ou painel: espera ele sair da tela antes.
    pub fn toggle_soon(self: &Rc<Self>) {
        let me = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(260), move || me.toggle(What::Screen));
    }

    async fn freeze(&self) -> Vec<Frozen> {
        let all = gdk::Display::default().map(|d| d.monitors());
        let mut outputs: Vec<Option<String>> =
            all.iter().flat_map(|m| m.iter::<gdk::Monitor>().flatten()).map(|m| m.connector().map(Into::into)).collect();
        if outputs.len() < 2 {
            outputs = vec![None];
        }
        gio::spawn_blocking(move || freeze(outputs)).await.unwrap_or_default()
    }

    /// A tela inteira, na hora, sem abrir a barra.
    pub fn now(self: &Rc<Self>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            match gio::spawn_blocking(|| Raw::take(None, false)).await.ok().flatten() {
                Some(raw) => me.save(raw.texture()).await,
                None => me.failed(),
            }
        });
    }

    fn failed(&self) {
        self.notices.say("capture", tr("Captura de tela"), tr("Não consegui salvar a imagem."), None);
    }

    async fn save(self: &Rc<Self>, picture: gdk::Texture) {
        let Shots { save, folder } = self.config.get().shots.clone();
        let (most, title) = (px(46) * 2, tr("Captura de tela"));
        let small = move |p: &gdk::Texture| crate::images::small(p, p.width(), p.height(), most);
        if !save {
            let done = gio::spawn_blocking(move || Some((small(&picture)?, picture.save_to_png_bytes()))).await.ok().flatten();
            let Some((small, png)) = done else { return self.failed() };
            self.clips.image(png.to_vec());
            return self.notices.picture(small, title, tr("Copiada, sem salvar"));
        }
        let place = folder.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned());
        let done = gio::spawn_blocking(move || Some((small(&picture)?, store(&picture, folder)?))).await.ok().flatten();
        let Some((small, (file, there))) = done else { return self.failed() };
        self.clips.picture(&file);
        let body = match place {
            Some(p) if there => tf!("Copiada e salva em {}", p),
            Some(p) => tf!("A pasta {} não está disponível. Salva em Imagens.", p),
            None => tr("Copiada e salva em Imagens").into(),
        };
        self.notices.file(Some(small), "capture", title, &body, &file);
    }
}

fn round(icon: &str, tip: &str, class: &str) -> gtk::ToggleButton {
    let b = gtk::ToggleButton::builder().child(&Icon::new(icon, px(20))).css_classes([class]).tooltip_text(tip).build();
    b.set_valign(gtk::Align::Center);
    b
}

impl View {
    fn new(main: &Rc<Capture>, frozen: Vec<Frozen>, what: What) -> Rc<Self> {
        let window = gtk::ApplicationWindow::builder().application(&main.app).css_classes(["wind-popup"]).build();
        window.init_layer_shell();
        window.set_namespace(Some("wind-captura"));
        window.set_layer(Layer::Overlay);
        window.set_exclusive_zone(-1);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(e, true);
        }

        let all = gtk::Overlay::new();
        let back = gtk::Picture::builder().content_fit(gtk::ContentFit::Fill).build();
        all.set_child(Some(&back));
        let shade: Shade = glib::Object::builder().property("focusable", true).build();
        shade.update_property(&[gtk::accessible::Property::Label(tr("Área escolhida"))]);
        all.add_overlay(&shade);
        let size = gtk::Label::builder().css_classes(["capture-size"]).halign(gtk::Align::Start).valign(gtk::Align::Start).build();
        size.set_can_target(false);
        all.add_overlay(&size);
        let windows = gtk::Box::builder().orientation(gtk::Orientation::Vertical).halign(gtk::Align::Center).build();
        windows.set_valign(gtk::Align::Center);
        windows.set_spacing(px(28));
        windows.set_margin_bottom(px(90));
        all.add_overlay(&windows);

        let line = |n: i32| gtk::Box::builder().spacing(px(n)).valign(gtk::Align::Center).build();
        let bar = line(6);
        bar.add_css_class("capture-bar");
        bar.set_halign(gtk::Align::Center);
        bar.set_valign(gtk::Align::End);
        let look = ui::look();
        let below = look.side == crate::config::Side::Bottom && !look.hide;
        bar.set_margin_bottom(px(26) + if below { px(look.size) + px(10) } else { 0 });
        let kinds = [round("camera", tr("Foto"), "capture-kind"), round("video", tr("Vídeo"), "capture-kind")];
        let group = line(0);
        group.add_css_class("capture-kinds");
        kinds.iter().for_each(|b| group.append(b));
        bar.append(&group);
        let rule = || gtk::Box::builder().css_classes(["capture-line"]).build();
        bar.append(&rule());
        let pick = |icon: &str, text: &str| {
            let inside = line(8);
            inside.append(&Icon::new(icon, px(20)));
            inside.append(&gtk::Label::new(Some(text)));
            let b = gtk::ToggleButton::builder().child(&inside).css_classes(["capture-pick"]).valign(gtk::Align::Center).build();
            bar.append(&b);
            b
        };
        // Com um espaço no fim, para não valer a tradução dos monitores e das áreas de trabalho.
        let picks = [pick("monitor", tr("Tela ").trim_end()), pick("window", tr("Janela")), pick("area", tr("Área ").trim_end())];
        picks[1].set_visible(false);
        bar.append(&rule());
        let extras = [
            round("pointer", tr("Mostrar o ponteiro"), "capture-extra"),
            round("volume", tr("Gravar o som do computador"), "capture-extra"),
            round("mic", tr("Gravar o microfone"), "capture-extra"),
        ];
        extras.iter().for_each(|b| bar.append(b));
        let go = gtk::Button::builder().css_classes(["capture-go"]).valign(gtk::Align::Center).margin_start(px(6)).build();
        bar.append(&go);
        let close = ui::icon_button("close", px(20), tr("Fechar"), "capture-extra");
        bar.append(&close);
        all.add_overlay(&bar);
        window.set_child(Some(&all));

        for group in [&kinds[..], &picks[..]] {
            group[1..].iter().for_each(|b| b.set_group(Some(&group[0])));
        }
        kinds[0].set_active(true);
        picks[what as usize].set_active(true);
        let o = main.options.get();
        for (b, on) in extras.iter().zip([o.pointer, o.sound, o.mic]) {
            b.set_active(on);
        }

        let me = Rc::new(View {
            main: main.clone(),
            window,
            back,
            shade,
            size,
            windows,
            bar,
            frozen,
            shots: RefCell::default(),
            chosen: Cell::default(),
            kinds,
            picks,
            extras,
            go,
        });
        me.wire(&close);
        me.window.present();
        me.refresh();
        me
    }

    fn wire(self: &Rc<Self>, close: &gtk::Button) {
        // Fraco em tudo o que a janela guarda, para ela ir embora ao fechar.
        let weak = Rc::downgrade(self);
        let on = move |f: fn(&Rc<View>)| {
            let weak = weak.clone();
            move || {
                if let Some(me) = weak.upgrade() {
                    f(&me)
                }
            }
        };
        for b in self.kinds.iter().chain(&self.picks).chain(&self.extras) {
            let f = on(View::refresh);
            b.connect_toggled(move |_| f());
        }
        let f = on(View::go);
        self.go.connect_clicked(move |_| f());
        let f = on(View::close);
        close.connect_clicked(move |_| f());
        let f = on(View::close);
        self.window.connect_close_request(move |_| {
            f();
            glib::Propagation::Stop
        });
        // Com vários monitores, quem diz em qual a barra abriu é o compositor.
        let f = on(View::refresh);
        self.window.connect_realize(move |w| {
            let f = f.clone();
            if let Some(s) = w.surface() {
                s.connect_enter_monitor(move |_, _| f());
            }
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (go, close, weak) = (on(View::go), on(View::close), Rc::downgrade(self));
        keys.connect_key_pressed(move |_, key, _, state| {
            use gdk::Key;
            let Some(me) = weak.upgrade() else { return glib::Propagation::Proceed };
            let step = if state.contains(gdk::ModifierType::CONTROL_MASK) { 1.0 } else { 10.0 };
            let (dx, dy) = match key {
                Key::Escape => {
                    close();
                    return glib::Propagation::Stop;
                }
                Key::Return | Key::KP_Enter => {
                    go();
                    return glib::Propagation::Stop;
                }
                // Troca entre foto e vídeo, como na barra do GNOME.
                Key::v | Key::V => {
                    me.kinds[if me.video() { 0 } else { 1 }].set_active(true);
                    return glib::Propagation::Stop;
                }
                Key::Left => (-step, 0.0),
                Key::Right => (step, 0.0),
                Key::Up => (0.0, -step),
                Key::Down => (0.0, step),
                _ => return glib::Propagation::Proceed,
            };
            // As setas mexem na área; com Shift, mudam o tamanho dela.
            if me.what() != What::Area || !me.shade.has_focus() {
                return glib::Propagation::Proceed;
            }
            if let Some(r) = me.shade.imp().area.get() {
                let size = state.contains(gdk::ModifierType::SHIFT_MASK);
                me.set_area(Grip { right: size, bottom: size, ..Default::default() }.drag(&r, dx, dy, me.room()));
            }
            glib::Propagation::Stop
        });
        self.window.add_controller(keys);

        // Arrastar.
        let from: Rc<Cell<Option<(Grip, Rect)>>> = Rc::default();
        let drag = gtk::GestureDrag::new();
        let (weak, f) = (Rc::downgrade(self), from.clone());
        drag.connect_drag_begin(move |_, x, y| {
            let Some(me) = weak.upgrade().filter(|me| me.what() == What::Area) else { return f.set(None) };
            me.shade.grab_focus();
            let (x, y) = (x as f32, y as f32);
            let old = me.shade.imp().area.get();
            let new = (Grip { right: true, bottom: true, ..Default::default() }, Rect::new(x, y, 0.0, 0.0));
            f.set(Some(old.and_then(|r| Some((grip_at(&r, x, y)?, r))).unwrap_or(new)));
        });
        let (weak, f) = (Rc::downgrade(self), from.clone());
        drag.connect_drag_update(move |_, dx, dy| {
            if let (Some(me), Some((grip, r))) = (weak.upgrade(), f.get()) {
                me.set_area(grip.drag(&r, dx as f32, dy as f32, me.room()));
                // A barra sai da frente enquanto se escolhe.
                me.bar.set_opacity(0.0);
            }
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| {
            let (Some(me), Some((_, old))) = (weak.upgrade(), from.take()) else { return };
            me.bar.set_opacity(1.0);
            // Um clique solto não escolhe nada.
            let small = me.shade.imp().area.get().is_some_and(|r| r.width() < LEAST || r.height() < LEAST);
            if small {
                me.set_area(if old.width() < LEAST { me.usual() } else { old });
            }
        });
        self.shade.add_controller(drag);
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            let Some(me) = weak.upgrade() else { return };
            let name = match (me.what(), me.shade.imp().area.get()) {
                (What::Area, Some(r)) => grip_at(&r, x as f32, y as f32).map_or("crosshair", Grip::cursor),
                (What::Area, None) => "crosshair",
                _ => "default",
            };
            me.shade.set_cursor_from_name(Some(name));
        });
        self.shade.add_controller(motion);
        let weak = Rc::downgrade(self);
        // O tamanho da tela só se sabe depois de a janela aparecer.
        self.shade.add_tick_callback(move |s, _| {
            let Some(me) = weak.upgrade() else { return glib::ControlFlow::Break };
            if s.width() < 2 {
                return glib::ControlFlow::Continue;
            }
            me.refresh();
            glib::ControlFlow::Break
        });
    }

    fn what(&self) -> What {
        match self.picks.iter().position(|b| b.is_active()) {
            Some(1) => What::Window,
            Some(2) => What::Area,
            _ => What::Screen,
        }
    }

    fn video(&self) -> bool {
        self.kinds[1].is_active()
    }

    fn room(&self) -> (f32, f32) {
        (self.shade.width().max(1) as f32, self.shade.height().max(1) as f32)
    }

    fn usual(&self) -> Rect {
        let (w, h) = self.room();
        Rect::new((w * 0.25).round(), (h * 0.22).round(), (w * 0.5).round(), (h * 0.5).round())
    }

    fn monitor(&self) -> Option<gdk::Monitor> {
        self.window.surface().and_then(|s| s.display().monitor_at_surface(&s))
    }

    fn now(&self) -> Option<&Frozen> {
        if self.frozen.len() == 1 {
            return self.frozen.first();
        }
        let name = self.monitor()?.connector()?;
        self.frozen.iter().find(|f| f.output.as_deref() == Some(name.as_str()))
    }

    fn raw(&self) -> Option<&Raw> {
        let f = self.now()?;
        Some(if self.extras[0].is_active() { f.pointed.as_ref().unwrap_or(&f.plain) } else { &f.plain })
    }

    fn set_area(&self, r: Rect) {
        self.shade.imp().area.set(Some(r));
        self.main.area.set(Some(r));
        self.shade.queue_draw();
        let k = self.now().map_or(1.0, |f| f.plain.w as f32 / self.room().0);
        self.size.set_label(&format!("{} × {}", (r.width() * k).round(), (r.height() * k).round()));
        // Em cima da área ou, sem espaço, dentro dela. A medida conta as margens.
        self.size.set_margin_start(0);
        self.size.set_margin_top(0);
        let (_, wide, _, _) = self.size.measure(gtk::Orientation::Horizontal, -1);
        let (_, high, _, _) = self.size.measure(gtk::Orientation::Vertical, -1);
        let (x, y) = (r.x() + (r.width() - wide as f32) / 2.0, r.y() - high as f32 - px(16) as f32);
        self.size.set_margin_start((x.max(0.0) as i32).min(self.room().0 as i32 - wide));
        self.size.set_margin_top(if y < 0.0 { r.y() as i32 + px(16) } else { y as i32 });
    }

    /// Acerta a tela com o que está escolhido na barra.
    fn refresh(self: &Rc<Self>) {
        let video = self.video();
        // Gravar uma janela só, o compositor não oferece aos gravadores.
        self.picks[1].set_visible(!video && !self.shots.borrow().is_empty());
        if video && self.picks[1].is_active() {
            return self.picks[0].set_active(true);
        }
        for b in &self.extras[1..] {
            b.set_visible(video);
        }
        self.main.options.set(Options {
            pointer: self.extras[0].is_active(),
            sound: self.extras[1].is_active(),
            mic: self.extras[2].is_active(),
        });
        self.go.set_label(if video { tr("Gravar") } else { tr("Capturar") });
        if video {
            self.go.add_css_class("record")
        } else {
            self.go.remove_css_class("record")
        }
        self.back.set_visible(!video);
        if !video {
            self.back.set_paintable(self.raw().map(Raw::texture).as_ref());
        }
        let what = self.what();
        let shade = self.shade.imp();
        shade.what.set(what);
        shade.video.set(video);
        self.shade.queue_draw();
        self.size.set_visible(what == What::Area);
        self.windows.set_visible(what == What::Window);
        match what {
            What::Area if self.shade.width() > 1 => {
                let fits = |r: &Rect| r.x() + r.width() <= self.room().0 && r.y() + r.height() <= self.room().1;
                self.set_area(self.main.area.get().filter(fits).unwrap_or_else(|| self.usual()));
                if gtk::prelude::GtkWindowExt::focus(&self.window).is_none() {
                    self.shade.grab_focus();
                }
            }
            What::Window => self.fill(),
            _ => {}
        }
    }

    /// As janelas abertas, lado a lado.
    fn fill(self: &Rc<Self>) {
        ui::clear(&self.windows);
        let shots = self.shots.borrow();
        let (w, h) = self.room();
        let k = self.now().map_or(1.0, |f| f.plain.w as f32 / w);
        let sizes: Vec<_> = shots.iter().map(|s| ((s.size.0 as f32 / k) as i32, (s.size.1 as f32 / k) as i32)).collect();
        let (cols, fit) = arrange(&sizes, w as i32 - px(160), h as i32 - px(300), px(56), px(44));
        let mut first: Option<gtk::ToggleButton> = None;
        self.chosen.set(self.chosen.get().min(shots.len().saturating_sub(1)));
        let mut n = 0;
        for (line, sizes) in shots.chunks(cols.max(1)).zip(fit.chunks(cols.max(1))) {
            let row = gtk::Box::builder().spacing(px(56)).halign(gtk::Align::Center).build();
            for (s, (w, h)) in line.iter().zip(sizes) {
                let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(14)).build();
                let picture = gtk::Picture::builder().paintable(&s.picture).css_classes(["area-shot"]).halign(gtk::Align::Center).build();
                picture.set_overflow(gtk::Overflow::Hidden);
                picture.set_size_request(*w, *h);
                column.append(&picture);
                let name = ui::label(&s.title, "area-title");
                name.set_max_width_chars(1);
                name.set_hexpand(true);
                name.set_halign(gtk::Align::Fill);
                name.set_xalign(0.5);
                column.append(&name);
                let b = gtk::ToggleButton::builder().child(&column).css_classes(["capture-window"]).valign(gtk::Align::Center).build();
                b.update_property(&[gtk::accessible::Property::Label(&s.title)]);
                b.set_group(first.as_ref());
                b.set_active(n == self.chosen.get());
                let (weak, i) = (Rc::downgrade(self), n);
                b.connect_toggled(move |b| {
                    if let Some(me) = weak.upgrade().filter(|_| b.is_active()) {
                        me.chosen.set(i);
                    }
                });
                // Pelo teclado, a janela em foco é a escolhida.
                b.connect_has_focus_notify(|b| {
                    if b.has_focus() {
                        b.set_active(true);
                    }
                });
                let double = gtk::GestureClick::new();
                double.set_propagation_phase(gtk::PropagationPhase::Capture);
                let weak = Rc::downgrade(self);
                double.connect_pressed(move |_, times, _, _| {
                    if let Some(me) = weak.upgrade().filter(|_| times == 2) {
                        me.go();
                    }
                });
                b.add_controller(double);
                row.append(&b);
                first.get_or_insert(b);
                n += 1;
            }
            self.windows.append(&row);
        }
    }

    fn close(self: &Rc<Self>) {
        self.main.view.take();
        self.window.destroy();
    }

    fn go(self: &Rc<Self>) {
        let (w, h) = self.room();
        let area = match self.what() {
            What::Area => self.shade.imp().area.get().unwrap_or_else(|| self.usual()),
            _ => Rect::new(0.0, 0.0, w, h),
        };
        if self.video() {
            let o = self.main.options.get();
            let at = self.monitor().map_or((0, 0), |m| (m.geometry().x(), m.geometry().y()));
            let region = (at.0 + area.x() as i32, at.1 + area.y() as i32, area.width() as i32, area.height() as i32);
            let request = Request { region, monitor: self.monitor(), pointer: o.pointer, sound: o.sound, mic: o.mic };
            self.close();
            return self.main.recorder.start(request);
        }
        let picture = match self.what() {
            What::Window => self.shots.borrow().get(self.chosen.get()).map(|s| s.picture.clone()),
            _ => self.raw().map(|r| {
                let k = r.w as f32 / w;
                let n = |v: f32| (v * k).round() as i32;
                r.part(n(area.x()), n(area.y()), n(area.width()), n(area.height()))
            }),
        };
        self.close();
        let main = self.main.clone();
        glib::spawn_future_local(async move {
            match picture {
                Some(p) => main.save(p).await,
                None => main.failed(),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_raw_picture() {
        let mut d = b"P6\n3 2\n255\n".to_vec();
        d.extend(0..18u8);
        let r = Raw::read(d.clone()).unwrap();
        assert_eq!((r.w, r.h, r.data.len(), r.data[0]), (3, 2, 18, 0));
        d.pop();
        assert!(Raw::read(d).is_none());
        assert!(Raw::read(b"P5\n1 1\n255\n\0\0\0".to_vec()).is_none());
        assert!(Raw::read(Vec::new()).is_none());
        assert!(Raw::read(b"P6\n2147483647 2147483647\n255\n".to_vec()).is_none());
    }

    #[test]
    fn grips_and_drags() {
        let r = Rect::new(100.0, 100.0, 200.0, 100.0);
        let room = (400.0, 300.0);
        assert_eq!(grip_at(&r, 50.0, 150.0), None);
        assert_eq!(grip_at(&r, 200.0, 150.0), Some(Grip::default()));
        let corner = grip_at(&r, 98.0, 103.0).unwrap();
        assert_eq!(corner.cursor(), "nwse-resize");
        assert_eq!(corner.drag(&r, -20.0, 10.0, room), Rect::new(80.0, 110.0, 220.0, 90.0));
        // Mover para na borda, e passar do outro lado vira a área.
        assert_eq!(Grip::default().drag(&r, 500.0, -500.0, room), Rect::new(200.0, 0.0, 200.0, 100.0));
        let right = Grip { right: true, ..Default::default() };
        assert_eq!(right.drag(&r, -250.0, 0.0, room), Rect::new(50.0, 100.0, 50.0, 100.0));
    }

    #[test]
    fn does_not_overwrite() {
        let dir = std::env::temp_dir().join(format!("wind-captura-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_name(&dir, "a", "png"), dir.join("a.png"));
        std::fs::write(dir.join("a.png"), "").unwrap();
        assert_eq!(free_name(&dir, "a", "png"), dir.join("a (2).png"));
        let one = new_file(&dir, "same", "png").unwrap();
        let two = new_file(&dir, "same", "png").unwrap();
        assert_ne!(one, two);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(one.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
