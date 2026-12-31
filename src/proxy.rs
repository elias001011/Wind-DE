//! Um intermediário entre o gravador e o compositor que muda uma coisa só: "com o ponteiro" vira "sem o ponteiro".
//!
//! O wf-recorder sempre pede a imagem com o ponteiro e não tem opção para isso. Aqui só passam pedidos e avisos,
//! nunca a imagem, que fica na memória da placa. Existe apenas durante uma gravação sem ponteiro.

use gtk::glib;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

const MANAGER: &[u8] = b"zwlr_screencopy_manager_v1\0";
/// O objeto que todo cliente começa conhecendo.
const DISPLAY: u32 = 1;
/// Quantos arquivos cabem em um recado, pela biblioteca do Wayland.
const FILES: usize = 28;

pub struct Proxy {
    /// Para a variável WAYLAND_DISPLAY do gravador.
    pub name: PathBuf,
    stop: UnixStream,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Proxy {
    pub fn start() -> io::Result<Self> {
        let name = glib::user_runtime_dir().join(format!("wind-gravador-{}", glib::uuid_string_random()));
        let door = UnixListener::bind(&name)?;
        let (stop, wake) = UnixStream::pair()?;
        let display = std::env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
        let real = glib::user_runtime_dir().join(display);
        let worker = std::thread::spawn(move || {
            let mut fds = [door.as_raw_fd(), wake.as_raw_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
            loop {
                if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
                    if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted { continue; }
                    break;
                }
                // Fechar o socket de sinal acorda o vigia sem nova conexão nem polling.
                if fds[1].revents != 0 { break; }
                if fds[0].revents & libc::POLLIN == 0 { break; }
                let Ok((client, _)) = door.accept() else { break };
                let Ok(server) = UnixStream::connect(&real) else { continue };
                std::thread::spawn(move || carry(client, server));
            }
        });
        Ok(Proxy { name, stop, worker: Some(worker) })
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        let _ = self.stop.shutdown(std::net::Shutdown::Both);
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
        let _ = std::fs::remove_file(&self.name);
    }
}

/// Leva os recados dos dois lados até um deles fechar.
fn carry(client: UnixStream, server: UnixStream) {
    let mut filter = Filter::default();
    let mut waiting = Files::new();
    let (c, s) = (client.as_raw_fd(), server.as_raw_fd());
    let mut fds = [c, s].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
    loop {
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        for (from, to, asks) in [(c, s, true), (s, c, false)] {
            let ready = fds.iter().find(|f| f.fd == from).is_some_and(|f| f.revents != 0);
            if !ready {
                continue;
            }
            let Some((data, files)) = receive(from) else { return };
            if !asks {
                if send(to, &data, &files).is_err() {
                    return;
                }
                continue;
            }
            // Os arquivos vão com o primeiro recado inteiro: podem chegar antes dele, nunca depois.
            waiting.extend(files);
            let Some(data) = filter.pass(&data) else { return };
            if !data.is_empty() && send(to, &data, &std::mem::take(&mut waiting)).is_err() {
                return;
            }
        }
    }
}

type Files = Vec<OwnedFd>;

fn receive(fd: RawFd) -> Option<(Vec<u8>, Files)> {
    let mut data = vec![0u8; 4096];
    let mut room = [0u64; 32];
    let mut part = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
    let mut m: libc::msghdr = unsafe { std::mem::zeroed() };
    m.msg_iov = &mut part;
    m.msg_iovlen = 1;
    m.msg_control = room.as_mut_ptr().cast();
    m.msg_controllen = std::mem::size_of_val(&room) as _;
    let n = unsafe { libc::recvmsg(fd, &mut m, libc::MSG_CMSG_CLOEXEC) };
    let mut files = Vec::new();
    // O kernel já entregou os arquivos: todos ganham dono, mesmo que o recado não sirva.
    unsafe {
        let mut c = libc::CMSG_FIRSTHDR(&m);
        while n >= 0 && !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let bytes = (*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                let at = libc::CMSG_DATA(c).cast::<RawFd>();
                files.extend((0..bytes / 4).map(|i| OwnedFd::from_raw_fd(at.add(i).read_unaligned())));
            }
            c = libc::CMSG_NXTHDR(&m, c);
        }
    }
    if n <= 0 || m.msg_flags & libc::MSG_CTRUNC != 0 {
        return None;
    }
    data.truncate(n as usize);
    Some((data, files))
}

fn send(fd: RawFd, mut data: &[u8], files: &Files) -> io::Result<()> {
    let raw: Vec<RawFd> = files.iter().map(AsRawFd::as_raw_fd).collect();
    let mut room = [0u64; 32];
    if raw.len() > FILES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "muitos descritores de arquivo"));
    }
    let mut with = !raw.is_empty();
    while !data.is_empty() {
        let mut part = libc::iovec { iov_base: data.as_ptr().cast_mut().cast(), iov_len: data.len() };
        let mut m: libc::msghdr = unsafe { std::mem::zeroed() };
        m.msg_iov = &mut part;
        m.msg_iovlen = 1;
        if with {
            let bytes = std::mem::size_of_val(&raw[..]) as u32;
            m.msg_control = room.as_mut_ptr().cast();
            unsafe {
                m.msg_controllen = libc::CMSG_SPACE(bytes) as _;
                let c = libc::CMSG_FIRSTHDR(&m);
                (*c).cmsg_level = libc::SOL_SOCKET;
                (*c).cmsg_type = libc::SCM_RIGHTS;
                (*c).cmsg_len = libc::CMSG_LEN(bytes) as _;
                std::ptr::copy_nonoverlapping(raw.as_ptr().cast::<u8>(), libc::CMSG_DATA(c), bytes as usize);
            }
        }
        let n = unsafe { libc::sendmsg(fd, &m, libc::MSG_NOSIGNAL) };
        if n < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "socket fechado"));
        }
        with = false;
        data = &data[n as usize..];
    }
    Ok(())
}

/// Acompanha os pedidos do cliente. Um recado é: objeto (4 bytes), pedido (2), tamanho (2) e os dados.
#[derive(Default)]
struct Filter {
    registry: Option<u32>,
    manager: Option<u32>,
    /// O que chegou de um recado que ainda não terminou.
    rest: Vec<u8>,
}

impl Filter {
    /// Devolve os recados inteiros, já trocados. O pedaço que sobrar espera o resto.
    fn pass(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        self.rest.extend_from_slice(data);
        let mut at = 0;
        while let Some(size) = word(&self.rest, at + 4).map(|w| (w >> 16) as usize) {
            if size < 8 {
                // Não é a conversa que se conhece.
                return None;
            }
            if self.rest.len() < at + size {
                break;
            }
            self.look(at, at + size);
            at += size;
        }
        let more = self.rest.split_off(at);
        Some(std::mem::replace(&mut self.rest, more))
    }

    fn look(&mut self, from: usize, to: usize) {
        let m = &mut self.rest[from..to];
        let (object, request) = (word(m, 0).unwrap_or(0), word(m, 4).unwrap_or(0) & 0xffff);
        if object == DISPLAY && request == 1 {
            // wl_display.get_registry(novo)
            self.registry = word(m, 8);
        } else if Some(object) == self.registry && request == 0 {
            // wl_registry.bind(número, interface, versão, novo)
            let long = word(m, 12).unwrap_or(0) as usize;
            if m.get(16..).and_then(|m| m.get(..long)) == Some(MANAGER) {
                self.manager = word(m, 16 + long.next_multiple_of(4) + 4);
            }
        } else if Some(object) == self.manager && request <= 1 {
            // capture_output e capture_output_region(novo, ponteiro, monitor, ...)
            if let Some(b) = m.get_mut(12..16) {
                b.fill(0);
            }
        }
    }
}

fn word(m: &[u8], at: usize) -> Option<u32> {
    m.get(at..at + 4).map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(object: u32, request: u32, words: &[u32]) -> Vec<u8> {
        let size = 8 + 4 * words.len() as u32;
        [object, size << 16 | request].iter().chain(words).flat_map(|w| w.to_ne_bytes()).collect()
    }

    fn bind(registry: u32, name: &[u8], new: u32) -> Vec<u8> {
        let mut text = name.to_vec();
        text.resize(name.len().next_multiple_of(4), 0);
        let mut words = vec![7, name.len() as u32];
        words.extend(text.chunks(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])));
        words.extend([3, new]);
        message(registry, 0, &words)
    }

    #[test]
    fn hides_only_the_pointer() {
        let before = [
            message(1, 1, &[2]),
            bind(2, b"wl_output\0", 3),
            bind(2, MANAGER, 9),
            // Um recado comprido, de outro objeto.
            message(5, 1, &[1; 300]),
            message(9, 0, &[20, 1, 3]),
            message(9, 1, &[21, 1, 3, 10, 10, 640, 360]),
            message(8, 0, &[22, 1, 3]),
        ];
        let after = [
            before[0].clone(),
            before[1].clone(),
            before[2].clone(),
            before[3].clone(),
            message(9, 0, &[20, 0, 3]),
            message(9, 1, &[21, 0, 3, 10, 10, 640, 360]),
            before[6].clone(),
        ]
        .concat();
        // Em pedaços de qualquer tamanho, e tudo junto.
        for size in [1, 10, 100, 4096] {
            let mut f = Filter::default();
            let out: Vec<u8> = before.concat().chunks(size).flat_map(|c| f.pass(c).unwrap()).collect();
            assert_eq!((out == after, f.manager), (true, Some(9)));
        }
    }
}
