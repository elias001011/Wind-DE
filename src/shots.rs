//! Imagem das janelas abertas, para a tela de áreas de trabalho.
//!
//! Abre uma conexão só para isso, tira uma imagem de cada janela e fecha: fora dali nada fica rodando.
//! Precisa do labwc 0.20 ou mais novo; nos outros a tela mostra só o ícone de cada janela.

use crate::{images, wl};
use gtk::gdk;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self as handle, ExtForeignToplevelHandleV1},
    ext_foreign_toplevel_list_v1::{self as list, ExtForeignToplevelListV1},
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 as Sources,
    ext_image_capture_source_v1::ExtImageCaptureSourceV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1},
};

/// O tempo todo que a captura pode levar, para uma janela travada não segurar as outras.
// A prévia é opcional. Não aloca centenas de MB por janela, nem
// multiplica esse custo quando muitas janelas estão abertas.
const CAPTURE_ONE: i64 = 96 << 20;
const CAPTURE_ALL: i64 = 128 << 20;
const PATIENCE: Duration = Duration::from_millis(1500);

pub struct Shot {
    pub app_id: String,
    pub title: String,
    pub picture: gdk::Texture,
    /// Tamanho de verdade, em pontos da tela.
    pub size: (i32, i32),
}

#[derive(Default)]
struct Window {
    handle: Option<ExtForeignToplevelHandleV1>,
    session: Option<ExtImageCopyCaptureSessionV1>,
    app_id: String,
    title: String,
    size: (u32, u32),
    format: Option<wl_shm::Format>,
    memory: Option<OwnedFd>,
    done: bool,
}

struct State {
    shm: wl_shm::WlShm,
    windows: Vec<Window>,
    /// Maior lado da imagem entregue.
    most: i32,
    tx: async_channel::Sender<Shot>,
    reserved: i64,
}

/// Entrega as imagens uma a uma, conforme ficam prontas. Demora: chame fora da interface.
pub fn take(most: i32, tx: async_channel::Sender<Shot>) {
    if let Err(e) = run(most, tx) {
        eprintln!("wind-shell: não consegui a imagem das janelas: {e}");
    }
}

fn run(most: i32, tx: async_channel::Sender<Shot>) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let (Ok(sources), Ok(captures)) =
        (globals.bind::<Sources, _, _>(&qh, 1..=1, ()), globals.bind::<ExtImageCopyCaptureManagerV1, _, _>(&qh, 1..=1, ()))
    else {
        return Ok(());
    };
    let mut st = State { shm: globals.bind(&qh, 1..=1, ())?, windows: Vec::new(), most, tx, reserved: 0 };
    let _list: ExtForeignToplevelListV1 = globals.bind(&qh, 1..=1, ())?;
    queue.roundtrip(&mut st)?;
    for (i, w) in st.windows.iter_mut().enumerate() {
        if let Some(h) = &w.handle && !w.done {
            let source = sources.create_source(h, &qh, ());
            w.session = Some(captures.create_session(&source, Options::empty(), &qh, i));
            source.destroy();
        }
    }
    let end = Instant::now() + PATIENCE;
    while st.windows.iter().any(|w| !w.done) && wait(&mut queue, &mut st, end)? {}
    Ok(())
}

/// Espera o compositor responder. Falso quando o tempo acabou.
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

fn fits_capture(bytes: i64, reserved: i64) -> bool {
    bytes > 0 && bytes <= CAPTURE_ONE && bytes <= CAPTURE_ALL.saturating_sub(reserved)
}

impl State {
    /// O compositor disse o tamanho: reserva a memória e pede a imagem.
    fn ask(&mut self, i: usize, qh: &QueueHandle<Self>) {
        let w = &mut self.windows[i];
        let (Some(session), Some(format), (width @ 1..=16384, height @ 1..=16384)) = (&w.session, w.format, w.size) else {
            w.done = true;
            return;
        };
        if w.done || w.memory.is_some() {
            return;
        }
        let bytes = i64::from(width) * i64::from(height) * 4;
        if !fits_capture(bytes, self.reserved) {
            w.done = true;
            return;
        }
        let fd = unsafe { libc::memfd_create(c"wind-janela".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            w.done = true;
            return;
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        if unsafe { libc::ftruncate(fd.as_raw_fd(), bytes) } < 0 || bytes > i64::from(i32::MAX) {
            w.done = true;
            return;
        }
        let (width, height) = (width as i32, height as i32);
        let pool = self.shm.create_pool(fd.as_fd(), bytes as i32, qh, ());
        let buffer = pool.create_buffer(0, width, height, width * 4, format, qh, ());
        pool.destroy();
        let f = session.create_frame(qh, i);
        f.attach_buffer(&buffer);
        f.damage_buffer(0, 0, width, height);
        f.capture();
        w.memory = Some(fd);
        self.reserved += bytes;
    }

    /// Reduz a imagem que chegou e já solta a memória da original.
    fn deliver(&mut self, i: usize) {
        let w = &mut self.windows[i];
        w.done = true;
        let (Some(fd), (width, height)) = (w.memory.take(), w.size) else { return };
        let bytes = width as usize * height as usize * 4;
        let map = unsafe { libc::mmap(std::ptr::null_mut(), bytes, libc::PROT_READ, libc::MAP_SHARED, fd.as_raw_fd(), 0) };
        if map == libc::MAP_FAILED {
            return;
        }
        let data = unsafe { std::slice::from_raw_parts(map.cast(), bytes) };
        let picture = images::reduce(data, width as i32, height as i32, self.most);
        unsafe { libc::munmap(map, bytes) };
        if let Some((picture, size)) = picture {
            let _ = self.tx.try_send(Shot { app_id: w.app_id.clone(), title: w.title.clone(), picture, size });
        }
    }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for State {
    fn event(st: &mut Self, _: &ExtForeignToplevelListV1, ev: list::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let list::Event::Toplevel { toplevel } = ev {
            st.windows.push(Window { handle: Some(toplevel), ..Default::default() });
        }
    }
    event_created_child!(State, ExtForeignToplevelListV1, [
        list::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for State {
    fn event(st: &mut Self, h: &ExtForeignToplevelHandleV1, ev: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(w) = st.windows.iter_mut().find(|w| w.handle.as_ref().is_some_and(|o| o.id() == h.id())) else { return };
        match ev {
            handle::Event::Title { title } => w.title = title,
            handle::Event::AppId { app_id } => w.app_id = app_id,
            handle::Event::Closed => w.done = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, usize> for State {
    fn event(st: &mut Self, _: &ExtImageCopyCaptureSessionV1, ev: session::Event, i: &usize, _: &Connection, qh: &QueueHandle<Self>) {
        let w = &mut st.windows[*i];
        match ev {
            session::Event::BufferSize { width, height } if w.memory.is_none() => w.size = (width, height),
            // Os dois formatos que todo compositor oferece, e que a imagem usa sem conversão.
            session::Event::ShmFormat { format: WEnum::Value(f @ (wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888)) } => {
                w.format = Some(f)
            }
            session::Event::Done => st.ask(*i, qh),
            session::Event::Stopped => w.done = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, usize> for State {
    fn event(st: &mut Self, f: &ExtImageCopyCaptureFrameV1, ev: frame::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            frame::Event::Ready => st.deliver(*i),
            frame::Event::Failed { .. } => st.windows[*i].done = true,
            _ => return,
        }
        f.destroy();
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
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: Sources);
delegate_noop!(State: ExtImageCaptureSourceV1);
delegate_noop!(State: ExtImageCopyCaptureManagerV1);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_has_a_shared_memory_budget() {
        assert!(fits_capture(3840 * 2160 * 4, 0));
        assert!(!fits_capture(16384 * 16384 * 4, 0));
        assert!(!fits_capture(64 << 20, 96 << 20));
        assert!(fits_capture(32 << 20, 96 << 20));
    }
}
