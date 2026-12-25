//! Conversa direta com o compositor, numa thread que dorme até chegar um evento:
//! lista de janelas abertas (para a dock), papel de parede e apagar a tela depois de um tempo parado.
//!
//! O papel de parede é entregue uma vez ao compositor e a memória é devolvida em seguida.

use gtk::glib::object::Cast;
use gtk::prelude::{TextureExt, TextureExtManual};
use gtk::{cairo, gdk};
use std::collections::HashMap;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::*;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self as idle, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self as layer, Anchor, ZwlrLayerSurfaceV1},
};
use wayland_protocols_wlr::output_power_management::v1::client::{
    zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1,
    zwlr_output_power_v1::{self as output_power, ZwlrOutputPowerV1},
};

#[derive(Clone)]
pub struct Window {
    pub app_id: String,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
    pub fullscreen: bool,
    handle: ZwlrForeignToplevelHandleV1,
    seat: Option<wl_seat::WlSeat>,
    conn: Connection,
}

impl Window {
    pub fn activate(&self) {
        if let Some(seat) = &self.seat {
            self.handle.unset_minimized();
            self.handle.activate(seat);
            let _ = self.conn.flush();
        }
    }
    pub fn minimize(&self) {
        self.handle.set_minimized();
        let _ = self.conn.flush();
    }
    pub fn close(&self) {
        self.handle.close();
        let _ = self.conn.flush();
    }
}

pub enum Event {
    Changed(u32, Window),
    Closed(u32),
}

struct Pending {
    app_id: String,
    title: String,
    active: bool,
    minimized: bool,
    fullscreen: bool,
}

struct Output {
    output: wl_output::WlOutput,
    mode: (i32, i32),
    rotated: bool,
    ready: bool,
    surface: Option<(wl_surface::WlSurface, ZwlrLayerSurfaceV1, Option<WpViewport>)>,
    size: (u32, u32),
    drawn: (i32, i32, u32, u32),
}

struct State {
    conn: Connection,
    tx: async_channel::Sender<Event>,
    windows: HashMap<u32, Pending>,
    seat: Option<wl_seat::WlSeat>,
    outputs: HashMap<u32, Output>,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    layers: Option<ZwlrLayerShellV1>,
    viewporter: Option<WpViewporter>,
    wallpaper: PathBuf,
    idle: Option<(ExtIdleNotifierV1, ZwlrOutputPowerManagerV1)>,
    idle_ms: u32,
    /// Pedidos de aplicativos para manter a tela acesa.
    awake: Arc<AtomicU32>,
    dark: Vec<ZwlrOutputPowerV1>,
}

/// `blank_minutes` 0 nunca apaga a tela. `awake` acima de zero também a mantém acesa.
pub fn start(wallpaper: PathBuf, blank_minutes: u32, awake: Arc<AtomicU32>) -> async_channel::Receiver<Event> {
    let (tx, rx) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("wind-wayland".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            if let Err(e) = run(wallpaper, blank_minutes, awake, tx) {
                eprintln!("wind-shell: conexão com o compositor encerrada: {e}");
            }
        })
        .expect("thread do Wayland");
    rx
}

fn run(
    wallpaper: PathBuf,
    blank_minutes: u32,
    awake: Arc<AtomicU32>,
    tx: async_channel::Sender<Event>,
) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let mut st = State {
        conn: conn.clone(),
        tx,
        windows: HashMap::new(),
        seat: globals.bind(&qh, 1..=5, ()).ok(),
        outputs: HashMap::new(),
        compositor: globals.bind(&qh, 4..=5, ()).ok(),
        shm: globals.bind(&qh, 1..=1, ()).ok(),
        layers: globals.bind(&qh, 1..=4, ()).ok(),
        viewporter: globals.bind(&qh, 1..=1, ()).ok(),
        wallpaper,
        idle: globals.bind(&qh, 1..=1, ()).ok().zip(globals.bind(&qh, 1..=1, ()).ok()),
        // WIND_APAGAR_MS existe para os testes não esperarem minutos.
        idle_ms: std::env::var("WIND_APAGAR_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(blank_minutes * 60_000),
        awake,
        dark: Vec::new(),
    };
    let _manager: Option<ZwlrForeignToplevelManagerV1> = globals.bind(&qh, 1..=3, ()).ok();
    if _manager.is_none() {
        eprintln!("wind-shell: este compositor não informa as janelas abertas");
    }
    for g in globals.contents().clone_list() {
        if g.interface == "wl_output" {
            st.add_output(globals.registry(), g.name, g.version, &qh);
        }
    }
    // Se a interface caiu com a tela apagada, acende agora.
    st.power_on(&qh);
    st.watch_idle(&qh);
    loop {
        queue.blocking_dispatch(&mut st)?;
    }
}

impl State {
    fn add_output(&mut self, reg: &wl_registry::WlRegistry, name: u32, version: u32, qh: &QueueHandle<Self>) {
        let output = reg.bind::<wl_output::WlOutput, _, _>(name, version.min(4), qh, name);
        self.outputs
            .insert(name, Output { output, mode: (0, 0), rotated: false, ready: false, surface: None, size: (0, 0), drawn: (0, 0, 0, 0) });
    }

    // Tela parada.

    fn watch_idle(&self, qh: &QueueHandle<Self>) {
        if let (Some((notifier, _)), Some(seat), true) = (&self.idle, &self.seat, self.idle_ms > 0) {
            // O compositor já desconta os aplicativos que pedem tela acesa pelo Wayland.
            notifier.get_idle_notification(self.idle_ms, seat, qh, ());
        }
    }

    fn power_off(&mut self, qh: &QueueHandle<Self>) {
        let Some((_, manager)) = &self.idle else { return };
        for o in self.outputs.values() {
            let p = manager.get_output_power(&o.output, qh, ());
            p.set_mode(output_power::Mode::Off);
            self.dark.push(p);
        }
    }

    fn power_on(&mut self, qh: &QueueHandle<Self>) {
        let Some((_, manager)) = &self.idle else { return };
        self.dark.drain(..).for_each(|p| p.destroy());
        for o in self.outputs.values() {
            let p = manager.get_output_power(&o.output, qh, ());
            p.set_mode(output_power::Mode::On);
            p.destroy();
        }
    }

    fn drop_surface(&mut self, name: u32) {
        if let Some((s, l, v)) = self.outputs.get_mut(&name).and_then(|o| o.surface.take()) {
            if let Some(v) = v {
                v.destroy();
            }
            l.destroy();
            s.destroy();
        }
    }

    fn ensure_surface(&mut self, name: u32, qh: &QueueHandle<Self>) {
        let (Some(comp), Some(layers), Some(o)) = (&self.compositor, &self.layers, self.outputs.get_mut(&name)) else { return };
        if o.surface.is_some() || !self.wallpaper.is_file() {
            return;
        }
        let surface = comp.create_surface(qh, ());
        // Região de entrada vazia: cliques no fundo continuam indo para o compositor.
        let region = comp.create_region(qh, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        let ls = layers.get_layer_surface(&surface, Some(&o.output), Layer::Background, "wind-wallpaper".into(), qh, name);
        ls.set_anchor(Anchor::all());
        ls.set_exclusive_zone(-1);
        let vp = self.viewporter.as_ref().map(|v| v.get_viewport(&surface, qh, ()));
        surface.commit();
        o.drawn = (0, 0, 0, 0);
        o.surface = Some((surface, ls, vp));
    }

    fn draw(&mut self, name: u32, qh: &QueueHandle<Self>) {
        let (Some(shm), Some(o)) = (&self.shm, self.outputs.get_mut(&name)) else { return };
        let Some((surface, _, viewport)) = &o.surface else { return };
        let (lw, lh) = o.size;
        if lw == 0 || lh == 0 {
            return;
        }
        let (mut w, mut h) = if o.rotated { (o.mode.1, o.mode.0) } else { o.mode };
        if viewport.is_none() || w <= 0 || h <= 0 {
            (w, h) = (lw as i32, lh as i32);
        }
        let want = (w, h, lw, lh);
        if o.drawn == want {
            return;
        }
        match render(&self.wallpaper, w, h) {
            Ok(fd) => {
                let pool = shm.create_pool(fd.as_fd(), w * h * 4, qh, ());
                let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, qh, ());
                pool.destroy();
                if let Some(v) = viewport {
                    v.set_destination(lw as i32, lh as i32);
                }
                surface.attach(Some(&buffer), 0, 0);
                surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
                surface.commit();
                o.drawn = want;
            }
            Err(e) => eprintln!("wind-shell: não consegui usar o papel de parede: {e}"),
        }
        // A imagem aberta ocupa dezenas de MB por um instante; devolve já ao sistema.
        unsafe { libc::malloc_trim(0) };
    }
}

/// Papel de parede escurecido, do tamanho da tela, para a tela de bloqueio.
pub fn dimmed(path: &Path, w: i32, h: i32, dim: f64) -> Result<gdk::Texture, Box<dyn std::error::Error>> {
    let src = open(path)?;
    let mut data = vec![0u8; w as usize * h as usize * 4];
    // Seguro: `data` tem exatamente w * h pontos e vive mais que o desenho.
    unsafe { paint(&src, data.as_mut_ptr(), w, h, dim)? };
    let bytes = gtk::glib::Bytes::from_owned(data);
    Ok(gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::B8g8r8x8, &bytes, w as usize * 4).upcast())
}

fn open(path: &Path) -> Result<cairo::ImageSurface, Box<dyn std::error::Error>> {
    // O GTK lê PNG, JPEG e TIFF por conta própria, sem abrir outro processo.
    let img = gdk::Texture::from_filename(path)?;
    let (iw, ih) = (img.width(), img.height());
    let mut data = vec![0u8; iw as usize * ih as usize * 4];
    img.download(&mut data, iw as usize * 4);
    drop(img);
    Ok(cairo::ImageSurface::create_for_data(data, cairo::Format::Rgb24, iw, ih, iw * 4)?)
}

/// Abre a imagem, corta para preencher a tela e grava em memória compartilhada.
fn render(path: &Path, w: i32, h: i32) -> Result<OwnedFd, Box<dyn std::error::Error>> {
    let src = open(path)?;
    let len = w as usize * h as usize * 4;
    let fd = unsafe {
        let raw = libc::memfd_create(c"wind-wallpaper".as_ptr(), libc::MFD_CLOEXEC);
        if raw < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        OwnedFd::from_raw_fd(raw)
    };
    unsafe {
        if libc::ftruncate(fd.as_raw_fd(), len as i64) != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let map = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0);
        if map == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error().into());
        }
        let drawn = paint(&src, map as *mut u8, w, h, 0.0);
        libc::munmap(map, len);
        drawn?;
    }
    Ok(fd)
}

/// Desenha a imagem centralizada, cobrindo toda a área de `w` por `h`.
unsafe fn paint(src: &cairo::ImageSurface, out: *mut u8, w: i32, h: i32, dim: f64) -> Result<(), cairo::Error> {
    let (iw, ih) = (src.width() as f64, src.height() as f64);
    let k = f64::max(w as f64 / iw, h as f64 / ih);
    // Rgb24 do cairo tem a mesma ordem de bytes que o Xrgb8888 do Wayland.
    let dst = unsafe { cairo::ImageSurface::create_for_data_unsafe(out, cairo::Format::Rgb24, w, h, w * 4)? };
    let cr = cairo::Context::new(&dst)?;
    cr.translate((w as f64 - iw * k) / 2.0, (h as f64 - ih * k) / 2.0);
    cr.scale(k, k);
    cr.set_source_surface(src, 0.0, 0.0)?;
    cr.source().set_filter(cairo::Filter::Good);
    cr.paint()?;
    if dim > 0.0 {
        cr.set_source_rgba(0.0, 0.0, 0.0, dim);
        cr.paint()?;
    }
    drop(cr);
    dst.finish();
    Ok(())
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        st: &mut Self,
        reg: &wl_registry::WlRegistry,
        ev: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match ev {
            wl_registry::Event::Global { name, interface, version } if interface == "wl_output" => {
                st.add_output(reg, name, version, qh);
            }
            wl_registry::Event::GlobalRemove { name } => {
                st.drop_surface(name);
                if let Some(o) = st.outputs.remove(&name)
                    && o.output.version() >= 3
                {
                    o.output.release();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, u32> for State {
    fn event(st: &mut Self, _: &wl_output::WlOutput, ev: wl_output::Event, name: &u32, _: &Connection, qh: &QueueHandle<Self>) {
        let Some(o) = st.outputs.get_mut(name) else { return };
        match ev {
            wl_output::Event::Mode { flags: WEnum::Value(f), width, height, .. } if f.contains(wl_output::Mode::Current) => {
                o.mode = (width, height);
            }
            wl_output::Event::Geometry { transform: WEnum::Value(t), .. } => {
                use wl_output::Transform as T;
                o.rotated = matches!(t, T::_90 | T::_270 | T::Flipped90 | T::Flipped270);
            }
            wl_output::Event::Done => {
                o.ready = true;
                st.ensure_surface(*name, qh);
                st.draw(*name, qh);
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, u32> for State {
    fn event(st: &mut Self, ls: &ZwlrLayerSurfaceV1, ev: layer::Event, name: &u32, _: &Connection, qh: &QueueHandle<Self>) {
        match ev {
            layer::Event::Configure { serial, width, height } => {
                ls.ack_configure(serial);
                if let Some(o) = st.outputs.get_mut(name) {
                    o.size = (width, height);
                }
                st.draw(*name, qh);
            }
            layer::Event::Closed => st.drop_surface(*name),
            _ => {}
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for State {
    fn event(st: &mut Self, n: &ExtIdleNotificationV1, ev: idle::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match ev {
            idle::Event::Idled => {
                let busy = st.windows.values().any(|w| w.fullscreen && !w.minimized) || st.awake.load(Ordering::Relaxed) > 0;
                if busy {
                    // Jogo ou vídeo em tela cheia: começa a contar de novo.
                    n.destroy();
                    st.watch_idle(qh);
                } else {
                    st.power_off(qh);
                }
            }
            idle::Event::Resumed => st.power_on(qh),
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputPowerV1, ()> for State {
    fn event(st: &mut Self, p: &ZwlrOutputPowerV1, ev: output_power::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let output_power::Event::Failed = ev {
            st.dark.retain(|d| d != p);
            p.destroy();
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for State {
    fn event(_: &mut Self, b: &wl_buffer::WlBuffer, ev: wl_buffer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = ev {
            b.destroy();
        }
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for State {
    fn event(st: &mut Self, _: &ZwlrForeignToplevelManagerV1, ev: manager::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let manager::Event::Toplevel { toplevel } = ev {
            st.windows.insert(
                toplevel.id().protocol_id(),
                Pending { app_id: String::new(), title: String::new(), active: false, minimized: false, fullscreen: false },
            );
        }
    }
    event_created_child!(State, ZwlrForeignToplevelManagerV1, [
        manager::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for State {
    fn event(st: &mut Self, h: &ZwlrForeignToplevelHandleV1, ev: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let id = h.id().protocol_id();
        let Some(p) = st.windows.get_mut(&id) else { return };
        match ev {
            handle::Event::AppId { app_id } => p.app_id = app_id,
            handle::Event::Title { title } => p.title = title,
            handle::Event::State { state } => {
                let has = |v: handle::State| state.chunks_exact(4).any(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]) == v as u32);
                p.active = has(handle::State::Activated);
                p.minimized = has(handle::State::Minimized);
                p.fullscreen = has(handle::State::Fullscreen);
            }
            handle::Event::Done => {
                let w = Window {
                    app_id: p.app_id.clone(),
                    title: p.title.clone(),
                    active: p.active,
                    minimized: p.minimized,
                    fullscreen: p.fullscreen,
                    handle: h.clone(),
                    seat: st.seat.clone(),
                    conn: st.conn.clone(),
                };
                let _ = st.tx.try_send(Event::Changed(id, w));
            }
            handle::Event::Closed => {
                st.windows.remove(&id);
                h.destroy();
                let _ = st.tx.try_send(Event::Closed(id));
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: wl_compositor::WlCompositor);
delegate_noop!(State: wl_region::WlRegion);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: ZwlrLayerShellV1);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: ExtIdleNotifierV1);
delegate_noop!(State: ZwlrOutputPowerManagerV1);
delegate_noop!(State: WpViewport);
