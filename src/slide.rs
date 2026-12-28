//! A troca de área de trabalho com movimento: a área antiga desliza para fora e a nova já está embaixo.
//!
//! Uma foto da tela cobre a área livre, o compositor troca de área por baixo dela e a foto sai para o lado. Quem move
//! a foto é o próprio compositor, sem redesenhar nada. Abre uma conexão só para isso e fecha quando termina: fora da
//! troca nada fica rodando nem ocupando memória.

use crate::config::Side;
use crate::wl;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_output, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_subcompositor, wl_subsurface,
    wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_image_capture_source_v1::ExtImageCaptureSourceV1,
    ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 as Sources,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1},
};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self as layer, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

/// Quanto dura o movimento.
const TIME: Duration = Duration::from_millis(340);
/// O que a foto pode demorar. Passou disso, a troca acontece sem movimento.
const PATIENCE: Duration = Duration::from_millis(220);

/// Muda a cada troca, para uma nova interromper a que ainda está na tela.
static ROUND: AtomicU32 = AtomicU32::new(0);
/// Trocas na tela agora.
static RUNNING: AtomicU32 = AtomicU32::new(0);

/// Troca para `area`. `forward`: a nova está depois da atual.
pub fn go(area: wl::Area, forward: bool, side: Side) {
    let mine = ROUND.fetch_add(1, Relaxed) + 1;
    // Trocas seguidas: vai direto, sem fazer fila.
    if RUNNING.load(Relaxed) > 0 {
        return area.activate();
    }
    RUNNING.fetch_add(1, Relaxed);
    std::thread::spawn(move || {
        let mut done = false;
        if let Err(e) = run(&area, forward, side, mine, &mut done) {
            eprintln!("wind-shell: troca de área sem movimento: {e}");
        }
        if !done {
            area.activate();
        }
        RUNNING.fetch_sub(1, Relaxed);
    });
}

/// Rápido no começo e macio no fim.
fn curve(t: f64) -> f64 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// O que ainda se vê de uma foto de `w` pontos que já andou `gone` deles: onde começa na tela, onde começa nela e a
/// largura. Nada passa da borda, para não aparecer no monitor ao lado.
fn part(w: i32, gone: i32, forward: bool) -> (i32, i32, i32) {
    let gone = gone.clamp(0, w);
    if forward { (0, gone, w - gone) } else { (gone, 0, w - gone) }
}

#[derive(Default)]
struct Screen {
    output: Option<wl_output::WlOutput>,
    session: Option<ExtImageCopyCaptureSessionV1>,
    pixels: (i32, i32),
    turned: bool,
    good: bool,
    buffer: Option<wl_buffer::WlBuffer>,
    /// A foto chegou, ou não vai chegar.
    done: bool,
    ready: bool,
    /// Tamanho da área livre, em pontos.
    room: (i32, i32),
    surface: Option<wl_surface::WlSurface>,
    photo: Option<(wl_surface::WlSurface, wl_subsurface::WlSubsurface, WpViewport)>,
    layer: Option<ZwlrLayerSurfaceV1>,
}

struct State {
    shm: wl_shm::WlShm,
    screens: Vec<Screen>,
    /// Quadros prontos para o próximo passo.
    beat: bool,
    configured: usize,
}

fn run(area: &wl::Area, forward: bool, side: Side, mine: u32, done: &mut bool) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let sources: Sources = globals.bind(&qh, 1..=1, ())?;
    let captures: ExtImageCopyCaptureManagerV1 = globals.bind(&qh, 1..=1, ())?;
    let maker: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let joiner: wl_subcompositor::WlSubcompositor = globals.bind(&qh, 1..=1, ())?;
    let views: WpViewporter = globals.bind(&qh, 1..=1, ())?;
    let shell: ZwlrLayerShellV1 = globals.bind(&qh, 1..=4, ())?;
    let mut st = State { shm: globals.bind(&qh, 1..=1, ())?, screens: Vec::new(), beat: false, configured: 0 };

    let names: Vec<u32> = globals.contents().with_list(|l| l.iter().filter(|g| g.interface == "wl_output").map(|g| g.name).collect());
    for (i, name) in names.into_iter().enumerate() {
        let output: wl_output::WlOutput = globals.registry().bind(name, 1, &qh, i);
        let source = sources.create_source(&output, &qh, ());
        let session = captures.create_session(&source, Options::empty(), &qh, i);
        source.destroy();
        st.screens.push(Screen { output: Some(output), session: Some(session), ..Default::default() });
    }
    let end = Instant::now() + PATIENCE;
    while st.screens.iter().any(|s| !s.done) {
        if !wait(&mut queue, &mut st, end)? {
            return Err("a foto da tela demorou".into());
        }
    }

    // A foto cobre a área livre, no lugar exato de onde saiu.
    let clear = clear_pixel(&st.shm, &qh)?;
    let mut waiting = 0;
    for (i, s) in st.screens.iter_mut().enumerate().filter(|(_, s)| s.ready && !s.turned) {
        let surface = maker.create_surface(&qh, ());
        let l = shell.get_layer_surface(&surface, s.output.as_ref(), Layer::Top, "wind-troca".into(), &qh, i);
        l.set_anchor(Anchor::all());
        l.set_exclusive_zone(0);
        l.set_keyboard_interactivity(KeyboardInteractivity::None);
        let none = maker.create_region(&qh, ());
        surface.set_input_region(Some(&none));
        surface.commit();
        let photo = maker.create_surface(&qh, ());
        photo.set_input_region(Some(&none));
        none.destroy();
        let sub = joiner.get_subsurface(&photo, &surface, &qh, ());
        let view = views.get_viewport(&photo, &qh, ());
        s.photo = Some((photo, sub, view));
        s.layer = Some(l);
        s.surface = Some(surface);
        waiting += 1;
    }
    if waiting == 0 {
        return Err("nenhuma tela para mostrar".into());
    }
    while st.configured < waiting {
        if !wait(&mut queue, &mut st, end + PATIENCE)? {
            return Err("o compositor não respondeu".into());
        }
    }
    for s in &st.screens {
        if let (Some(surface), Some((photo, _, _))) = (&s.surface, &s.photo) {
            photo.attach(s.buffer.as_ref(), 0, 0);
            photo.damage_buffer(0, 0, i32::MAX, i32::MAX);
            surface.attach(Some(&clear), 0, 0);
            surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
            s.put(0.0, forward, side);
        }
    }
    st.next(&qh);
    if !wait_beat(&mut queue, &mut st)? {
        return Err("a foto não apareceu".into());
    }

    // Já com a foto na tela, a troca por baixo não aparece.
    area.activate();
    *done = true;
    let start = Instant::now();
    loop {
        let t = start.elapsed().as_secs_f64() / TIME.as_secs_f64();
        if t >= 1.0 || ROUND.load(Relaxed) != mine {
            return Ok(());
        }
        st.screens.iter().for_each(|s| s.put(curve(t), forward, side));
        st.next(&qh);
        // Uma tela que apagou não pede mais quadros.
        if !wait_beat(&mut queue, &mut st)? {
            return Ok(());
        }
    }
}

/// Espera o compositor pedir o próximo quadro.
fn wait_beat(queue: &mut EventQueue<State>, st: &mut State) -> Result<bool, Box<dyn std::error::Error>> {
    let end = Instant::now() + PATIENCE;
    while !st.beat {
        if !wait(queue, st, end)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn wait(queue: &mut EventQueue<State>, st: &mut State, end: Instant) -> Result<bool, Box<dyn std::error::Error>> {
    queue.dispatch_pending(st)?;
    wl::ready(queue.flush())?;
    let left = end.saturating_duration_since(Instant::now()).as_millis() as i32;
    let Some(read) = queue.prepare_read() else { return Ok(true) };
    let mut fd = libc::pollfd { fd: read.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
    if left == 0 || unsafe { libc::poll(&mut fd, 1, left) } == 0 {
        return Ok(false);
    }
    wl::ready(read.read())?;
    queue.dispatch_pending(st)?;
    Ok(true)
}

fn memory(bytes: i64) -> std::io::Result<OwnedFd> {
    let raw = unsafe { libc::memfd_create(c"wind-troca".as_ptr(), libc::MFD_CLOEXEC) };
    if raw < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    match unsafe { libc::ftruncate(fd.as_raw_fd(), bytes) } {
        0 => Ok(fd),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// Um ponto transparente, para a superfície que segura a foto.
fn clear_pixel(shm: &wl_shm::WlShm, qh: &QueueHandle<State>) -> std::io::Result<wl_buffer::WlBuffer> {
    let fd = memory(4)?;
    let pool = shm.create_pool(fd.as_fd(), 4, qh, ());
    let buffer = pool.create_buffer(0, 1, 1, 4, wl_shm::Format::Argb8888, qh, ());
    pool.destroy();
    Ok(buffer)
}

impl Screen {
    /// O compositor disse o tamanho: reserva a memória e pede a foto.
    fn ask(&mut self, i: usize, shm: &wl_shm::WlShm, qh: &QueueHandle<State>) {
        let (w, h) = self.pixels;
        if self.buffer.is_some() {
            return;
        }
        let bytes = i64::from(w) * i64::from(h) * 4;
        let fd = memory(bytes).ok().filter(|_| self.good && w > 0 && h > 0 && bytes < i64::from(i32::MAX));
        let (Some(session), Some(fd)) = (&self.session, fd) else {
            self.done = true;
            return;
        };
        let pool = shm.create_pool(fd.as_fd(), bytes as i32, qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, qh, ());
        pool.destroy();
        let f = session.create_frame(qh, i);
        f.attach_buffer(&buffer);
        f.damage_buffer(0, 0, w, h);
        f.capture();
        self.buffer = Some(buffer);
    }

    /// Põe a foto no ponto do caminho em que ela está, de 0 a 1.
    fn put(&self, at: f64, forward: bool, side: Side) {
        let (Some(surface), Some((photo, sub, view))) = (&self.surface, &self.photo) else { return };
        let ((w, h), (pw, ph)) = (self.room, (self.pixels.0 as f64, self.pixels.1 as f64));
        let (x, from, width) = part(w, (w as f64 * at) as i32, forward);
        if width < 1 || h < 1 {
            return;
        }
        // A dock guarda o lugar dela em um lado só; no outro a área livre tem o tamanho da tela, que dá a escala.
        let k = if side.vertical() { ph / h as f64 } else { pw / w as f64 };
        let left = if side == Side::Left { pw - w as f64 * k } else { 0.0 };
        let top = if side == Side::Top { ph - h as f64 * k } else { 0.0 };
        let (sx, sw) = (left + from as f64 * k, width as f64 * k);
        view.set_source(sx.max(0.0), top.max(0.0), sw.min(pw - sx.max(0.0)), (h as f64 * k).min(ph - top.max(0.0)));
        view.set_destination(width, h);
        sub.set_position(x, 0);
        photo.commit();
        surface.commit();
    }
}

impl State {
    /// Pede para saber do próximo quadro, na primeira tela que está mostrando a foto.
    fn next(&mut self, qh: &QueueHandle<Self>) {
        self.beat = false;
        let showing = self.screens.iter().find_map(|s| s.surface.as_ref().zip(s.photo.as_ref()));
        if let Some((surface, (photo, _, _))) = showing {
            // O pedido vai na foto: o que está atrás dela o compositor considera escondido.
            photo.frame(qh, ());
            photo.commit();
            surface.commit();
        }
    }
}

impl Dispatch<wl_output::WlOutput, usize> for State {
    fn event(st: &mut Self, _: &wl_output::WlOutput, ev: wl_output::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let (wl_output::Event::Geometry { transform, .. }, Some(s)) = (ev, st.screens.get_mut(*i)) {
            s.turned = transform != WEnum::Value(wl_output::Transform::Normal);
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, usize> for State {
    fn event(st: &mut Self, _: &ExtImageCopyCaptureSessionV1, ev: session::Event, i: &usize, _: &Connection, qh: &QueueHandle<Self>) {
        let State { screens, shm, .. } = st;
        let Some(s) = screens.get_mut(*i) else { return };
        match ev {
            session::Event::BufferSize { width, height } if s.buffer.is_none() => s.pixels = (width as i32, height as i32),
            session::Event::ShmFormat { format: WEnum::Value(wl_shm::Format::Xrgb8888) } => s.good = true,
            session::Event::Done => s.ask(*i, shm, qh),
            session::Event::Stopped => s.done = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, usize> for State {
    fn event(st: &mut Self, f: &ExtImageCopyCaptureFrameV1, ev: frame::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let s = &mut st.screens[*i];
        match ev {
            frame::Event::Ready => s.ready = true,
            frame::Event::Failed { .. } => {}
            _ => return,
        }
        s.done = true;
        f.destroy();
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, usize> for State {
    fn event(st: &mut Self, l: &ZwlrLayerSurfaceV1, ev: layer::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let s = &mut st.screens[*i];
        match ev {
            layer::Event::Configure { serial, width, height } => {
                l.ack_configure(serial);
                if s.room == (0, 0) {
                    st.configured += 1;
                }
                s.room = (width as i32, height as i32);
            }
            layer::Event::Closed => s.surface = None,
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for State {
    fn event(st: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        st.beat = true;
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

delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: wl_compositor::WlCompositor);
delegate_noop!(State: wl_subcompositor::WlSubcompositor);
delegate_noop!(State: wl_subsurface::WlSubsurface);
delegate_noop!(State: wl_region::WlRegion);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: WpViewport);
delegate_noop!(State: Sources);
delegate_noop!(State: ExtImageCaptureSourceV1);
delegate_noop!(State: ExtImageCopyCaptureManagerV1);
delegate_noop!(State: ZwlrLayerShellV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_photo_never_leaves_its_screen() {
        for forward in [true, false] {
            for gone in [-5, 0, 300, 1920, 4000] {
                let (x, from, w) = part(1920, gone, forward);
                assert!(x >= 0 && x + w <= 1920 && from + w <= 1920, "{gone} {forward}");
            }
        }
        assert_eq!((part(1920, 0, true), part(1920, 500, true)), ((0, 0, 1920), (0, 500, 1420)));
        assert_eq!(part(1920, 500, false), (500, 0, 1420));
        assert_eq!((curve(0.0), curve(1.0)), (0.0, 1.0));
    }
}
