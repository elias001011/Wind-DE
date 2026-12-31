//! Controles de música: conversa com os tocadores pelo padrão MPRIS. O cartão de cada um está em `player`.
//!
//! Com o painel fechado só ouve os avisos deles, para a ilha saber se algo toca: nada é perguntado de tempos em tempos.

use crate::bus::{Props, PropsExt, Watch};
use crate::i18n::tr;
use crate::player::{Card, Point};
use crate::ui::{self, px};
use gtk::gio;
use gtk::glib::{self, Variant};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPS: &str = "org.freedesktop.DBus.Properties";
/// Uma capa escrita no próprio aviso, maior que isto, é deixada de lado.
const HEAVY: usize = 12 << 20;
/// Quantos tocadores cabem no painel sem empurrar o resto.
const MOST: usize = 2;

/// O que repetir, na ordem em que o botão troca.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Loop {
    None,
    Playlist,
    Track,
}

impl Loop {
    const ALL: [Loop; 3] = [Loop::None, Loop::Playlist, Loop::Track];

    pub fn name(self) -> &'static str {
        ["None", "Playlist", "Track"][self as usize]
    }

    pub fn title(self) -> &'static str {
        [tr("Repetir"), tr("Repetindo tudo"), tr("Repetindo esta")][self as usize]
    }

    pub fn after(self) -> Loop {
        Loop::ALL[(self as usize + 1) % 3]
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Playing {
    pub name: String,
    pub title: String,
    pub artist: String,
    /// Num arquivo, dentro do próprio aviso ou num endereço https. Quem confere e abre é `cover`.
    pub art: Option<Rc<str>>,
    pub app: String,
    pub entry: String,
    pub on: bool,
    pub back: bool,
    pub next: bool,
    /// Vazio em quem não diz.
    pub track: String,
    /// Em microssegundos. Zero no que não tem fim, como rádio.
    pub length: i64,
    pub seek: bool,
    /// `None` em quem não oferece.
    pub shuffle: Option<bool>,
    pub repeat: Option<Loop>,
}

impl Playing {
    fn read(name: &str, root: &Props, player: &Props) -> Option<Self> {
        let status = player.text("PlaybackStatus");
        let meta = player.get("Metadata").and_then(|v| v.get::<Props>()).unwrap_or_default();
        let app = Some(root.text("Identity")).filter(|s| !s.is_empty()).unwrap_or_else(|| name[PREFIX.len()..].to_string());
        let title = one_line(&meta.text("xesam:title"));
        if title.is_empty() && status != "Playing" {
            return None;
        }
        let artist = meta.get("xesam:artist").and_then(|v| v.get::<Vec<String>>()).unwrap_or_default().join(", ");
        Some(Playing {
            name: name.into(),
            title: if title.is_empty() { app.clone() } else { title },
            artist: Some(one_line(&artist)).filter(|a| !a.is_empty()).unwrap_or_else(|| app.clone()),
            art: Some(meta.text("mpris:artUrl"))
                .filter(|u| u.starts_with("file://") || crate::cover::on_web(u) || u.starts_with("data:image/") && u.len() < HEAVY)
                .map(Rc::from),
            app,
            entry: root.text("DesktopEntry"),
            on: status == "Playing",
            back: player.flag("CanGoPrevious"),
            next: player.flag("CanGoNext"),
            track: Some(meta.text("mpris:trackid")).filter(|t| !t.ends_with("/NoTrack")).unwrap_or_default(),
            length: meta.get("mpris:length").and_then(number).unwrap_or(0).max(0),
            seek: player.flag("CanSeek"),
            shuffle: player.get("Shuffle").and_then(|v| v.get()),
            repeat: player.get("LoopStatus").and_then(|v| v.str().and_then(|s| Loop::ALL.into_iter().find(|l| l.name() == s))),
        })
    }
}

/// Cada tocador manda o tempo de um jeito: com sinal, sem sinal ou com vírgula.
fn number(v: &Variant) -> Option<i64> {
    v.get::<i64>()
        .or_else(|| v.get::<u64>().and_then(|n| n.try_into().ok()))
        .or_else(|| v.get::<i32>().map(i64::from))
        .or_else(|| v.get::<u32>().map(i64::from))
        .or_else(|| v.get::<f64>().map(|n| n as i64))
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

/// O que mostrar: quem está tocando ou, com tudo parado, o que parou por último na lista.
fn choose<T>(mut all: Vec<(Playing, T)>) -> Vec<(Playing, T)> {
    if all.iter().any(|(p, _)| p.on) {
        all.retain(|(p, _)| p.on);
        all.truncate(MOST);
    } else {
        all.truncate(1);
    }
    all
}

/// Pedidos a um tocador.
#[derive(Clone)]
pub struct Ask(String);

impl Ask {
    fn send(&self, iface: &'static str, method: &'static str, args: Option<Variant>, then: impl FnOnce(Option<Variant>) + 'static) {
        let name = self.0.clone();
        glib::spawn_future_local(async move {
            let Some(c) = crate::bus::session().await else { return };
            then(call(&c, &name, iface, method, args.as_ref()).await);
        });
    }

    pub fn call(&self, method: &'static str) {
        self.send(PLAYER, method, None, |_| ());
    }

    pub fn set(&self, what: &str, to: Variant) {
        self.send(PROPS, "Set", Some((PLAYER, what, to).to_variant()), |_| ());
    }

    /// Vai para um ponto da música. Quem não diz qual é a música só entende "ande tanto".
    pub fn seek(&self, track: &str, from: i64, to: i64) {
        match glib::variant::ObjectPath::try_from(track) {
            Ok(t) => self.send(PLAYER, "SetPosition", Some((t, to).to_variant()), |_| ()),
            Err(_) => self.send(PLAYER, "Seek", Some((to.saturating_sub(from),).to_variant()), |_| ()),
        }
    }

    pub fn position(&self, then: impl FnOnce(i64) + 'static) {
        self.send(PROPS, "Get", Some((PLAYER, "Position").to_variant()), move |v| {
            if let Some(at) = v.and_then(|v| number(&v.child_value(0).as_variant()?)) {
                then(at);
            }
        });
    }
}

async fn call(c: &gio::DBusConnection, name: &str, iface: &str, method: &str, args: Option<&Variant>) -> Option<Variant> {
    c.call_future(Some(name), PATH, iface, method, args, None, gio::DBusCallFlags::NO_AUTO_START, 2_000).await.ok()
}

async fn props(c: &gio::DBusConnection, name: &str, iface: &str) -> Props {
    let v = call(c, name, PROPS, "GetAll", Some(&(iface,).to_variant())).await;
    v.and_then(|v| v.child_value(0).get()).unwrap_or_default()
}

pub struct Media {
    pub root: gtk::Box,
    cards: RefCell<Vec<Rc<Card>>>,
    /// A última leitura, para o painel já abrir com o cartão no lugar.
    last: RefCell<Vec<(Playing, Point)>>,
    live: RefCell<Vec<Watch>>,
    open: Cell<bool>,
    waiting: Cell<bool>,
    on: Cell<bool>,
    told: Box<dyn Fn(bool)>,
}

impl Media {
    /// `told` é avisado quando algo começa a tocar e quando tudo para.
    pub fn new(told: impl Fn(bool) + 'static) -> Rc<Self> {
        let me = Rc::new(Media {
            root: gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(12)).hexpand(true).visible(false).build(),
            cards: RefCell::default(),
            last: RefCell::default(),
            live: RefCell::default(),
            open: Cell::default(),
            waiting: Cell::default(),
            on: Cell::default(),
            told: Box::new(told),
        });
        let m = me.clone();
        glib::spawn_future_local(async move {
            if let Some(c) = crate::bus::session().await {
                m.listen(&c);
                m.refresh(&c).await;
            }
        });
        me
    }

    fn listen(self: &Rc<Self>, c: &gio::DBusConnection) {
        let subscribe = |sender: Option<&str>, iface: &str, signal: &str, path: &str, arg0: Option<&str>, flags| {
            let weak = Rc::downgrade(self);
            c.subscribe_to_signal(sender, Some(iface), Some(signal), Some(path), arg0, flags, move |s| {
                let Some(me) = weak.upgrade() else { return };
                // Alguém pulou para outro ponto: o aviso já diz qual.
                match (s.signal_name, s.parameters.try_child_value(0).and_then(|v| number(&v))) {
                    ("Seeked", Some(at)) => me.seeked(s.sender_name, at),
                    _ => me.changed(),
                }
            })
        };
        let (dbus, plain) = ("org.freedesktop.DBus", gio::DBusSignalFlags::NONE);
        *self.live.borrow_mut() = vec![
            subscribe(None, PROPS, "PropertiesChanged", PATH, Some(PLAYER), plain),
            subscribe(None, PLAYER, "Seeked", PATH, None, plain),
            subscribe(
                Some(dbus),
                dbus,
                "NameOwnerChanged",
                "/org/freedesktop/DBus",
                Some(ROOT),
                gio::DBusSignalFlags::MATCH_ARG0_NAMESPACE,
            ),
        ];
    }

    pub fn start(self: &Rc<Self>) {
        self.open.set(true);
        self.show();
        // A internet pode ter voltado.
        self.cards.borrow().iter().for_each(|c| c.retry());
        self.changed();
    }

    pub fn stop(&self) {
        self.open.set(false);
        self.cards.borrow().iter().for_each(|c| c.rest());
    }

    pub fn focus(&self) {
        if let Some(c) = self.cards.borrow().first() {
            c.focus();
        }
    }

    /// Uma tecla de música vale para quem está tocando ou, com tudo parado, para o último.
    pub fn press(&self, method: &'static str) {
        if let Some((p, _)) = self.last.borrow().first() {
            Ask(p.name.clone()).call(method);
        }
    }

    /// O aviso vem com o número da conexão, e não com o nome do tocador. Com um só cartão não há dúvida.
    fn seeked(self: &Rc<Self>, _: &str, at: i64) {
        if !self.open.get() {
            return;
        }
        match &self.cards.borrow()[..] {
            [one] => one.moved(at),
            _ => self.changed(),
        }
    }

    /// Trocar de música manda vários avisos seguidos: junta tudo em uma leitura.
    fn changed(self: &Rc<Self>) {
        if self.waiting.replace(true) {
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_millis(80)).await;
            me.waiting.set(false);
            if let Some(c) = crate::bus::session().await {
                me.refresh(&c).await;
            }
        });
    }

    async fn refresh(&self, c: &gio::DBusConnection) {
        let dbus = "org.freedesktop.DBus";
        let names =
            c.call_future(Some(dbus), "/org/freedesktop/DBus", dbus, "ListNames", None, None, gio::DBusCallFlags::NONE, 2_000).await;
        let names: Vec<String> = names.ok().and_then(|v| v.child_value(0).get()).unwrap_or_default();
        let mut all = Vec::new();
        for name in names.iter().filter(|n| n.starts_with(PREFIX)) {
            let (root, player) = (props(c, name, ROOT).await, props(c, name, PLAYER).await);
            if let Some(p) = Playing::read(name, &root, &player) {
                let rate = player.get("Rate").and_then(|v| v.get::<f64>()).filter(|r| *r > 0.0).unwrap_or(1.0);
                all.push((p, Point::new(player.get("Position").and_then(number).unwrap_or(0), rate)));
            }
        }
        *self.last.borrow_mut() = choose(all);
        let on = self.last.borrow().iter().any(|(p, _)| p.on);
        if self.on.replace(on) != on {
            (self.told)(on);
        }
        if self.open.get() {
            self.show();
        }
    }

    fn show(&self) {
        let (mut cards, list) = (self.cards.borrow_mut(), self.last.borrow());
        // Quem continua fica com o mesmo cartão, para o foco do teclado não se perder.
        if !cards.iter().map(|c| c.now.borrow().name.clone()).eq(list.iter().map(|(p, _)| p.name.clone())) {
            ui::clear(&self.root);
            *cards = list.iter().enumerate().map(|(i, (p, _))| Card::new(i == 0, Ask(p.name.clone()))).collect();
            cards.iter().for_each(|c| self.root.append(&c.root));
        }
        self.root.set_visible(!list.is_empty());
        cards.iter().zip(list.iter()).for_each(|(c, (p, at))| c.set(p.clone(), *at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(status: &str, title: &str) -> Props {
        let meta = Props::from([
            ("xesam:title".to_string(), title.to_variant()),
            ("xesam:artist".to_string(), vec!["Um", "Dois"].to_variant()),
            ("mpris:artUrl".to_string(), "https://exemplo.invalid/capa.jpg".to_variant()),
        ]);
        Props::from([("PlaybackStatus".to_string(), status.to_variant()), ("Metadata".to_string(), meta.to_variant())])
    }

    #[test]
    fn reads_what_is_playing() {
        let root = Props::from([("Identity".to_string(), "Tocador".to_variant())]);
        let p = Playing::read("org.mpris.MediaPlayer2.x", &root, &player("Playing", "Uma\nmúsica")).unwrap();
        assert_eq!(
            (p.title.as_str(), p.artist.as_str(), p.on, p.art),
            ("Uma música", "Um, Dois", true, Some("https://exemplo.invalid/capa.jpg".into()))
        );
        assert!(Playing::read("org.mpris.MediaPlayer2.x", &root, &player("Stopped", "")).is_none());
        // Quem não oferece fica sem o botão, e sem duração não há barra.
        assert_eq!((p.shuffle, p.repeat, p.length, p.seek), (None, None, 0, false));
        let mut full = player("Paused", "Outra");
        full.extend([("Shuffle".to_string(), true.to_variant()), ("LoopStatus".to_string(), "Track".to_variant())]);
        let p = Playing::read("org.mpris.MediaPlayer2.x", &root, &full).unwrap();
        assert_eq!((p.shuffle, p.repeat), (Some(true), Some(Loop::Track)));
        assert_eq!(Loop::Track.after(), Loop::None);
    }

    #[test]
    fn reads_time_in_any_format() {
        let all = [374_000_000i64.to_variant(), 374_000_000u64.to_variant(), 374_000_000i32.to_variant(), 374e6.to_variant()];
        assert!(all.iter().all(|v| number(v) == Some(374_000_000)));
        assert_eq!(number(&"x".to_variant()), None);
    }

    #[test]
    fn playing_comes_before_paused() {
        let p = |name: &str, on| (Playing { name: name.into(), on, ..Default::default() }, ());
        let names = |l: Vec<_>| choose(l).into_iter().map(|(p, _): (Playing, ())| p.name).collect::<Vec<_>>();
        assert_eq!(names(vec![p("a", false), p("b", true)]), ["b"]);
        assert_eq!(names(vec![p("a", false), p("b", false)]), ["a"]);
        assert_eq!(names(vec![p("a", true), p("b", true), p("c", true)]), ["a", "b"]);
    }
}
