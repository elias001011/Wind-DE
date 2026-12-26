//! Histórico do copiar e colar (Super + V). Só existe com a opção ligada, fica só na memória e some ao sair.
//!
//! Programas de senha marcam o que é secreto, e isso nunca entra na lista.

use crate::config::Config;
use crate::i18n::tr;
use crate::icon::Icon;
use crate::ui::{self, Popup, px};
use crate::wl::{self, Inbox};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self as device, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self as offer, ExtDataControlOfferV1},
    ext_data_control_source_v1::{self as source, ExtDataControlSourceV1},
};

/// Quantas cópias ficam guardadas, e o tamanho máximo de cada uma e de todas juntas.
const KEEP: usize = 25;
const ONE: usize = 8 << 20;
const ALL: usize = 32 << 20;
/// Quem copiou precisa entregar o conteúdo neste tempo.
const PATIENCE: Duration = Duration::from_millis(1500);
/// Marca que os programas de senha põem no que é secreto.
const SECRET: &str = "x-kde-passwordManagerHint";
/// Marca do que saiu daqui, para não ler de volta a própria cópia.
const OWN: &str = "application/x-wind-historico";
/// Nomes do mesmo texto simples.
const TEXT: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
/// O que mais é guardado, para colar igual ao original.
const RICH: [&str; 4] = ["text/html", "text/uri-list", "x-special/gnome-copied-files", "image/png"];

/// Uma captura nossa: em vez da imagem, o caminho do arquivo, que só é lido na hora de colar.
const FILE: &str = "wind/arquivo";
const PNG: &str = "image/png";

/// Uma cópia, em todos os formatos em que ela foi oferecida.
#[derive(PartialEq, Debug, Default)]
pub struct Clip(Vec<(String, Vec<u8>)>);

impl Clip {
    fn get(&self, kind: &str) -> Option<&[u8]> {
        self.0.iter().find(|p| p.0 == kind).map(|p| &p.1[..])
    }

    fn file(&self) -> Option<PathBuf> {
        self.get(FILE).map(|p| PathBuf::from(OsStr::from_bytes(p)))
    }

    /// O arquivo de uma captura pode ter sido apagado depois.
    fn alive(&self) -> bool {
        self.file().is_none_or(|p| p.is_file())
    }

    /// Entrega um formato para quem está colando.
    fn write(&self, kind: &str, mut to: std::fs::File) -> std::io::Result<()> {
        match (self.get(kind), self.file()) {
            (Some(d), _) => to.write_all(d),
            (None, Some(p)) if kind == PNG => std::io::copy(&mut std::fs::File::open(p)?, &mut to).map(drop),
            _ => Ok(()),
        }
    }

    fn size(&self) -> usize {
        self.0.iter().map(|p| p.1.len()).sum()
    }

    /// Texto para mostrar na lista, sem linhas vazias nem espaços sobrando.
    fn preview(&self) -> Option<String> {
        let text = String::from_utf8_lossy(self.get(TEXT[0])?).into_owned();
        let lines = text.lines().map(str::trim).filter(|l| !l.is_empty()).take(3);
        let short: String = lines.collect::<Vec<_>>().join("\n").chars().take(240).collect();
        (!short.is_empty()).then_some(short)
    }
}

enum Ask {
    Use(Arc<Clip>),
    Stop,
}

// Conversa com o compositor, numa thread que dorme até alguém copiar algo.

struct State {
    conn: Connection,
    manager: ExtDataControlManagerV1,
    device: Option<ExtDataControlDeviceV1>,
    offers: Vec<(ExtDataControlOfferV1, Vec<String>)>,
    tx: async_channel::Sender<Clip>,
}

fn run(tx: async_channel::Sender<Clip>, inbox: Inbox<Ask>) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let manager: ExtDataControlManagerV1 = globals.bind(&qh, 1..=1, ())?;
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ())?;
    let device = manager.get_data_device(&seat, &qh, ());
    let mut st = State { conn: conn.clone(), manager, device: Some(device), offers: Vec::new(), tx };
    loop {
        queue.dispatch_pending(&mut st)?;
        let sent = wl::ready(queue.flush())?;
        let Some(read) = queue.prepare_read() else { continue };
        let mut fds = [read.connection_fd().as_raw_fd(), inbox.bell()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        if !sent {
            fds[0].events |= libc::POLLOUT;
        }
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            continue;
        }
        if fds[0].revents & !libc::POLLOUT != 0 {
            wl::ready(read.read())?;
        } else {
            drop(read);
        }
        if fds[1].revents != 0 {
            for a in inbox.take() {
                match a {
                    Ask::Stop => return Ok(()),
                    Ask::Use(clip) => {
                        let s = st.manager.create_data_source(&qh, clip.clone());
                        s.offer(OWN.into());
                        for (kind, _) in &clip.0 {
                            s.offer(if kind == FILE { PNG } else { kind }.into());
                            if kind == TEXT[0] {
                                TEXT[1..].iter().for_each(|t| s.offer(t.to_string()));
                            }
                        }
                        if let Some(d) = &st.device {
                            d.set_selection(Some(&s));
                        }
                    }
                }
            }
        }
    }
}

impl State {
    fn read(&self, o: &ExtDataControlOfferV1, kinds: &[String]) -> Option<Clip> {
        if kinds.iter().any(|k| k == SECRET || k == OWN) {
            return None;
        }
        let mut clip = Clip::default();
        if let Some(k) = TEXT.iter().find(|t| kinds.iter().any(|k| k == *t)) {
            clip.0.push((TEXT[0].into(), self.receive(o, k)?));
        }
        for k in RICH.iter().filter(|r| kinds.iter().any(|k| k == *r)) {
            if let Some(d) = self.receive(o, k) {
                clip.0.push((k.to_string(), d));
            }
        }
        (clip.size() > 0 && clip.size() <= ONE).then_some(clip)
    }

    fn receive(&self, o: &ExtDataControlOfferV1, kind: &str) -> Option<Vec<u8>> {
        let mut ends = [0; 2];
        if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } < 0 {
            return None;
        }
        let (from, to) = unsafe { (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) };
        // Quem escreve não espera um cano que não bloqueia.
        unsafe { libc::fcntl(to.as_raw_fd(), libc::F_SETFL, 0) };
        o.receive(kind.into(), to.as_fd());
        self.conn.flush().ok()?;
        drop(to);
        let (end, mut out, mut part) = (Instant::now() + PATIENCE, Vec::new(), vec![0u8; 64 << 10]);
        loop {
            let left = end.saturating_duration_since(Instant::now()).as_millis() as i32;
            let mut p = libc::pollfd { fd: from.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            if left == 0 || unsafe { libc::poll(&mut p, 1, left) } <= 0 {
                return None;
            }
            match unsafe { libc::read(from.as_raw_fd(), part.as_mut_ptr().cast(), part.len()) } {
                0 => return Some(out),
                n if n > 0 => out.extend_from_slice(&part[..n as usize]),
                _ => return None,
            }
            if out.len() > ONE {
                return None;
            }
        }
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for State {
    fn event(st: &mut Self, _: &ExtDataControlDeviceV1, ev: device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            device::Event::DataOffer { id } => st.offers.push((id, Vec::new())),
            device::Event::Selection { id: Some(id) } => {
                if let Some(i) = st.offers.iter().position(|o| o.0 == id) {
                    let (o, kinds) = st.offers.remove(i);
                    if let Some(clip) = st.read(&o, &kinds) {
                        let _ = st.tx.try_send(clip);
                    }
                    o.destroy();
                }
            }
            // A seleção com o mouse muda o tempo todo e não é uma cópia de verdade.
            device::Event::PrimarySelection { id: Some(id) } => {
                st.offers.retain(|o| o.0 != id);
                id.destroy();
            }
            device::Event::Finished => {
                if let Some(d) = st.device.take() {
                    d.destroy();
                }
            }
            _ => {}
        }
    }
    event_created_child!(State, ExtDataControlDeviceV1, [
        device::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ExtDataControlOfferV1, ()> for State {
    fn event(st: &mut Self, o: &ExtDataControlOfferV1, ev: offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let (offer::Event::Offer { mime_type }, Some(x)) = (ev, st.offers.iter_mut().find(|x| x.0.id() == o.id())) {
            x.1.push(mime_type);
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, Arc<Clip>> for State {
    fn event(_: &mut Self, s: &ExtDataControlSourceV1, ev: source::Event, clip: &Arc<Clip>, _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            source::Event::Send { mime_type, fd } => {
                let kind = if TEXT.contains(&mime_type.as_str()) { TEXT[0].to_string() } else { mime_type };
                let clip = clip.clone();
                // Quem cola pode ler devagar: não segura a thread.
                std::thread::spawn(move || {
                    let _ = clip.write(&kind, fd.into());
                });
            }
            source::Event::Cancelled => s.destroy(),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: ExtDataControlManagerV1);

/// Põe a cópia nova no começo, sem repetir, e solta as mais antigas quando passa do limite.
fn add(list: &mut Vec<Arc<Clip>>, clip: Clip) {
    let same = list.iter().position(|c| **c == clip);
    let clip = same.map(|i| list.remove(i)).unwrap_or_else(|| Arc::new(clip));
    list.insert(0, clip);
    list.truncate(KEEP);
    while list.len() > 1 && list.iter().map(|c| c.size()).sum::<usize>() > ALL {
        list.pop();
    }
}

mod imp {
    use super::*;

    /// O arquivo de uma captura, oferecido como imagem.
    #[derive(Default)]
    pub struct Content(pub RefCell<PathBuf>);

    #[glib::object_subclass]
    impl ObjectSubclass for Content {
        const NAME: &'static str = "WindPictureFile";
        type Type = super::Content;
        type ParentType = gdk::ContentProvider;
    }

    impl ObjectImpl for Content {}

    impl ContentProviderImpl for Content {
        fn formats(&self) -> gdk::ContentFormats {
            gdk::ContentFormats::new(&[PNG])
        }

        fn write_mime_type_future(
            &self,
            _: &str,
            to: &gio::OutputStream,
            io: glib::Priority,
        ) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            let (file, to) = (gio::File::for_path(&*self.0.borrow()), to.clone());
            Box::pin(async move {
                let from = file.read_future(io).await?;
                to.splice_future(&from, gio::OutputStreamSpliceFlags::CLOSE_SOURCE, io).await.map(drop)
            })
        }
    }
}

glib::wrapper! {
    pub struct Content(ObjectSubclass<imp::Content>) @extends gdk::ContentProvider;
}

// Janela.

pub struct Clips {
    app: gtk::Application,
    config: Config,
    list: RefCell<Vec<Arc<Clip>>>,
    inbox: RefCell<Option<Inbox<Ask>>>,
    window: RefCell<Option<Window>>,
    round: Cell<u32>,
}

#[derive(Clone)]
struct Window {
    popup: Popup,
    rows: gtk::Box,
    empty: gtk::Label,
    clear: gtk::Button,
    turn_on: gtk::Button,
}

impl Clips {
    pub fn new(app: &gtk::Application, config: Config) -> Rc<Self> {
        let me = Rc::new(Clips {
            app: app.clone(),
            config,
            list: RefCell::default(),
            inbox: RefCell::default(),
            window: RefCell::default(),
            round: Cell::default(),
        });
        me.apply();
        me
    }

    /// Liga ou desliga conforme a preferência. Desligar esquece tudo.
    pub fn apply(self: &Rc<Self>) {
        let on = self.config.get().clips;
        if on == self.inbox.borrow().is_some() {
            return;
        }
        if let Some(i) = self.inbox.take() {
            i.send(Ask::Stop);
            self.list.borrow_mut().clear();
            return self.fill();
        }
        let Ok(inbox) = Inbox::new() else { return };
        let (tx, rx) = async_channel::unbounded();
        let i = inbox.clone();
        std::thread::spawn(move || {
            if let Err(e) = run(tx, i) {
                eprintln!("wind-shell: histórico do copiar e colar: {e}");
            }
        });
        *self.inbox.borrow_mut() = Some(inbox);
        let me = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(clip) = rx.recv().await {
                let Some(me) = me.upgrade() else { break };
                if me.inbox.borrow().is_some() {
                    add(&mut me.list.borrow_mut(), clip);
                    me.fill();
                }
            }
        });
    }

    /// Copia uma captura de tela. Com o histórico ligado ela entra na lista; desligado, só fica pronta para colar.
    pub fn picture(self: &Rc<Self>, path: &Path) {
        if let Some(i) = &*self.inbox.borrow() {
            let clip = Clip(vec![(FILE.into(), path.as_os_str().as_bytes().to_vec())]);
            let list = &mut *self.list.borrow_mut();
            add(list, clip);
            i.send(Ask::Use(list[0].clone()));
        } else if let Some(d) = gdk::Display::default() {
            let content: Content = glib::Object::new();
            content.imp().0.replace(path.to_path_buf());
            let _ = d.clipboard().set_content(Some(&content));
        }
        self.fill();
    }

    pub fn toggle(self: &Rc<Self>) {
        let w = self.window();
        if !w.popup.is_open() {
            self.fill_now(&w);
        }
        w.popup.toggle();
    }

    fn window(self: &Rc<Self>) -> Window {
        if let Some(w) = &*self.window.borrow() {
            return w.clone();
        }
        let popup = Popup::new(&self.app, "wind-copiar", ui::Spot::Middle);
        popup.panel.add_css_class("notices");
        popup.panel.set_size_request(px(460), -1);
        let head = gtk::Box::builder().css_classes(["notices-head"]).build();
        let title = ui::label(tr("Copiar e colar"), "notices-title");
        title.set_hexpand(true);
        head.append(&title);
        let clear = gtk::Button::builder().label(tr("Limpar")).css_classes(["text-button"]).build();
        head.append(&clear);
        popup.panel.append(&head);
        let rows = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(9)).build();
        let height = ui::screen().map_or(1080, |s| s.1);
        popup.panel.append(
            &gtk::ScrolledWindow::builder()
                .child(&rows)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height((height as f64 * 0.55) as i32)
                .build(),
        );
        let empty = gtk::Label::builder().css_classes(["empty"]).justify(gtk::Justification::Center).wrap(true).max_width_chars(1).build();
        popup.panel.append(&empty);
        let turn_on = gtk::Button::builder().label(tr("Ligar")).css_classes(["pill-button", "strong"]).halign(gtk::Align::Center).build();
        turn_on.set_margin_bottom(px(14));
        popup.panel.append(&turn_on);

        let me = Rc::downgrade(self);
        clear.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                me.list.borrow_mut().clear();
                me.fill();
            }
        });
        let me = Rc::downgrade(self);
        turn_on.connect_clicked(move |_| {
            if let Some(me) = me.upgrade() {
                crate::config::save("copiar", "historico", "true");
                me.config.reload();
                me.apply();
                me.fill();
            }
        });
        let w = Window { popup, rows, empty, clear, turn_on };
        let r = w.rows.clone();
        w.popup.on_change(move |open| {
            if !open {
                ui::clear(&r);
            }
        });
        *self.window.borrow_mut() = Some(w.clone());
        w
    }

    /// Refaz a lista, se ela estiver na tela.
    fn fill(self: &Rc<Self>) {
        let w = self.window.borrow().clone();
        if let Some(w) = w.filter(|w| w.popup.is_open()) {
            self.fill_now(&w);
        }
    }

    fn fill_now(self: &Rc<Self>, w: &Window) {
        ui::clear(&w.rows);
        let on = self.inbox.borrow().is_some();
        self.list.borrow_mut().retain(|c| c.alive());
        let list = self.list.borrow().clone();
        w.clear.set_visible(!list.is_empty());
        w.turn_on.set_visible(!on);
        w.empty.set_visible(list.is_empty());
        w.empty.set_label(if on {
            tr("Nada copiado ainda")
        } else {
            tr("O histórico está desligado.\nLigado, ele guarda na memória o que você copiar e esquece tudo ao sair.")
        });
        let mut first = None;
        for clip in list {
            let (row, button) = self.row(clip);
            w.rows.append(&row);
            first.get_or_insert(button);
        }
        let focus = first.unwrap_or_else(|| w.turn_on.clone());
        // Depois de a janela aparecer.
        self.round.set(self.round.get() + 1);
        glib::idle_add_local_once(move || {
            focus.grab_focus();
        });
    }

    fn row(self: &Rc<Self>, clip: Arc<Clip>) -> (gtk::Overlay, gtk::Button) {
        let line = gtk::Box::builder().spacing(px(14)).build();
        let image = clip.get(PNG).map(glib::Bytes::from);
        let name = match (clip.preview(), image.is_some() || clip.file().is_some()) {
            (Some(text), _) => {
                line.append(&Icon::new(if clip.get("text/uri-list").is_some() { "folder" } else { "text" }, px(20)));
                let l = gtk::Label::builder().label(&text).css_classes(["clip-text"]).xalign(0.0).hexpand(true).wrap(true).build();
                l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
                l.set_ellipsize(gtk::pango::EllipsizeMode::End);
                l.set_lines(3);
                l.set_max_width_chars(1);
                line.append(&l);
                text
            }
            (None, true) => {
                line.append(&Icon::new("capture", px(20)));
                let p = gtk::Picture::builder().content_fit(gtk::ContentFit::ScaleDown).halign(gtk::Align::Start).hexpand(true).build();
                p.set_can_shrink(false);
                p.set_height_request(px(40));
                let high = px(110);
                line.append(&p);
                let file = clip.file();
                let weak = p.downgrade();
                glib::spawn_future_local(async move {
                    let read = move || {
                        let t = match (image, file) {
                            (Some(b), _) => gdk::Texture::from_bytes(&b).ok()?,
                            (_, f) => gdk::Texture::from_filename(f?).ok()?,
                        };
                        Some(crate::images::fit_row(t, high))
                    };
                    let t = gio::spawn_blocking(read).await;
                    if let (Ok(Some(t)), Some(p)) = (t, weak.upgrade()) {
                        p.set_paintable(Some(&t));
                    }
                });
                tr("Imagem").into()
            }
            _ => {
                line.append(&Icon::new("app", px(20)));
                line.append(&ui::label(tr("Conteúdo de aplicativo"), "clip-text"));
                tr("Conteúdo de aplicativo").into()
            }
        };
        let button = gtk::Button::builder().child(&line).css_classes(["clip"]).build();
        button.update_property(&[gtk::accessible::Property::Label(&name)]);
        let (me, c) = (Rc::downgrade(self), clip.clone());
        button.connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            if let Some(i) = &*me.inbox.borrow() {
                i.send(Ask::Use(c.clone()));
            }
            // O que se usou por último fica em cima.
            let mut list = me.list.borrow_mut();
            if let Some(at) = list.iter().position(|x| Arc::ptr_eq(x, &c)) {
                list[..=at].rotate_right(1);
            }
            drop(list);
            if let Some(w) = &*me.window.borrow() {
                w.popup.close();
            }
        });
        let me = Rc::downgrade(self);
        let forget = Rc::new(move || {
            if let Some(me) = me.upgrade() {
                me.list.borrow_mut().retain(|c| !Arc::ptr_eq(c, &clip));
                me.fill();
            }
        });
        let keys = gtk::EventControllerKey::new();
        let f = forget.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Delete {
                f();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        button.add_controller(keys);
        let row = gtk::Overlay::builder().child(&button).css_classes(["clip-row"]).build();
        let x = ui::icon_button("close", px(14), tr("Tirar da lista"), "clip-close");
        x.set_halign(gtk::Align::End);
        x.set_valign(gtk::Align::Start);
        x.set_focusable(false);
        x.connect_clicked(move |_| forget());
        row.add_overlay(&x);
        (row, button)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Clip {
        Clip(vec![(TEXT[0].into(), t.into())])
    }

    #[test]
    fn lista_sem_repetir_e_com_limite() {
        let mut l = Vec::new();
        for i in 0..KEEP + 5 {
            add(&mut l, text(&i.to_string()));
        }
        assert_eq!(l.len(), KEEP);
        add(&mut l, text("10"));
        assert_eq!((l.len(), l[0].preview().unwrap()), (KEEP, "10".into()));
        assert_eq!(l.iter().filter(|c| c.preview().as_deref() == Some("10")).count(), 1);
        for i in 0..6u8 {
            add(&mut l, Clip(vec![("image/png".into(), vec![i; ONE])]));
        }
        assert_eq!(l.len(), ALL / ONE);
    }

    #[test]
    fn captura_apagada_sai_da_lista() {
        let file = std::env::temp_dir().join(format!("wind-copia-{}.png", std::process::id()));
        std::fs::write(&file, "png").unwrap();
        let c = Clip(vec![(FILE.into(), file.as_os_str().as_bytes().to_vec())]);
        assert!(c.alive() && c.size() < 200 && c.preview().is_none());
        std::fs::remove_file(&file).unwrap();
        assert!(!c.alive() && text("oi").alive());
    }

    #[test]
    fn previa_curta() {
        assert_eq!(text("\n  um \n\n dois\ntres\nquatro").preview().unwrap(), "um\ndois\ntres");
        assert_eq!(text(" \n ").preview(), None);
    }
}
