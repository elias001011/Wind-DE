//! Controles de música: conversa com os tocadores pelo padrão MPRIS, só com o painel aberto.

use crate::bus::{Props, PropsExt, Watch};
use crate::i18n::tr;
use crate::icon::Icon;
use crate::ui::{self, px};
use crate::{apps, images};
use gtk::glib::{self, Variant};
use gtk::prelude::*;
use gtk::{gdk, gio};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
/// Quantos tocadores cabem no painel sem empurrar o resto.
const MOST: usize = 2;

#[derive(Debug, Clone, PartialEq, Default)]
struct Playing {
    name: String,
    title: String,
    artist: String,
    /// Só capas guardadas no computador: buscar na internet seria um acesso que ninguém pediu.
    art: Option<String>,
    app: String,
    entry: String,
    on: bool,
    back: bool,
    next: bool,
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
            art: Some(meta.text("mpris:artUrl")).filter(|u| u.starts_with("file://")),
            app,
            entry: root.text("DesktopEntry"),
            on: status == "Playing",
            back: player.flag("CanGoPrevious"),
            next: player.flag("CanGoNext"),
        })
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

/// O que mostrar: quem está tocando ou, com tudo parado, o que parou por último na lista.
fn choose(mut all: Vec<Playing>) -> Vec<Playing> {
    if all.iter().any(|p| p.on) {
        all.retain(|p| p.on);
        all.truncate(MOST);
    } else {
        all.truncate(1);
    }
    all
}

struct Card {
    root: gtk::Box,
    art: gtk::Box,
    title: gtk::Label,
    artist: gtk::Label,
    play: gtk::Button,
    back: gtk::Button,
    next: gtk::Button,
    now: Playing,
}

impl Card {
    fn new(name: &str) -> Self {
        let root = gtk::Box::builder().spacing(px(10)).css_classes(["media"]).build();
        let art = gtk::Box::builder().css_classes(["media-art"]).overflow(gtk::Overflow::Hidden).valign(gtk::Align::Center).build();
        root.append(&art);
        let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
        let title = ui::label("", "row-name");
        let artist = ui::label("", "row-detail");
        for l in [&title, &artist] {
            l.set_max_width_chars(1);
            l.set_hexpand(true);
            texts.append(l);
        }
        root.append(&texts);
        let button = |icon: &str, tip: &str, method: &'static str| {
            let b = ui::icon_button(icon, px(19), tip, "round");
            b.set_valign(gtk::Align::Center);
            let name = name.to_string();
            b.connect_clicked(move |_| {
                let name = name.clone();
                glib::spawn_future_local(async move {
                    if let Some(c) = crate::bus::session().await {
                        let _ = call(&c, &name, PLAYER, method, None).await;
                    }
                });
            });
            root.append(&b);
            b
        };
        let back = button("skip-back", tr("Anterior"), "Previous");
        let play = button("play", tr("Tocar"), "PlayPause");
        let next = button("skip", tr("Próxima"), "Next");
        Card { root, art, title, artist, play, back, next, now: Playing::default() }
    }

    fn set(&mut self, p: Playing) {
        self.title.set_label(&p.title);
        self.artist.set_label(&p.artist);
        self.back.set_sensitive(p.back);
        self.next.set_sensitive(p.next);
        if let Some(i) = self.play.child().and_downcast::<Icon>() {
            i.set(if p.on { "pause" } else { "play" });
        }
        self.play.update_property(&[gtk::accessible::Property::Label(if p.on { tr("Pausar") } else { tr("Tocar") })]);
        if self.now.name.is_empty() || self.now.art != p.art {
            ui::clear(&self.art);
            let size = px(46);
            let cover = p.art.as_ref().and_then(|u| gio::File::for_uri(u).path()).and_then(|f| gdk::Texture::from_filename(f).ok());
            let w: gtk::Widget = match cover {
                Some(t) => {
                    let (w, h) = (t.width(), t.height());
                    let t = if w.max(h) > size * 2 { images::small(&t, w, h, size * 2).unwrap_or(t) } else { t };
                    let pic = gtk::Picture::builder().paintable(&t).content_fit(gtk::ContentFit::Cover).can_shrink(true).build();
                    // A capa pede o tamanho natural dela: presa numa caixa, ocupa só o quadrado.
                    let hold = gtk::Overlay::builder().width_request(size).height_request(size).build();
                    hold.add_overlay(&pic);
                    hold.upcast()
                }
                None => {
                    let app = Some(&p.entry).filter(|e| !e.is_empty()).and_then(|e| apps::find(&format!("{e}.desktop")));
                    match app.and_then(|a| a.icon()) {
                        Some(i) => ui::app_image(Some(&i), size).upcast(),
                        None => {
                            let i = Icon::new("music", px(23));
                            i.set_size_request(size, size);
                            i.upcast()
                        }
                    }
                }
            };
            self.art.append(&w);
        }
        self.root.update_property(&[gtk::accessible::Property::Label(&tf!("{}, em {}", p.title, p.app))]);
        self.now = p;
    }
}

async fn call(c: &gio::DBusConnection, name: &str, iface: &str, method: &str, args: Option<&Variant>) -> Option<Variant> {
    c.call_future(Some(name), PATH, iface, method, args, None, gio::DBusCallFlags::NO_AUTO_START, 2_000).await.ok()
}

async fn props(c: &gio::DBusConnection, name: &str, iface: &str) -> Props {
    let v = call(c, name, "org.freedesktop.DBus.Properties", "GetAll", Some(&(iface,).to_variant())).await;
    v.and_then(|v| v.child_value(0).get()).unwrap_or_default()
}

pub struct Media {
    pub root: gtk::Box,
    cards: RefCell<Vec<Card>>,
    live: RefCell<Vec<Watch>>,
    open: Cell<bool>,
    waiting: Cell<bool>,
}

impl Media {
    pub fn new() -> Rc<Self> {
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(9)).visible(false).build();
        Rc::new(Media { root, cards: RefCell::default(), live: RefCell::default(), open: Cell::default(), waiting: Cell::default() })
    }

    pub fn start(self: &Rc<Self>) {
        self.open.set(true);
        let me = self.clone();
        glib::spawn_future_local(async move {
            let Some(c) = crate::bus::session().await else { return };
            if !me.open.get() {
                return;
            }
            let subscribe = |sender: &str, iface: &str, signal: &str, path: &str, arg0: &str, flags| {
                let weak = Rc::downgrade(&me);
                c.subscribe_to_signal(
                    Some(sender).filter(|s| !s.is_empty()),
                    Some(iface),
                    Some(signal),
                    Some(path),
                    Some(arg0),
                    flags,
                    move |_| {
                        if let Some(me) = weak.upgrade() {
                            me.changed();
                        }
                    },
                )
            };
            let dbus = "org.freedesktop.DBus";
            *me.live.borrow_mut() = vec![
                subscribe("", "org.freedesktop.DBus.Properties", "PropertiesChanged", PATH, PLAYER, gio::DBusSignalFlags::NONE),
                subscribe(dbus, dbus, "NameOwnerChanged", "/org/freedesktop/DBus", ROOT, gio::DBusSignalFlags::MATCH_ARG0_NAMESPACE),
            ];
            me.refresh(&c).await;
        });
    }

    pub fn stop(&self) {
        self.open.set(false);
        self.live.borrow_mut().clear();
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
            if let (true, Some(c)) = (me.open.get(), crate::bus::session().await) {
                me.refresh(&c).await;
            }
        });
    }

    async fn refresh(&self, c: &gio::DBusConnection) {
        let names = c
            .call_future(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "ListNames",
                None,
                None,
                gio::DBusCallFlags::NONE,
                2_000,
            )
            .await;
        let names: Vec<String> = names.ok().and_then(|v| v.child_value(0).get()).unwrap_or_default();
        let mut all = Vec::new();
        for name in names.iter().filter(|n| n.starts_with(PREFIX)) {
            let (root, player) = (props(c, name, ROOT).await, props(c, name, PLAYER).await);
            all.extend(Playing::read(name, &root, &player));
        }
        self.show(choose(all));
    }

    fn show(&self, list: Vec<Playing>) {
        let mut cards = self.cards.borrow_mut();
        // Quem continua fica com o mesmo cartão, para o foco do teclado não se perder.
        if !cards.iter().map(|c| &c.now.name).eq(list.iter().map(|p| &p.name)) {
            ui::clear(&self.root);
            *cards = list.iter().map(|p| Card::new(&p.name)).collect();
            cards.iter().for_each(|c| self.root.append(&c.root));
        }
        self.root.set_visible(!list.is_empty());
        cards.iter_mut().zip(list).for_each(|(c, p)| {
            if c.now != p {
                c.set(p);
            }
        });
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
        assert_eq!((p.title.as_str(), p.artist.as_str(), p.on, p.art), ("Uma música", "Um, Dois", true, None));
        assert!(Playing::read("org.mpris.MediaPlayer2.x", &root, &player("Stopped", "")).is_none());
    }

    #[test]
    fn playing_comes_before_paused() {
        let p = |name: &str, on| Playing { name: name.into(), on, ..Default::default() };
        let names = |l: Vec<Playing>| choose(l).into_iter().map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(names(vec![p("a", false), p("b", true)]), ["b"]);
        assert_eq!(names(vec![p("a", false), p("b", false)]), ["a"]);
        assert_eq!(names(vec![p("a", true), p("b", true), p("c", true)]), ["a", "b"]);
    }
}
