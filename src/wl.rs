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
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::*;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self as idle, ExtIdleNotificationV1},
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1,
    ext_workspace_handle_v1::{self as workspace, ExtWorkspaceHandleV1},
    ext_workspace_manager_v1::{self as workspaces, ExtWorkspaceManagerV1},
};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 as VirtualKeyboards,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 as VirtualKeyboard,
};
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
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as VirtualPointers,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as VirtualPointer,
};

#[derive(Clone)]
pub struct Window {
    pub app_id: String,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
    pub fullscreen: bool,
    pub maximized: bool,
    /// Nome do monitor em que ela está, como "eDP-1".
    pub output: String,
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

/// Uma área de trabalho.
#[derive(Clone)]
pub struct Area {
    pub id: u32,
    pub name: String,
    pub active: bool,
    handle: ExtWorkspaceHandleV1,
    manager: ExtWorkspaceManagerV1,
    conn: Connection,
}

impl Area {
    pub fn activate(&self) {
        self.handle.activate();
        self.manager.commit();
        let _ = self.conn.flush();
    }
}

pub enum Event {
    /// Áreas de trabalho, da primeira para a última.
    Areas(Vec<Area>),
    Changed(u32, Window),
    Closed(u32),
    /// Uma janela chegou às barras, ou nenhuma está mais nelas.
    Covered(bool),
    /// Parado tempo suficiente para suspender, sem nada pedindo a tela acesa.
    Suspend,
}

/// Mudanças pedidas pela interface à thread do compositor.
pub enum Command {
    Wallpaper(PathBuf),
    /// Tempo parado até apagar a tela e até suspender, em milissegundos. 0 é nunca.
    Idle {
        blank: u32,
        suspend: u32,
    },
    /// A tampa fechou e a tela interna deve ficar apagada, ou abriu.
    Lid {
        dark: bool,
    },
    /// Ponteiro movido pelo teclado.
    Pointer(Point),
    /// Vigia se alguma janela chega a estes pontos. `None` para de vigiar.
    Watch(Option<Spots>),
    /// Leva o teclado para a janela e aperta uma das teclas de `KEYS`. Depois mostra a área, se houver uma.
    Press(Box<Window>, usize, Option<Area>),
}

/// Pontos de um monitor, contados do canto de cima à esquerda dele.
#[derive(Clone, PartialEq, Debug)]
pub struct Spots {
    pub output: String,
    pub points: Vec<(i32, i32)>,
}

pub enum Point {
    Move(f64, f64),
    Button(u32, bool),
    Scroll(f64),
    Leave,
}

pub type Commands = Inbox<Command>;

/// Entrega pedidos a uma thread, que dorme até chegar um.
pub struct Inbox<T> {
    list: Arc<Mutex<Vec<T>>>,
    bell: Arc<OwnedFd>,
}

impl<T> Clone for Inbox<T> {
    fn clone(&self) -> Self {
        Inbox { list: self.list.clone(), bell: self.bell.clone() }
    }
}

impl<T> Inbox<T> {
    pub fn new() -> std::io::Result<Self> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Inbox { list: Arc::default(), bell: Arc::new(unsafe { OwnedFd::from_raw_fd(fd) }) })
    }

    /// O que a thread deve vigiar para acordar.
    pub fn bell(&self) -> i32 {
        self.bell.as_raw_fd()
    }

    pub fn send(&self, c: T) {
        self.list.lock().unwrap_or_else(|e| e.into_inner()).push(c);
        let one = 1u64;
        unsafe { libc::write(self.bell.as_raw_fd(), (&raw const one).cast(), 8) };
    }

    pub fn take(&self) -> Vec<T> {
        let mut n = 0u64;
        unsafe { libc::read(self.bell.as_raw_fd(), (&raw mut n).cast(), 8) };
        std::mem::take(&mut *self.list.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

struct Pending {
    app_id: String,
    title: String,
    active: bool,
    minimized: bool,
    fullscreen: bool,
    maximized: bool,
    /// O estado mudou desde o último aviso completo.
    moved: bool,
    outputs: Vec<wl_output::WlOutput>,
}

struct Output {
    output: wl_output::WlOutput,
    name: String,
    /// Tela do próprio notebook, a que a tampa cobre.
    internal: bool,
    mode: (i32, i32),
    rotated: bool,
    ready: bool,
    surface: Option<(wl_surface::WlSurface, ZwlrLayerSurfaceV1, Option<WpViewport>)>,
    size: (u32, u32),
    drawn: (i32, i32, u32, u32),
}

/// Marca os objetos da vigia, para os avisos deles não se misturarem com os do papel de parede.
/// O número é o da conferência que os pediu.
struct Watched(u32);

/// Um pixel transparente em cada ponto vigiado, abaixo das janelas.
///
/// O compositor avisa quando um pixel aparece na tela, mas não quando uma janela o cobre. Com uma janela em cima,
/// basta esperar esse aviso. Sem nenhuma, os pixels são trocados por novos quando as janelas mudam ou quando a
/// pessoa para de mexer, e os que não aparecerem estão cobertos. Com tudo parado, nada roda.
struct Watch {
    base: wl_surface::WlSurface,
    layer: ZwlrLayerSurfaceV1,
    pixels: Vec<(wl_surface::WlSurface, wl_subsurface::WlSubsurface)>,
    buffer: wl_buffer::WlBuffer,
    points: Vec<(i32, i32)>,
    seen: Vec<bool>,
    placed: bool,
    round: u32,
    /// Falso enquanto a resposta de uma conferência não chega.
    ready: bool,
    told: Option<bool>,
    /// Avisa quando a pessoa para de mexer. Só existe sem janela em cima.
    pause: Option<ExtIdleNotificationV1>,
}

impl Watch {
    fn drop_pixels(&mut self) {
        for (surface, sub) in self.pixels.drain(..) {
            sub.destroy();
            surface.destroy();
        }
    }
}

/// Quanto o mouse e o teclado ficam parados até valer a pena conferir de novo, em milissegundos.
const PAUSE: u32 = 180;

/// A vigia nasce longe de qualquer monitor. Um pixel novo aparece por um instante junto dela antes de ir para o
/// lugar dele, e ali seria visto mesmo com uma janela em cima do lugar certo.
const FAR: i32 = 30_000;

struct State {
    conn: Connection,
    tx: async_channel::Sender<Event>,
    subs: Option<wl_subcompositor::WlSubcompositor>,
    watch: Option<Watch>,
    windows: HashMap<u32, Pending>,
    areas: Vec<Area>,
    seat: Option<wl_seat::WlSeat>,
    outputs: HashMap<u32, Output>,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    layers: Option<ZwlrLayerShellV1>,
    viewporter: Option<WpViewporter>,
    wallpaper: PathBuf,
    idle: Option<(ExtIdleNotifierV1, ZwlrOutputPowerManagerV1)>,
    /// Tempo e contagem em andamento de cada espera: apagar a tela e suspender.
    waits: [(u32, Option<ExtIdleNotificationV1>); 2],
    lid_dark: bool,
    /// Fábrica do ponteiro virtual e o ponteiro, que só existe no modo de mouse pelo teclado.
    mouse: (Option<VirtualPointers>, Option<VirtualPointer>),
    keyboards: Option<VirtualKeyboards>,
    /// Pedidos de aplicativos para manter a tela acesa.
    awake: Arc<AtomicU32>,
    dark: Vec<ZwlrOutputPowerV1>,
}

/// Falso quando o canal com o compositor está cheio ou ainda sem uma mensagem inteira: é só esperar
/// mais um pouco, e não um defeito.
pub fn ready<T>(r: Result<T, WaylandError>) -> Result<bool, WaylandError> {
    match r {
        Ok(_) => Ok(true),
        Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(false),
        Err(e) => Err(e),
    }
}

/// `awake` acima de zero mantém a tela acesa. As esperas começam com o primeiro `Command::Idle`.
pub fn start(wallpaper: PathBuf, awake: Arc<AtomicU32>) -> (async_channel::Receiver<Event>, Commands) {
    let (tx, rx) = async_channel::unbounded();
    let commands = Commands::new().expect("canal com a thread do Wayland");
    let c = commands.clone();
    std::thread::Builder::new()
        .name("wind-wayland".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            if let Err(e) = run(wallpaper, awake, tx, c) {
                eprintln!("wind-shell: conexão com o compositor encerrada: {e}");
                // Sem ela não há janelas na dock, papel de parede nem descanso da tela: melhor abrir de novo.
                std::process::exit(1);
            }
        })
        .expect("thread do Wayland");
    (rx, commands)
}

fn run(
    wallpaper: PathBuf,
    awake: Arc<AtomicU32>,
    tx: async_channel::Sender<Event>,
    commands: Commands,
) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let mut st = State {
        conn: conn.clone(),
        tx,
        subs: globals.bind(&qh, 1..=1, ()).ok(),
        watch: None,
        windows: HashMap::new(),
        areas: Vec::new(),
        seat: globals.bind(&qh, 1..=5, ()).ok(),
        outputs: HashMap::new(),
        compositor: globals.bind(&qh, 4..=5, ()).ok(),
        shm: globals.bind(&qh, 1..=1, ()).ok(),
        layers: globals.bind(&qh, 1..=4, ()).ok(),
        viewporter: globals.bind(&qh, 1..=1, ()).ok(),
        wallpaper,
        idle: globals.bind(&qh, 1..=2, ()).ok().zip(globals.bind(&qh, 1..=1, ()).ok()),
        waits: Default::default(),
        lid_dark: false,
        mouse: (globals.bind(&qh, 1..=2, ()).ok(), None),
        keyboards: globals.bind(&qh, 1..=1, ()).ok(),
        awake,
        dark: Vec::new(),
    };
    let _manager: Option<ZwlrForeignToplevelManagerV1> = globals.bind(&qh, 1..=3, ()).ok();
    if _manager.is_none() {
        eprintln!("wind-shell: este compositor não informa as janelas abertas");
    }
    let _areas: Option<ExtWorkspaceManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    for g in globals.contents().clone_list() {
        if g.interface == "wl_output" {
            st.add_output(globals.registry(), g.name, g.version, &qh);
        }
    }
    // Se a interface caiu com a tela apagada, acende agora.
    st.power_on(&qh);
    loop {
        queue.dispatch_pending(&mut st)?;
        let sent = ready(queue.flush())?;
        let Some(read) = queue.prepare_read() else { continue };
        let mut fds = [read.connection_fd().as_raw_fd(), commands.bell()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        if !sent {
            fds[0].events |= libc::POLLOUT;
        }
        // Dorme até o compositor ou a interface ter algo a dizer.
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            continue;
        }
        if fds[0].revents & !libc::POLLOUT != 0 {
            ready(read.read())?;
        } else {
            drop(read);
        }
        if fds[1].revents != 0 {
            commands.take().into_iter().for_each(|c| st.obey(c, &qh));
        }
    }
}

impl State {
    fn add_output(&mut self, reg: &wl_registry::WlRegistry, name: u32, version: u32, qh: &QueueHandle<Self>) {
        let output = reg.bind::<wl_output::WlOutput, _, _>(name, version.min(4), qh, name);
        self.outputs.insert(
            name,
            Output {
                output,
                name: String::new(),
                internal: false,
                mode: (0, 0),
                rotated: false,
                ready: false,
                surface: None,
                size: (0, 0),
                drawn: (0, 0, 0, 0),
            },
        );
    }

    // Tela parada.

    fn obey(&mut self, c: Command, qh: &QueueHandle<Self>) {
        match c {
            Command::Wallpaper(file) => {
                self.wallpaper = file;
                let names: Vec<u32> = self.outputs.keys().copied().collect();
                for n in names {
                    if let Some(o) = self.outputs.get_mut(&n) {
                        o.drawn = (0, 0, 0, 0);
                    }
                    self.ensure_surface(n, qh);
                    self.draw(n, qh);
                }
            }
            Command::Idle { blank, suspend } => {
                for (i, ms) in [blank, suspend].into_iter().enumerate() {
                    self.waits[i].0 = ms;
                    self.wait(i, qh);
                }
            }
            Command::Lid { dark } => {
                self.lid_dark = dark;
                let Some((_, manager)) = &self.idle else { return };
                for o in self.outputs.values().filter(|o| o.internal) {
                    let p = manager.get_output_power(&o.output, qh, ());
                    p.set_mode(if dark { output_power::Mode::Off } else { output_power::Mode::On });
                    p.destroy();
                }
            }
            Command::Pointer(point) => self.point(point, qh),
            Command::Watch(spots) => self.watch(spots, qh),
            Command::Press(window, key, then) => {
                self.press(&window, key, qh);
                // Só agora: dar o teclado à janela traz a área em que ela estava.
                then.iter().for_each(Area::activate);
            }
        }
    }

    fn watch(&mut self, spots: Option<Spots>, qh: &QueueHandle<Self>) {
        if let Some(mut w) = self.watch.take() {
            w.drop_pixels();
            w.layer.destroy();
            w.base.destroy();
            w.buffer.destroy();
            if let Some(p) = w.pause {
                p.destroy();
            }
        }
        let (Some(spots), Some(comp), Some(layers)) = (spots, &self.compositor, &self.layers) else { return };
        let Some(o) = self.outputs.values().find(|o| o.name == spots.output) else { return };
        let buffer = match self.shm.as_ref().map(|shm| clear_pixel(shm, qh)) {
            Some(Ok(b)) => b,
            Some(Err(e)) => return eprintln!("wind-shell: não consegui vigiar as janelas perto da dock: {e}"),
            None => return,
        };
        // Nada aqui recebe cliques.
        let nothing = comp.create_region(qh, ());
        let base = comp.create_surface(qh, ());
        base.set_input_region(Some(&nothing));
        let layer = layers.get_layer_surface(&base, Some(&o.output), Layer::Bottom, "wind-vigia".into(), qh, Watched(0));
        layer.set_anchor(Anchor::Top | Anchor::Left);
        layer.set_size(1, 1);
        layer.set_exclusive_zone(-1);
        layer.set_margin(-FAR, 0, 0, -FAR);
        nothing.destroy();
        base.commit();
        self.watch = Some(Watch {
            base,
            layer,
            pixels: Vec::new(),
            buffer,
            seen: vec![false; spots.points.len()],
            points: spots.points,
            placed: false,
            round: 0,
            ready: false,
            told: None,
            pause: None,
        });
    }

    /// Troca os pixels por novos e pergunta quais apareceram. Um que já apareceu não avisa de novo.
    fn check_watch(&mut self, qh: &QueueHandle<Self>) {
        let (Some(comp), Some(subs)) = (&self.compositor, &self.subs) else { return };
        let Some(w) = self.watch.as_mut().filter(|w| w.placed) else { return };
        w.drop_pixels();
        let nothing = comp.create_region(qh, ());
        for (i, (x, y)) in w.points.iter().enumerate() {
            let surface = comp.create_surface(qh, i);
            surface.set_input_region(Some(&nothing));
            let sub = subs.get_subsurface(&surface, &w.base, qh, ());
            sub.set_position(FAR + x, FAR + y);
            surface.attach(Some(&w.buffer), 0, 0);
            surface.commit();
            w.pixels.push((surface, sub));
        }
        nothing.destroy();
        // Tudo aparece junto, com a base.
        w.base.attach(Some(&w.buffer), 0, 0);
        w.base.commit();
        w.seen.fill(false);
        w.ready = false;
        w.round += 1;
        self.conn.display().sync(qh, Watched(w.round));
    }

    /// As respostas chegaram: conta à interface, só quando muda.
    fn tell_watch(&mut self, qh: &QueueHandle<Self>) {
        let Some(w) = self.watch.as_mut() else { return };
        w.ready = true;
        let covered = w.seen.contains(&false);
        if covered {
            if let Some(p) = w.pause.take() {
                p.destroy();
            }
        } else if let (None, Some((notifier, _)), Some(seat)) = (&w.pause, &self.idle, &self.seat) {
            // A segunda versão conta só a pessoa: um vídeo que pede a tela acesa não atrapalha.
            w.pause = Some(match notifier.version() {
                1 => notifier.get_idle_notification(PAUSE, seat, qh, Watched(0)),
                _ => notifier.get_input_idle_notification(PAUSE, seat, qh, Watched(0)),
            });
        }
        if w.told.replace(covered) != Some(covered) {
            let _ = self.tx.try_send(Event::Covered(covered));
        }
    }

    /// Uma janela abriu, fechou ou mudou de estado, ou a pessoa parou de mexer.
    fn doubt_watch(&mut self, qh: &QueueHandle<Self>) {
        if self.watch.as_ref().is_some_and(|w| w.ready && w.told == Some(false)) {
            self.check_watch(qh);
        }
    }

    /// O compositor atende uma mensagem por vez, então a tecla já encontra a janela em uso.
    fn press(&self, window: &Window, key: usize, qh: &QueueHandle<Self>) {
        let (Some(maker), Some(seat)) = (&self.keyboards, &self.seat) else {
            return eprintln!("wind-shell: este compositor não aceita teclas da interface");
        };
        let map = match keymap() {
            Ok(m) => m,
            Err(e) => return eprintln!("wind-shell: não consegui montar o teclado da interface: {e}"),
        };
        window.activate();
        let k = maker.create_virtual_keyboard(seat, qh, ());
        k.keymap(wl_keyboard::KeymapFormat::XkbV1.into(), map.0.as_fd(), map.1);
        for down in [1, 0] {
            k.key(now(), FIRST_CODE + key as u32, down);
        }
        k.destroy();
    }

    fn point(&mut self, point: Point, qh: &QueueHandle<Self>) {
        if let Point::Leave = point {
            if let Some(p) = self.mouse.1.take() {
                p.destroy();
            }
            return;
        }
        let (Some(maker), Some(seat)) = (&self.mouse.0, &self.seat) else {
            return eprintln!("wind-shell: este compositor não aceita mover o ponteiro pelo teclado");
        };
        let p = self.mouse.1.get_or_insert_with(|| maker.create_virtual_pointer(Some(seat), qh, ()));
        let time = now();
        match point {
            Point::Move(x, y) => p.motion(time, x, y),
            Point::Button(b, down) => {
                p.button(time, b, if down { wl_pointer::ButtonState::Pressed } else { wl_pointer::ButtonState::Released })
            }
            Point::Scroll(v) => {
                p.axis_source(wl_pointer::AxisSource::Continuous);
                p.axis(time, wl_pointer::Axis::VerticalScroll, v);
            }
            Point::Leave => {}
        }
        p.frame();
    }

    /// Começa a contar de novo uma das esperas.
    fn wait(&mut self, i: usize, qh: &QueueHandle<Self>) {
        let (ms, old) = &mut self.waits[i];
        if let Some(n) = old.take() {
            n.destroy();
        }
        if let (Some((notifier, _)), Some(seat), true) = (&self.idle, &self.seat, *ms > 0) {
            // O compositor já desconta os aplicativos que pedem tela acesa pelo Wayland.
            *old = Some(notifier.get_idle_notification(*ms, seat, qh, i));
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
        for o in self.outputs.values().filter(|o| !(o.internal && self.lid_dark)) {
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
        if o.surface.is_some() {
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
        // Se a imagem escolhida sumiu ou estragou, volta para a que vem com a Wind.
        let drawn = render(&self.wallpaper, w, h).or_else(|e| {
            eprintln!("wind-shell: não consegui usar {}: {e}", self.wallpaper.display());
            render(&crate::config::default_wallpaper(), w, h)
        });
        match drawn {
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

/// Um pixel transparente, que serve para todos os pontos vigiados.
fn clear_pixel(shm: &wl_shm::WlShm, qh: &QueueHandle<State>) -> std::io::Result<wl_buffer::WlBuffer> {
    let raw = unsafe { libc::memfd_create(c"wind-vigia".as_ptr(), libc::MFD_CLOEXEC) };
    if raw < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // Um arquivo recém-criado já vem zerado.
    let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(raw) });
    file.set_len(4)?;
    let pool = shm.create_pool(file.as_fd(), 4, qh, ());
    let buffer = pool.create_buffer(0, 1, 1, 4, wl_shm::Format::Argb8888, qh, Watched(0));
    pool.destroy();
    Ok(buffer)
}

/// Símbolos das teclas que só a interface aperta: são dos terminais 3270, e nenhum teclado de hoje os tem.
/// O compositor os conhece pelo número.
pub const KEYS: std::ops::Range<u32> = 0xfd01..0xfd1f;
/// Código da primeira delas, depois de todos os que o Linux usa.
const FIRST_CODE: u32 = 705;

/// O teclado que só tem essas teclas, no formato do compositor, e o tamanho do texto.
fn keymap() -> std::io::Result<(OwnedFd, u32)> {
    use std::io::Write;
    let (mut codes, mut symbols) = (String::new(), String::new());
    for (i, key) in KEYS.enumerate() {
        // O xkb conta 8 a mais do que o Linux.
        codes += &format!("<W{i}> = {};\n", FIRST_CODE + 8 + i as u32);
        symbols += &format!("key <W{i}> {{ [ {key:#x} ] }};\n");
    }
    let text = format!(
        "xkb_keymap {{\nxkb_keycodes {{\nminimum = 8;\nmaximum = 800;\n{codes}}};\nxkb_types {{ include \"complete\" }};\n\
         xkb_compatibility {{ include \"complete\" }};\nxkb_symbols {{\n{symbols}}};\n}};\n\0"
    );
    let raw = unsafe { libc::memfd_create(c"wind-teclas".as_ptr(), libc::MFD_CLOEXEC) };
    if raw < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(raw) });
    file.write_all(text.as_bytes())?;
    Ok((file.into(), text.len() as u32))
}

fn now() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u32)
}

/// Papel de parede escurecido, do tamanho da tela, para a tela de bloqueio.
pub fn dimmed(path: &Path, w: i32, h: i32, dim: f64) -> Result<gdk::Texture, Box<dyn std::error::Error>> {
    picture(&open(path)?, w, h, dim)
}

fn picture(src: &cairo::ImageSurface, w: i32, h: i32, dim: f64) -> Result<gdk::Texture, Box<dyn std::error::Error>> {
    let mut data = vec![0u8; w as usize * h as usize * 4];
    // Seguro: `data` tem exatamente w * h pontos e vive mais que o desenho.
    unsafe { paint(src, data.as_mut_ptr(), w, h, dim)? };
    let bytes = gtk::glib::Bytes::from_owned(data);
    Ok(gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::B8g8r8x8, &bytes, w as usize * 4).upcast())
}

/// O mesmo, com uma segunda imagem pequena e clara, de uma leitura só.
pub fn backdrop(
    path: &Path,
    (w, h): (i32, i32),
    dim: f64,
    small: (i32, i32),
) -> Result<(gdk::Texture, gdk::Texture), Box<dyn std::error::Error>> {
    let src = open(path)?;
    Ok((picture(&src, w, h, dim)?, picture(&src, small.0, small.1, 0.0)?))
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

/// O papel de parede exatamente como está na tela, ponto por ponto.
pub fn wallpaper(path: &Path, w: i32, h: i32, out: &mut [u32]) -> Result<(), Box<dyn std::error::Error>> {
    let src = open(path).or_else(|_| open(&crate::config::default_wallpaper()))?;
    if out.len() != w.max(0) as usize * h.max(0) as usize {
        return Err("tamanho errado".into());
    }
    // Seguro: `out` tem exatamente w * h pontos.
    unsafe { paint(&src, out.as_mut_ptr().cast(), w, h, 0.0)? };
    Ok(())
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
            wl_output::Event::Name { name } => {
                o.internal = ["eDP", "LVDS", "DSI"].iter().any(|k| name.starts_with(k));
                o.name = name;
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

impl Dispatch<ZwlrLayerSurfaceV1, Watched> for State {
    fn event(st: &mut Self, ls: &ZwlrLayerSurfaceV1, ev: layer::Event, _: &Watched, _: &Connection, qh: &QueueHandle<Self>) {
        let Some(w) = st.watch.as_mut().filter(|w| w.layer == *ls) else { return };
        match ev {
            layer::Event::Configure { serial, .. } => {
                ls.ack_configure(serial);
                if !std::mem::replace(&mut w.placed, true) {
                    st.check_watch(qh);
                }
            }
            // O monitor saiu. Quando ele voltar, a interface pede de novo.
            layer::Event::Closed => st.watch(None, qh),
            _ => {}
        }
    }
}

/// Um dos pixels da vigia.
impl Dispatch<wl_surface::WlSurface, usize> for State {
    fn event(st: &mut Self, s: &wl_surface::WlSurface, ev: wl_surface::Event, i: &usize, _: &Connection, qh: &QueueHandle<Self>) {
        let Some(w) = st.watch.as_mut().filter(|w| w.pixels.get(*i).is_some_and(|p| p.0 == *s)) else { return };
        match ev {
            wl_surface::Event::Enter { .. } => w.seen[*i] = true,
            wl_surface::Event::Leave { .. } => w.seen[*i] = false,
            _ => return,
        }
        // O último que faltava apareceu, mas outro pode ter sido coberto enquanto isso.
        if w.ready && w.told == Some(true) && !w.seen.contains(&false) {
            st.check_watch(qh);
        }
    }
}

impl Dispatch<wl_callback::WlCallback, Watched> for State {
    fn event(
        st: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        Watched(round): &Watched,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if st.watch.as_ref().is_some_and(|w| w.round == *round) {
            st.tell_watch(qh);
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, Watched> for State {
    fn event(st: &mut Self, _: &ExtIdleNotificationV1, ev: idle::Event, _: &Watched, _: &Connection, qh: &QueueHandle<Self>) {
        // Sem janelas não há o que conferir.
        if let idle::Event::Idled = ev
            && st.windows.values().any(|w| !w.minimized)
        {
            st.doubt_watch(qh);
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, usize> for State {
    fn event(st: &mut Self, _: &ExtIdleNotificationV1, ev: idle::Event, i: &usize, _: &Connection, qh: &QueueHandle<Self>) {
        match ev {
            idle::Event::Idled => {
                let busy = st.windows.values().any(|w| w.fullscreen && !w.minimized) || st.awake.load(Ordering::Relaxed) > 0;
                if busy {
                    // Jogo ou vídeo em tela cheia: começa a contar de novo.
                    st.wait(*i, qh);
                } else if *i == 0 {
                    st.power_off(qh);
                } else {
                    let _ = st.tx.try_send(Event::Suspend);
                }
            }
            idle::Event::Resumed if *i == 0 => st.power_on(qh),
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

/// O pixel da vigia é sempre o mesmo e continua valendo depois de usado.
impl Dispatch<wl_buffer::WlBuffer, Watched> for State {
    fn event(_: &mut Self, _: &wl_buffer::WlBuffer, _: wl_buffer::Event, _: &Watched, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for State {
    fn event(st: &mut Self, _: &ZwlrForeignToplevelManagerV1, ev: manager::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let manager::Event::Toplevel { toplevel } = ev {
            st.windows.insert(
                toplevel.id().protocol_id(),
                Pending {
                    app_id: String::new(),
                    title: String::new(),
                    active: false,
                    minimized: false,
                    fullscreen: false,
                    maximized: false,
                    moved: true,
                    outputs: Vec::new(),
                },
            );
        }
    }
    event_created_child!(State, ZwlrForeignToplevelManagerV1, [
        manager::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for State {
    fn event(st: &mut Self, h: &ZwlrForeignToplevelHandleV1, ev: handle::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        let id = h.id().protocol_id();
        let Some(p) = st.windows.get_mut(&id) else { return };
        match ev {
            handle::Event::AppId { app_id } => p.app_id = app_id,
            handle::Event::Title { title } => p.title = title,
            handle::Event::State { state } => {
                let has = |v: handle::State| state.chunks_exact(4).any(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]) == v as u32);
                p.moved = true;
                p.active = has(handle::State::Activated);
                p.minimized = has(handle::State::Minimized);
                p.fullscreen = has(handle::State::Fullscreen);
                p.maximized = has(handle::State::Maximized);
            }
            handle::Event::OutputEnter { output } => p.outputs.push(output),
            handle::Event::OutputLeave { output } => p.outputs.retain(|o| *o != output),
            handle::Event::Done => {
                let on = p.outputs.first().and_then(|on| st.outputs.values().find(|o| o.output == *on));
                let w = Window {
                    app_id: p.app_id.clone(),
                    title: p.title.clone(),
                    active: p.active,
                    minimized: p.minimized,
                    fullscreen: p.fullscreen,
                    maximized: p.maximized,
                    output: on.map(|o| o.name.clone()).unwrap_or_default(),
                    handle: h.clone(),
                    seat: st.seat.clone(),
                    conn: st.conn.clone(),
                };
                let _ = st.tx.try_send(Event::Changed(id, w));
                if std::mem::take(&mut p.moved) {
                    st.doubt_watch(qh);
                }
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

impl Dispatch<ExtWorkspaceManagerV1, ()> for State {
    fn event(st: &mut Self, m: &ExtWorkspaceManagerV1, ev: workspaces::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            workspaces::Event::Workspace { workspace } => st.areas.push(Area {
                id: workspace.id().protocol_id(),
                name: String::new(),
                active: false,
                handle: workspace,
                manager: m.clone(),
                conn: st.conn.clone(),
            }),
            workspaces::Event::Done => {
                let _ = st.tx.try_send(Event::Areas(st.areas.clone()));
            }
            _ => {}
        }
    }
    event_created_child!(State, ExtWorkspaceManagerV1, [
        workspaces::EVT_WORKSPACE_GROUP_OPCODE => (ExtWorkspaceGroupHandleV1, ()),
        workspaces::EVT_WORKSPACE_OPCODE => (ExtWorkspaceHandleV1, ()),
    ]);
}

impl Dispatch<ExtWorkspaceHandleV1, ()> for State {
    fn event(st: &mut Self, h: &ExtWorkspaceHandleV1, ev: workspace::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let id = h.id().protocol_id();
        let Some(a) = st.areas.iter_mut().find(|a| a.id == id) else { return };
        match ev {
            workspace::Event::Name { name } => a.name = name,
            workspace::Event::State { state: WEnum::Value(s) } => a.active = s.contains(workspace::State::Active),
            workspace::Event::Removed => {
                st.areas.retain(|a| a.id != id);
                h.destroy();
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore ExtWorkspaceGroupHandleV1);
delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: wl_compositor::WlCompositor);
delegate_noop!(State: wl_region::WlRegion);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: ZwlrLayerShellV1);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: ExtIdleNotifierV1);
delegate_noop!(State: VirtualPointers);
delegate_noop!(State: VirtualPointer);
delegate_noop!(State: wl_subcompositor::WlSubcompositor);
delegate_noop!(State: wl_subsurface::WlSubsurface);
delegate_noop!(State: VirtualKeyboards);
delegate_noop!(State: VirtualKeyboard);
delegate_noop!(State: ZwlrOutputPowerManagerV1);
delegate_noop!(State: WpViewport);
