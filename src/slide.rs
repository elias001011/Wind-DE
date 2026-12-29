//! A troca de área de trabalho como no Linux Mint: as janelas da área antiga saem para um lado e as da nova entram
//! pelo outro. O papel de parede, os ícones, a dock e a ilha ficam parados.
//!
//! O compositor não sabe mover as janelas assim, então quem se move são recortes delas. Uma foto da tela, comparada com
//! o papel de parede, diz onde há janela; o resto da foto fica transparente. Os recortes ficam entre o papel de parede e
//! as janelas de verdade. No meio do caminho o compositor mostra uma área vazia, e no fim a nova, já com as janelas no
//! mesmo lugar dos recortes. As janelas da área nova são o recorte guardado na última vez que ela esteve na tela.
//!
//! Abre uma conexão só para isso e fecha quando termina: fora da troca nada fica rodando.

use crate::wl;
use std::collections::HashMap;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_subcompositor,
    wl_subsurface, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_image_capture_source_v1::ExtImageCaptureSourceV1,
    ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1 as Sources,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_cursor_session_v1::{self as cursor, ExtImageCopyCaptureCursorSessionV1},
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1},
};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self as layer, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1},
};

/// Quanto dura o movimento. No Mint vai de 90 a 210 ms, conforme a velocidade escolhida.
const TIME: Duration = Duration::from_millis(220);
/// O que a foto pode demorar. Passou disso, a troca acontece sem movimento.
const PATIENCE: Duration = Duration::from_millis(220);
/// Quanto os recortes ainda ficam embaixo das janelas de verdade, que chegam no quadro seguinte.
const REST: Duration = Duration::from_millis(60);

type Error = Box<dyn std::error::Error>;
/// Canto, largura e altura, em pontos da interface.
pub type Rect = (i32, i32, i32, i32);

/// Uma troca, com tudo o que a interface sabe sobre ela.
pub struct Trip {
    /// A área em que se está e as janelas dela, resumidas em um número.
    pub from: (u32, u64),
    pub to: wl::Area,
    /// As janelas da área nova, ou `None` se ela está vazia.
    pub there: Option<u64>,
    /// Uma área sem janelas, para mostrar durante o caminho.
    pub empty: Option<wl::Area>,
    /// A nova está depois da atual.
    pub forward: bool,
    /// O que está na tela e não é janela, com o monitor de cada um: a dock, a ilha, os avisos e os ícones.
    pub fixed: Vec<(Option<String>, Rect)>,
    pub wallpaper: PathBuf,
    /// Tamanho do ponteiro do mouse, em pontos da interface.
    pub pointer: i32,
}

/// Muda a cada troca, para uma nova interromper a que ainda está na tela. Quem ativa uma área segura esta chave.
static ROUND: Mutex<u32> = Mutex::new(0);
/// Trocas na tela agora.
static RUNNING: AtomicU32 = AtomicU32::new(0);
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

/// O que fica de uma troca para a outra, sempre comprimido.
#[derive(Default)]
struct Kept {
    /// O papel de parede de cada tamanho de tela.
    walls: Vec<((PathBuf, i32, i32), Arc<Packed>)>,
    /// As janelas de cada área em cada monitor, e o resumo delas.
    areas: HashMap<(u32, String), (u64, Packed)>,
}

/// Esquece as áreas que não existem mais.
pub fn keep_only(areas: &[u32]) {
    if let Some(k) = KEPT.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        k.areas.retain(|(a, _), _| areas.contains(a));
    }
}

/// Faz a troca. `done` roda em outra thread quando a área nova já é a de verdade.
pub fn go(trip: Trip, done: impl FnOnce() + Send + 'static) {
    let mine = {
        let mut round = ROUND.lock().unwrap_or_else(|e| e.into_inner());
        *round += 1;
        // Trocas seguidas: vai direto, sem fazer fila.
        if RUNNING.load(Relaxed) > 0 {
            trip.to.activate();
            drop(round);
            return done();
        }
        *round
    };
    RUNNING.fetch_add(1, Relaxed);
    std::thread::spawn(move || {
        let mut rest = None;
        match Show::start(&trip) {
            Ok(mut show) => {
                if let Err(e) = show.play(&trip, mine) {
                    eprintln!("wind-shell: a troca de área parou no meio: {e}");
                }
                rest = Some(show);
            }
            Err(e) => eprintln!("wind-shell: troca de área sem movimento: {e}"),
        }
        {
            let round = ROUND.lock().unwrap_or_else(|e| e.into_inner());
            if *round == mine {
                trip.to.activate();
            }
            RUNNING.fetch_sub(1, Relaxed);
        }
        done();
        if let Some(show) = rest {
            std::thread::sleep(REST);
            show.keep(&trip);
        }
    });
}

/// Rápido no começo e macio no fim, como no Mint.
fn curve(t: f64) -> f64 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(2)
}

/// O que se vê de um recorte de `w` pontos com `gone` deles já andados: onde começa na tela, onde começa nele e a
/// largura. Nada passa da borda, para não aparecer no monitor ao lado.
fn part(w: i32, gone: i32, forward: bool, arriving: bool) -> (i32, i32, i32) {
    let gone = gone.clamp(0, w);
    match (forward, arriving) {
        (true, false) => (0, gone, w - gone),
        (true, true) => (w - gone, 0, gone),
        (false, false) => (gone, 0, w - gone),
        (false, true) => (0, w - gone, gone),
    }
}

// Separar as janelas do papel de parede.

/// Deixa transparente tudo o que não é janela. `photo` é a tela, `wall` é ela vazia, e em `holes` não há janela que
/// interesse. A sombra das janelas vira preto transparente. Responde se sobrou alguma coisa.
///
/// O fundo é tudo o que se alcança a partir das bordas sem atravessar uma janela. Assim um pedaço de janela que por
/// acaso tem a cor do papel de parede continua sendo janela.
fn cut(photo: &mut [u32], wall: &[u32], w: usize, holes: &[(usize, usize, usize, usize)]) -> bool {
    let h = photo.len() / w.max(1);
    if w == 0 || h == 0 || wall.len() != photo.len() {
        return false;
    }
    // Cada linha vira os trechos por onde o fundo passa, e o resto da conta é só com eles.
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4);
    let share = h.div_ceil(workers);
    let mut rows: Vec<Vec<Stretch>> = Vec::with_capacity(h);
    std::thread::scope(|s| {
        let jobs: Vec<_> = photo
            .chunks(share * w)
            .zip(wall.chunks(share * w))
            .enumerate()
            .map(|(n, (p, b))| {
                s.spawn(move || {
                    let lines = p.chunks(w).zip(b.chunks(w)).enumerate();
                    lines.map(|(y, (p, b))| stretches(p, b, n * share + y, holes)).collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter().for_each(|j| rows.extend(j.join().unwrap_or_default()));
    });
    if rows.len() != h {
        return false;
    }
    let mut next: Vec<(usize, usize)> = Vec::new();
    for (y, row) in rows.iter_mut().enumerate() {
        for (i, s) in row.iter_mut().enumerate() {
            if y == 0 || y == h - 1 || s.from == 0 || s.to == w {
                s.out = true;
                next.push((y, i));
            }
        }
    }
    while let Some((y, i)) = next.pop() {
        let Stretch { from, to, .. } = rows[y][i];
        for near in [y.checked_sub(1), Some(y + 1).filter(|n| *n < h)].into_iter().flatten() {
            let start = rows[near].partition_point(|s| s.to <= from);
            for (j, s) in rows[near].iter_mut().enumerate().skip(start).take_while(|(_, s)| s.from < to) {
                if !std::mem::replace(&mut s.out, true) {
                    next.push((near, j));
                }
            }
        }
    }
    std::thread::scope(|s| {
        let parts = photo.chunks_mut(share * w).zip(wall.chunks(share * w)).zip(rows.chunks(share)).enumerate();
        let jobs: Vec<_> = parts
            .map(|(n, ((p, b), rows))| {
                s.spawn(move || {
                    let lines = p.chunks_mut(w).zip(b.chunks(w)).zip(rows).enumerate();
                    lines.map(|(y, ((p, b), row))| clear(p, b, n * share + y, row, holes)).fold(false, |a, b| a | b)
                })
            })
            .collect();
        jobs.into_iter().fold(false, |any, j| any | j.join().unwrap_or(true))
    })
}

/// Tira do recorte as nossas peças que estavam por cima, como o aviso de volume. Onde a janela passa por baixo delas
/// não se sabe o que havia, e o buraco leva a cor da janela em volta. `edges`: na quina de uma janela, fica como está.
fn patch(photo: &mut [u32], w: usize, holes: &[(usize, usize, usize, usize)], edges: bool) {
    let h = photo.len() / w.max(1);
    let solid = |p: u32| p >> 24 == 255;
    for &(x, y, wide, high) in holes {
        let (end, floor) = ((x + wide).min(w), (y + high).min(h));
        if x >= end || y >= floor {
            continue;
        }
        let above: Vec<u32> = photo[y.saturating_sub(1) * w..][x..end].to_vec();
        let below: Vec<u32> = photo[floor.min(h - 1) * w..][x..end].to_vec();
        let covers = |i: usize| y > 0 && solid(above[i]);
        for row in photo[y * w..floor * w].chunks_mut(w) {
            let sides = [x.checked_sub(1).map(|i| row[i]), row.get(end).copied()];
            // Encostada na borda da tela, a peça só tem um lado: vale se a janela também passa por cima dela.
            let (left, right) = match (sides[0].filter(|p| solid(*p)), sides[1].filter(|p| solid(*p))) {
                (None, Some(r)) if x == 0 && covers(0) => (Some(r), Some(r)),
                (Some(l), None) if end == w && covers(above.len() - 1) => (Some(l), Some(l)),
                sides => sides,
            };
            for (i, p) in row[x..end].iter_mut().enumerate() {
                *p = match (left, right) {
                    (Some(l), Some(r)) => {
                        if i < (end - x) / 2 {
                            l
                        } else {
                            r
                        }
                    }
                    _ if covers(i) && floor < h && solid(below[i]) => above[i],
                    _ if edges && solid(*p) && left.or(right).is_some() && (covers(i) || solid(below[i])) => *p,
                    // Fora da janela só pode haver a sombra dela: vale a que está mais perto.
                    _ if edges => {
                        let near = if i < (end - x) / 2 { [sides[0], sides[1]] } else { [sides[1], sides[0]] };
                        near.into_iter().flatten().chain([above[i], below[i]]).find(|p| !solid(*p)).unwrap_or(0)
                    }
                    _ => 0,
                };
            }
        }
    }
}

/// O quadrado em volta do ponteiro, que tem `size` pontos e pode apontar com a ponta ou com o meio.
fn around((x, y): (f64, f64), size: f64) -> (usize, usize, usize, usize) {
    let (left, top) = ((x - size * 0.7).max(0.0), (y - size * 0.7).max(0.0));
    let (right, bottom) = ((x + size * 1.3).max(0.0), (y + size * 1.3).max(0.0));
    (left as usize, top as usize, (right - left) as usize, (bottom - top) as usize)
}

/// Um trecho de linha que parece fundo. `out`: é mesmo, porque se chega nele pelas bordas.
#[derive(Clone, Copy)]
struct Stretch {
    from: usize,
    to: usize,
    out: bool,
}

/// O fim do buraco que cobre `x` na linha `y`.
fn hole(holes: &[(usize, usize, usize, usize)], x: usize, y: usize) -> Option<usize> {
    holes.iter().filter(|(hx, hy, w, h)| (*hx..hx + w).contains(&x) && (*hy..hy + h).contains(&y)).map(|(hx, _, w, _)| hx + w).max()
}

fn stretches(photo: &[u32], wall: &[u32], y: usize, holes: &[(usize, usize, usize, usize)]) -> Vec<Stretch> {
    let mut out: Vec<Stretch> = Vec::new();
    let near: Vec<_> = holes.iter().copied().filter(|h| (h.1..h.1 + h.3).contains(&y)).collect();
    let (mut x, w) = (0, photo.len());
    while x < w {
        let end = match hole(&near, x, y) {
            Some(end) => end.min(w),
            None if behind(photo[x], wall[x]).is_some() => x + 1,
            None => {
                x += 1;
                continue;
            }
        };
        match out.last_mut() {
            Some(s) if s.to == x => s.to = end,
            _ => out.push(Stretch { from: x, to: end, out: false }),
        }
        x = end;
    }
    out
}

/// Escreve a linha: as janelas opacas, a sombra em preto e o resto vazio. Responde se há janela nela.
fn clear(photo: &mut [u32], wall: &[u32], y: usize, row: &[Stretch], holes: &[(usize, usize, usize, usize)]) -> bool {
    let near: Vec<_> = holes.iter().copied().filter(|h| (h.1..h.1 + h.3).contains(&y)).collect();
    let (mut x, mut any) = (0, false);
    let last = Stretch { from: photo.len(), to: photo.len(), out: true };
    for s in row.iter().filter(|s| s.out).chain([&last]) {
        any |= s.from > x;
        photo[x..s.from].iter_mut().for_each(|p| *p |= 0xff00_0000);
        for i in s.from..s.to {
            let shade = if near.is_empty() || hole(&near, i, y).is_none() { behind(photo[i], wall[i]).unwrap_or(0) } else { 0 };
            photo[i] = u32::from(shade) << 24;
        }
        x = s.to;
    }
    any
}

/// O ponto `p` é o fundo `w`, talvez com uma sombra em cima? Responde a força dela, de 0 a 255.
#[inline]
fn behind(p: u32, w: u32) -> Option<u8> {
    if (p ^ w) & 0xff_ffff == 0 {
        return Some(0);
    }
    let of = |c: u32| [(c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32];
    let (p, w) = (of(p), of(w));
    if p.iter().zip(&w).all(|(a, b)| (a - b).abs() <= 2) {
        return Some(0);
    }
    // A sombra escurece as três cores na mesma proporção, e nunca muito.
    let i = (0..3).max_by_key(|i| w[*i])?;
    if w[i] < 24 || p[i] * 100 < w[i] * 55 || p[i] >= w[i] {
        return None;
    }
    let same = (0..3).all(|c| (p[c] * w[i] - w[c] * p[i]).abs() <= 3 * w[i]);
    same.then(|| (255 - p[i] * 255 / w[i]) as u8)
}

/// Uma imagem comprimida de um jeito simples e rápido: repetições, cópias da linha de cima e pontos soltos.
#[derive(Default)]
struct Packed {
    size: (usize, usize),
    words: Vec<u32>,
}

const RUN: u32 = 1 << 30;
const ABOVE: u32 = 2 << 30;
const COUNT: u32 = RUN - 1;

impl Packed {
    fn new(image: &[u32], w: usize) -> Self {
        let mut words: Vec<u32> = Vec::new();
        // Onde está a conta dos pontos soltos em andamento.
        let mut loose: Option<usize> = None;
        let mut i = 0;
        while i < image.len() {
            let run = image[i..].iter().take_while(|p| **p == image[i]).count();
            let above = if i >= w { image[i..].iter().zip(&image[i - w..]).take_while(|(a, b)| a == b).count() } else { 0 };
            if above >= run && above > 1 {
                words.push(ABOVE | above as u32);
                i += above;
                loose = None;
            } else if run > 2 {
                words.extend([RUN | run as u32, image[i]]);
                i += run;
                loose = None;
            } else {
                match loose {
                    Some(at) => words[at] += 1,
                    None => {
                        loose = Some(words.len());
                        words.push(1);
                    }
                }
                words.push(image[i]);
                i += 1;
            }
        }
        words.shrink_to_fit();
        Packed { size: (w, image.len() / w.max(1)), words }
    }

    /// Desfaz em `out`, que tem de ser do mesmo tamanho.
    fn open(&self, out: &mut [u32]) -> bool {
        let (w, h) = self.size;
        if out.len() != w * h {
            return false;
        }
        let (mut i, mut words) = (0, self.words.iter().copied());
        while let Some(head) = words.next() {
            let n = (head & COUNT) as usize;
            match head & !COUNT {
                RUN => out[i..i + n].fill(words.next().unwrap_or(0)),
                // Pode ser mais de uma linha: a cópia usa o que ela mesma acabou de escrever.
                ABOVE => {
                    let mut at = i;
                    while at < i + n {
                        let some = w.min(i + n - at);
                        out.copy_within(at - w..at - w + some, at);
                        at += some;
                    }
                }
                _ => out[i..i + n].iter_mut().for_each(|p| *p = words.next().unwrap_or(0)),
            }
            i += n;
        }
        true
    }
}

/// Memória que o compositor também vê.
struct Shared {
    fd: OwnedFd,
    at: *mut u32,
    len: usize,
}

// Seguro: o endereço é só desta estrutura, que é a única a escrever nele.
unsafe impl Send for Shared {}

impl Shared {
    fn new(w: i32, h: i32) -> std::io::Result<Self> {
        let len = w.max(0) as usize * h.max(0) as usize;
        if len == 0 || len * 4 >= i32::MAX as usize {
            return Err(std::io::Error::other("tamanho de tela inesperado"));
        }
        let raw = unsafe { libc::memfd_create(c"wind-troca".as_ptr(), libc::MFD_CLOEXEC) };
        if raw < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        if unsafe { libc::ftruncate(fd.as_raw_fd(), len as i64 * 4) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let prot = libc::PROT_READ | libc::PROT_WRITE;
        let at = unsafe { libc::mmap(std::ptr::null_mut(), len * 4, prot, libc::MAP_SHARED, fd.as_raw_fd(), 0) };
        if at == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Shared { fd, at: at.cast(), len })
    }

    fn pixels(&mut self) -> &mut [u32] {
        // Seguro: `at` aponta para `len` pontos até o `drop`.
        unsafe { std::slice::from_raw_parts_mut(self.at, self.len) }
    }

    fn buffer(&self, (w, h): (i32, i32), format: wl_shm::Format, shm: &wl_shm::WlShm, qh: &QueueHandle<State>) -> wl_buffer::WlBuffer {
        let pool = shm.create_pool(self.fd.as_fd(), self.len as i32 * 4, qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, format, qh, ());
        pool.destroy();
        buffer
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.at.cast(), self.len * 4) };
    }
}

// Na tela.

/// Um recorte na tela.
struct Piece {
    surface: wl_surface::WlSurface,
    sub: wl_subsurface::WlSubsurface,
    view: WpViewport,
}

#[derive(Default)]
struct Screen {
    name: String,
    session: Option<ExtImageCopyCaptureSessionV1>,
    pixels: (i32, i32),
    turned: bool,
    good: bool,
    photo: Option<Shared>,
    /// A foto chegou, ou não vai chegar.
    done: bool,
    ready: bool,
    /// Tamanho da tela, em pontos da interface.
    room: (i32, i32),
    base: Option<(wl_surface::WlSurface, ZwlrLayerSurfaceV1)>,
    /// Uma folha transparente, por um instante, para o compositor dizer onde está o ponteiro.
    sheet: Option<(wl_surface::WlSurface, ZwlrLayerSurfaceV1)>,
    /// O ponteiro saiu na foto, neste ponto.
    pointer: Option<(f64, f64)>,
    leaving: Option<Piece>,
    arriving: Option<Piece>,
}

struct State {
    shm: wl_shm::WlShm,
    screens: Vec<Screen>,
    /// Quadros prontos para o próximo passo.
    beat: bool,
    configured: usize,
    pointer: Option<wl_pointer::WlPointer>,
    /// A placa de vídeo desenha o ponteiro por cima da tela, então ele não está na foto.
    apart: bool,
}

/// A troca na tela, do começo ao fim. Sai da tela quando a conexão fecha.
struct Show {
    queue: EventQueue<State>,
    st: State,
    /// As janelas da área nova entram junto. Sem o recorte delas, aparecem de uma vez.
    both: bool,
}

impl Show {
    fn start(trip: &Trip) -> Result<Self, Error> {
        let conn = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
        let qh = queue.handle();
        let sources: Sources = globals.bind(&qh, 1..=1, ())?;
        let captures: ExtImageCopyCaptureManagerV1 = globals.bind(&qh, 1..=1, ())?;
        let maker: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ())?;
        let joiner: wl_subcompositor::WlSubcompositor = globals.bind(&qh, 1..=1, ())?;
        let views: WpViewporter = globals.bind(&qh, 1..=1, ())?;
        let shell: ZwlrLayerShellV1 = globals.bind(&qh, 1..=4, ())?;
        let mut st =
            State { shm: globals.bind(&qh, 1..=1, ())?, screens: Vec::new(), beat: false, configured: 0, pointer: None, apart: false };
        let _seat: Option<wl_seat::WlSeat> = globals.bind(&qh, 1..=1, ()).ok();

        let list = globals.contents().with_list(|l| {
            let outputs = l.iter().filter(|g| g.interface == "wl_output");
            outputs.map(|g| (g.name, g.version.min(4))).collect::<Vec<_>>()
        });
        let none = maker.create_region(&qh, ());
        let mut looked = Vec::new();
        for (i, (name, version)) in list.into_iter().enumerate() {
            let output: wl_output::WlOutput = globals.registry().bind(name, version, &qh, i);
            let source = sources.create_source(&output, &qh, ());
            let session = captures.create_session(&source, Options::empty(), &qh, i);
            looked.push((output.clone(), source));
            // Entre o papel de parede e as janelas, na tela inteira.
            let base = maker.create_surface(&qh, ());
            let l = shell.get_layer_surface(&base, Some(&output), Layer::Bottom, "wind-troca".into(), &qh, i);
            l.set_anchor(Anchor::all());
            l.set_exclusive_zone(-1);
            l.set_keyboard_interactivity(KeyboardInteractivity::None);
            base.set_input_region(Some(&none));
            base.commit();
            st.screens.push(Screen { session: Some(session), base: Some((base, l)), ..Default::default() });
        }
        let end = Instant::now() + PATIENCE;
        queue.roundtrip(&mut st)?;
        let clear = Shared::new(1, 1)?.buffer((1, 1), wl_shm::Format::Argb8888, &st.shm, &qh);
        // O compositor tira o ponteiro da foto, menos quando ele mesmo o desenha, como em uma máquina virtual ou
        // durante uma gravação da tela.
        if let Some(pointer) = st.pointer.clone() {
            let ask: Vec<_> = looked.iter().map(|(_, s)| captures.create_pointer_cursor_session(s, &pointer, &qh, ())).collect();
            queue.roundtrip(&mut st)?;
            ask.iter().for_each(|a| a.destroy());
            if !st.apart {
                for (i, (output, _)) in looked.iter().enumerate() {
                    let surface = maker.create_surface(&qh, ());
                    let l = shell.get_layer_surface(&surface, Some(output), Layer::Overlay, "wind-troca-ponteiro".into(), &qh, Sheet(i));
                    l.set_anchor(Anchor::all());
                    l.set_exclusive_zone(-1);
                    surface.commit();
                    st.screens[i].sheet = Some((surface, l));
                }
                queue.roundtrip(&mut st)?;
                for s in &st.screens {
                    let Some((surface, _)) = &s.sheet else { continue };
                    let view = views.get_viewport(surface, &qh, ());
                    view.set_destination(s.room.0.max(1), s.room.1.max(1));
                    surface.attach(Some(&clear), 0, 0);
                    surface.damage_buffer(0, 0, 1, 1);
                    surface.commit();
                }
                queue.roundtrip(&mut st)?;
                for (surface, l) in st.screens.iter_mut().filter_map(|s| s.sheet.take()) {
                    l.destroy();
                    surface.destroy();
                }
            }
        }
        looked.iter().for_each(|(_, s)| s.destroy());
        while st.configured < st.screens.len() || st.screens.iter().any(|s| !s.done) {
            if !wait(&mut queue, &mut st, end)? {
                return Err("a foto da tela demorou".into());
            }
        }
        if !st.screens.iter().all(|s| s.ready && !s.turned) {
            return Err("não consegui a foto de todas as telas".into());
        }

        // Recorta as janelas de agora e abre o recorte guardado das que vão entrar.
        let mut there: Vec<Option<Shared>> = Vec::new();
        for s in &mut st.screens {
            let (name, pixels) = (s.name.clone(), s.pixels);
            let kept = std::thread::scope(|scope| {
                let job = scope.spawn(|| trip.there.and_then(|mark| stored(&name, pixels, trip.to.id, mark)));
                s.cut(trip).map(|_| job.join().ok().flatten())
            });
            there.push(kept?);
        }
        // Tudo ou nada: metade das telas de um jeito e metade de outro seria pior.
        let both = trip.there.is_none() || (trip.empty.is_some() && there.iter().all(Option::is_some));

        let State { screens, shm, .. } = &mut st;
        for (s, there) in screens.iter_mut().zip(there) {
            let Some((base, _)) = &s.base else { continue };
            let piece = |image: &Shared| {
                let surface = maker.create_surface(&qh, ());
                surface.set_input_region(Some(&none));
                let sub = joiner.get_subsurface(&surface, base, &qh, ());
                let view = views.get_viewport(&surface, &qh, ());
                surface.attach(Some(&image.buffer(s.pixels, wl_shm::Format::Argb8888, shm, &qh)), 0, 0);
                surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
                Piece { surface, sub, view }
            };
            s.leaving = s.photo.as_ref().map(piece);
            s.arriving = there.as_ref().filter(|_| both).map(piece);
            base.attach(Some(&clear), 0, 0);
            base.damage_buffer(0, 0, i32::MAX, i32::MAX);
            s.put(0.0, trip.forward);
        }
        none.destroy();
        // Quando o compositor responder, os recortes já estão embaixo das janelas.
        queue.roundtrip(&mut st)?;
        Ok(Show { queue, st, both })
    }

    fn play(&mut self, trip: &Trip, mine: u32) -> Result<(), Error> {
        let qh = self.queue.handle();
        let current = || *ROUND.lock().unwrap_or_else(|e| e.into_inner());
        {
            let round = ROUND.lock().unwrap_or_else(|e| e.into_inner());
            if *round != mine {
                return Ok(());
            }
            match &trip.empty {
                Some(empty) if self.both && trip.there.is_some() => empty.activate(),
                _ => trip.to.activate(),
            }
        }
        let start = Instant::now();
        loop {
            let t = start.elapsed().as_secs_f64() / time().as_secs_f64();
            if t >= 1.0 || current() != mine {
                break;
            }
            self.step(curve(t), trip.forward, &qh);
            // Uma tela que apagou, ou coberta por uma janela, não pede mais quadros.
            if !wait_beat(&mut self.queue, &mut self.st)? {
                break;
            }
        }
        self.step(1.0, trip.forward, &qh);
        self.queue.roundtrip(&mut self.st)?;
        Ok(())
    }

    fn step(&mut self, at: f64, forward: bool, qh: &QueueHandle<State>) {
        self.st.beat = false;
        if let Some((base, _)) = self.st.screens.iter().find_map(|s| s.base.as_ref()) {
            base.frame(qh, ());
        }
        self.st.screens.iter().for_each(|s| s.put(at, forward));
    }

    /// Tira tudo da tela e guarda o recorte da área que ficou para trás, para quando a pessoa voltar.
    fn keep(self, trip: &Trip) {
        let Show { queue, st, .. } = self;
        let mut photos: Vec<_> = st.screens.into_iter().filter_map(|s| Some((s.name, s.pixels.0, s.photo?))).collect();
        // A conexão fecha com a fila, e o que estava na tela sai junto.
        drop(queue);
        let packed: Vec<_> = photos.iter_mut().map(|(n, w, p)| (n.clone(), Packed::new(p.pixels(), *w as usize))).collect();
        drop(photos);
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let areas = &mut kept.get_or_insert_default().areas;
        for (name, p) in packed {
            areas.insert((trip.from.0, name), (trip.from.1, p));
        }
    }
}

/// O recorte guardado de uma área em um monitor, se as janelas dela ainda são as mesmas.
fn stored(monitor: &str, (w, h): (i32, i32), area: u32, mark: u64) -> Option<Shared> {
    // Sai de lá para ser aberto sem ninguém esperar. Volta um novo quando a pessoa deixar a área outra vez.
    let (_, p) =
        KEPT.lock().unwrap_or_else(|e| e.into_inner()).as_mut()?.areas.remove(&(area, monitor.to_string())).filter(|k| k.0 == mark)?;
    let mut out = Shared::new(w, h).ok()?;
    (p.size.0 == w as usize && p.open(out.pixels())).then_some(out)
}

fn time() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(n) = std::env::var("WIND_LENTO").ok().and_then(|n| n.parse::<u32>().ok()) {
        return TIME * n;
    }
    TIME
}

/// Espera o compositor pedir o próximo quadro.
fn wait_beat(queue: &mut EventQueue<State>, st: &mut State) -> Result<bool, Error> {
    let end = Instant::now() + PATIENCE;
    while !st.beat {
        if !wait(queue, st, end)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn wait(queue: &mut EventQueue<State>, st: &mut State, end: Instant) -> Result<bool, Error> {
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

impl Screen {
    /// O compositor disse o tamanho: reserva a memória e pede a foto.
    fn ask(&mut self, i: usize, shm: &wl_shm::WlShm, qh: &QueueHandle<State>) {
        if self.photo.is_some() || self.done {
            return;
        }
        let (Some(session), true, Ok(photo)) = (&self.session, self.good, Shared::new(self.pixels.0, self.pixels.1)) else {
            self.done = true;
            return;
        };
        let f = session.create_frame(qh, i);
        f.attach_buffer(&photo.buffer(self.pixels, wl_shm::Format::Xrgb8888, shm, qh));
        f.damage_buffer(0, 0, self.pixels.0, self.pixels.1);
        f.capture();
        self.photo = Some(photo);
    }

    /// Deixa na foto só as janelas.
    fn cut(&mut self, trip: &Trip) -> Result<(), Error> {
        let (pixels, room) = (self.pixels, self.room);
        let k = pixels.0 as f64 / room.0.max(1) as f64;
        let mine = trip.fixed.iter().filter(|(m, _)| m.as_ref().is_none_or(|m| *m == self.name));
        let holes = mine.map(|(_, (x, y, w, h))| (*x.max(&0), *y.max(&0), w + x.min(&0), h + y.min(&0)));
        let big = |n: i32| (n.max(0) as f64 * k).round() as usize;
        let holes: Vec<_> = holes.map(|(x, y, w, h)| (big(x), big(y), big(w), big(h))).collect();
        let Some(photo) = self.photo.as_mut() else { return Ok(()) };
        let mut wall = vec![0u32; photo.len];
        let key = (trip.wallpaper.clone(), pixels.0, pixels.1);
        let known = {
            let kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
            kept.as_ref().and_then(|k| k.walls.iter().find(|w| w.0 == key)).map(|w| w.1.clone())
        };
        match known {
            Some(p) => {
                p.open(&mut wall);
            }
            None => {
                wl::wallpaper(&trip.wallpaper, pixels.0, pixels.1, &mut wall)?;
                let p = Arc::new(Packed::new(&wall, pixels.0 as usize));
                let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
                let walls = &mut kept.get_or_insert_default().walls;
                walls.retain(|w| w.0.0 == key.0);
                walls.push((key, p));
            }
        }
        cut(photo.pixels(), &wall, pixels.0 as usize, &holes);
        patch(photo.pixels(), pixels.0 as usize, &holes, false);
        if let Some((x, y)) = self.pointer {
            patch(photo.pixels(), pixels.0 as usize, &[around((x * k, y * k), trip.pointer as f64 * k)], true);
        }
        Ok(())
    }

    /// Põe os recortes no ponto do caminho em que estão, de 0 a 1.
    fn put(&self, at: f64, forward: bool) {
        let Some((base, _)) = &self.base else { return };
        let ((w, h), (pw, ph)) = (self.room, (self.pixels.0 as f64, self.pixels.1 as f64));
        for (piece, arriving) in [(&self.leaving, false), (&self.arriving, true)] {
            let Some(p) = piece else { continue };
            let (x, from, width) = part(w, (w as f64 * at).round() as i32, forward, arriving);
            // Um recorte não pode ter largura zero: fora da tela, sobra uma coluna, que quase nunca tem janela.
            let (from, width) = (from.min(w - 1), width.max(1));
            let k = pw / w as f64;
            p.view.set_source(from as f64 * k, 0.0, (width as f64 * k).min(pw - from as f64 * k), ph);
            p.view.set_destination(width, h);
            p.sub.set_position(x.min(w - 1), 0);
            p.surface.commit();
        }
        base.commit();
    }
}

impl Dispatch<wl_output::WlOutput, usize> for State {
    fn event(st: &mut Self, _: &wl_output::WlOutput, ev: wl_output::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>) {
        let Some(s) = st.screens.get_mut(*i) else { return };
        match ev {
            wl_output::Event::Geometry { transform, .. } => s.turned = transform != WEnum::Value(wl_output::Transform::Normal),
            wl_output::Event::Name { name } => s.name = name,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, usize> for State {
    fn event(st: &mut Self, _: &ExtImageCopyCaptureSessionV1, ev: session::Event, i: &usize, _: &Connection, qh: &QueueHandle<Self>) {
        let State { screens, shm, .. } = st;
        let Some(s) = screens.get_mut(*i) else { return };
        match ev {
            session::Event::BufferSize { width, height } if s.photo.is_none() => s.pixels = (width as i32, height as i32),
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
            layer::Event::Closed => s.base = None,
            _ => {}
        }
    }
}

/// A folha de uma tela.
struct Sheet(usize);

impl Dispatch<ZwlrLayerSurfaceV1, Sheet> for State {
    fn event(st: &mut Self, l: &ZwlrLayerSurfaceV1, ev: layer::Event, i: &Sheet, _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            layer::Event::Configure { serial, .. } => l.ack_configure(serial),
            layer::Event::Closed => st.screens[i.0].sheet = None,
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(st: &mut Self, seat: &wl_seat::WlSeat, ev: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(all) } = ev
            && all.contains(wl_seat::Capability::Pointer)
            && st.pointer.is_none()
        {
            st.pointer = Some(seat.get_pointer(qh, ()));
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(st: &mut Self, _: &wl_pointer::WlPointer, ev: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_pointer::Event::Enter { surface, surface_x, surface_y, .. } = ev
            && let Some(s) = st.screens.iter_mut().find(|s| s.sheet.as_ref().is_some_and(|(sheet, _)| *sheet == surface))
        {
            s.pointer = Some((surface_x, surface_y));
        }
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, ()> for State {
    fn event(st: &mut Self, _: &ExtImageCopyCaptureCursorSessionV1, ev: cursor::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        st.apart |= matches!(ev, cursor::Event::Enter);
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
    fn nothing_leaves_its_screen() {
        for (forward, arriving) in [(true, true), (true, false), (false, true), (false, false)] {
            for gone in [-5, 0, 300, 1920, 4000] {
                let (x, from, w) = part(1920, gone, forward, arriving);
                assert!(x >= 0 && w >= 0 && x + w <= 1920 && from + w <= 1920, "{gone} {forward} {arriving}");
            }
        }
        // As que entram encostam nas que saem, sem vão nem sobra.
        assert_eq!((part(1920, 500, true, false), part(1920, 500, true, true)), ((0, 500, 1420), (1420, 0, 500)));
        assert_eq!((part(1920, 500, false, false), part(1920, 500, false, true)), ((500, 0, 1420), (0, 1420, 500)));
        assert_eq!((curve(0.0), curve(1.0)), (0.0, 1.0));
    }

    #[test]
    fn keeps_only_the_windows() {
        let (w, h) = (40, 30);
        // Um papel de parede em degradê, com uma janela que tem dentro um pedaço da mesma cor dele e sombra em volta.
        let wall: Vec<u32> = (0..w * h).map(|i| 0x60_5040 + ((i % w) as u32) * 0x01_0101).collect();
        let mut photo = wall.clone();
        let at = |x: usize, y: usize| y * w + x;
        for y in 6..22 {
            for x in 8..30 {
                let dark = |c: u32| (c & 255) * 3 / 4 | ((c >> 8 & 255) * 3 / 4) << 8 | ((c >> 16 & 255) * 3 / 4) << 16;
                photo[at(x, y)] = dark(wall[at(x, y)]);
            }
        }
        for y in 8..20 {
            for x in 10..28 {
                photo[at(x, y)] = 0x10_1010;
            }
        }
        photo[at(15, 12)] = wall[at(15, 12)];
        // Um ícone da área de trabalho.
        photo[at(2, 2)] = 0xff_0000;
        assert!(cut(&mut photo, &wall, w, &[(1, 1, 3, 3)]));
        assert_eq!((photo[at(0, 0)], photo[at(2, 2)], photo[at(12, 10)]), (0, 0, 0xff10_1010));
        assert_eq!(photo[at(15, 12)], wall[at(15, 12)] | 0xff00_0000);
        let shade = photo[at(9, 7)];
        assert!(shade & 0xff_ffff == 0 && (58..=70).contains(&(shade >> 24)), "{shade:x}");
        // Sem janela nenhuma, não sobra nada.
        let mut bare = wall.clone();
        assert!(!cut(&mut bare, &wall, w, &[]) && bare.iter().all(|p| *p == 0));
    }

    #[test]
    fn our_pieces_do_not_travel_with_the_windows() {
        let (w, h) = (20, 20);
        let wall = vec![0x80_8080; w * h];
        let mut photo = wall.clone();
        (0..w * h).filter(|i| i / w >= 4 && i % w >= 6).for_each(|i| photo[i] = 0x11_2233);
        // Uma peça no meio da janela, outra na quina de baixo e outra metade para fora.
        let holes = [(9, 10, 4, 3), (15, 15, 5, 3), (4, 5, 4, 2)];
        for (x, y, wide, high) in holes {
            (y..y + high).for_each(|y| photo[y * w + x..][..wide].fill(0xff_ffff));
        }
        cut(&mut photo, &wall, w, &holes);
        patch(&mut photo, w, &holes, false);
        assert!(!photo.contains(&0xffff_ffff));
        assert_eq!((photo[11 * w + 10], photo[16 * w + 19], photo[5 * w + 5]), (0xff11_2233, 0xff11_2233, 0));
    }

    #[test]
    fn the_pointer_stays_behind() {
        let (w, h) = (60, 60);
        let window = 0xff11_2233u32;
        // Uma janela da coluna 20 em diante e da linha 20 em diante, com o ponteiro branco em cinco lugares.
        for (x, y) in [(40, 40), (5, 5), (18, 40), (40, 18), (18, 18)] {
            let clean: Vec<u32> = (0..w * h).map(|i| if i % w >= 20 && i / w >= 20 { window } else { 0 }).collect();
            let mut photo = clean.clone();
            (y..y + 6).for_each(|y| photo[y * w + x..][..5].fill(0xffff_ffff));
            // O contorno macio dele passa por sombra.
            (y..y + 6).filter(|y| *y < 20).for_each(|y| photo[y * w + x + 5] = 0x4000_0000);
            patch(&mut photo, w, &[around((x as f64, y as f64), 6.0)], true);
            let left = photo.iter().filter(|p| [0xffff_ffff, 0x4000_0000].contains(*p)).count();
            // Só na quina pode sobrar um pouco dele, e a janela nunca perde nada.
            assert!(left == 0 || (x, y) == (18, 18), "{x},{y}: {left}");
            assert!(photo.iter().zip(&clean).all(|(a, b)| *b == 0 || *a != 0), "{x},{y}");
        }
    }

    #[test]
    fn packs_and_opens_the_same_image() {
        let mut seed = 7u32;
        let image: Vec<u32> = (0..64 * 48)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if (i / 64) % 7 == 3 { seed } else { (i as u32 / 300) * 3 }
            })
            .collect();
        let p = Packed::new(&image, 64);
        let mut out = vec![1; image.len()];
        assert!(p.open(&mut out) && out == image && p.words.len() < image.len() / 2);
        assert!(!p.open(&mut [0; 3]));
    }
}
