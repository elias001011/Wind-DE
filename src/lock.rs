//! Tela de bloqueio (protocolo ext-session-lock).
//!
//! São dois processos, separados da interface:
//! - o vigia (`wind-shell bloquear`), que não desenha nada e reabre a tela se ela cair;
//! - a tela em si, que pede a senha.
//!
//! Quem esconde a área de trabalho é o compositor. Se a tela de bloqueio cair, ele continua
//! mostrando uma tela vazia até outra tela de bloqueio assumir e liberar com a senha certa.

use crate::clock::Clock;
use crate::front::{self, Front};
use crate::i18n::tr;
use crate::pam::{self, Answer};
use crate::secret::{self, Secret};
use crate::{bus, config, net, power, ui};
use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4_session_lock::Instance;
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const SCREEN: &str = "--tela-de-bloqueio";
/// Sem papel de parede e sem falar com o sistema: usada depois de quedas seguidas.
const SIMPLE: &str = "simples";

/// Saídas da tela para o vigia. Qualquer outra coisa conta como queda.
const UNLOCKED: i32 = 0;
const TAKEN: i32 = 40;
const UNSUPPORTED: i32 = 41;

/// Este programa, mesmo que tenha sido atualizado enquanto rodava.
pub fn own_program() -> PathBuf {
    std::env::current_exe().ok().filter(|p| p.is_file()).unwrap_or_else(|| "wind-shell".into())
}

/// Bloqueia a partir da interface. O vigia sobrevive a uma queda dela.
pub fn start() -> std::io::Result<()> {
    if !pam::ready() {
        return Err(std::io::Error::other(format!("falta o arquivo /etc/pam.d/{}", pam::SERVICE)));
    }
    let mut c = Command::new(own_program());
    c.arg("bloquear").stdin(Stdio::null());
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        })
    };
    let mut child = c.spawn()?;
    // Recolhe o processo quando terminar, sem segurar a interface.
    std::thread::Builder::new().stack_size(64 * 1024).spawn(move || child.wait())?;
    Ok(())
}

// O vigia.

/// O que fazer depois que a tela de bloqueio terminou.
#[derive(Debug, PartialEq)]
enum Next {
    /// Senha certa, ou nada a vigiar.
    Stop,
    /// Não deu para bloquear nem uma vez.
    GiveUp(&'static str),
    Again {
        wait: Duration,
        simple: bool,
    },
}

/// `locked`: o compositor já tinha confirmado o bloqueio em alguma tentativa.
/// Daí em diante só a senha certa encerra: desistir deixaria a pessoa presa numa tela vazia.
fn decide(code: Option<i32>, locked: bool, falls: u32) -> Next {
    match code {
        Some(UNLOCKED) => return Next::Stop,
        Some(UNSUPPORTED) if !locked => return Next::GiveUp("este compositor não aceita telas de bloqueio"),
        Some(TAKEN) if !locked && falls >= 3 => return Next::GiveUp("a tela já está bloqueada por outro programa"),
        _ => {}
    }
    let wait = match falls {
        0..=1 => 0,
        2..=5 => 300,
        6..=20 => 1000,
        _ => 5000,
    };
    Next::Again { wait: Duration::from_millis(wait), simple: falls >= 3 }
}

fn compositor_alive() -> bool {
    let name = PathBuf::from(std::env::var_os("WAYLAND_DISPLAY").unwrap_or("wayland-0".into()));
    let path = if name.is_absolute() { name } else { glib::user_runtime_dir().join(name) };
    UnixStream::connect(path).is_ok()
}

/// Um bloqueio por vez em cada sessão.
fn only_one() -> Option<std::fs::File> {
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default().replace('/', "_");
    let f =
        std::fs::File::options().create(true).append(true).open(glib::user_runtime_dir().join(format!("wind-bloqueio-{display}"))).ok()?;
    let r = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    (r == 0).then_some(f)
}

/// A tela está bloqueada agora?
pub fn active() -> bool {
    only_one().is_none()
}

pub fn supervise() -> glib::ExitCode {
    if !pam::ready() {
        eprintln!("wind-shell: não bloqueei: falta /etc/pam.d/{}, e sem ele nenhuma senha seria aceita", pam::SERVICE);
        return glib::ExitCode::FAILURE;
    }
    let Some(_one) = only_one() else { return glib::ExitCode::SUCCESS };
    // Pedidos de encerrar ou de liberar são para a tela, não para o vigia.
    for s in [libc::SIGUSR1, libc::SIGHUP, libc::SIGINT, libc::SIGTERM, libc::SIGPIPE] {
        unsafe { libc::signal(s, libc::SIG_IGN) };
    }
    let (mut locked, mut falls, mut simple) = (false, 0u32, false);
    loop {
        let begin = Instant::now();
        let mut c = Command::new(own_program());
        c.arg(SCREEN).stdin(Stdio::null()).stdout(Stdio::piped());
        if simple {
            c.arg(SIMPLE);
        }
        let code = match c.spawn() {
            Ok(mut child) => {
                // A tela escreve uma letra quando o compositor confirma o bloqueio.
                let mut said = [0u8; 1];
                if let Some(mut out) = child.stdout.take()
                    && std::io::Read::read(&mut out, &mut said).is_ok_and(|n| n > 0)
                {
                    locked = true;
                }
                child.wait().ok().and_then(|s| s.code())
            }
            Err(e) => {
                eprintln!("wind-shell: tela de bloqueio: {e}");
                None
            }
        };
        falls = if begin.elapsed() > Duration::from_secs(20) { 1 } else { falls + 1 };
        match decide(code, locked, falls) {
            Next::Stop => return glib::ExitCode::SUCCESS,
            Next::GiveUp(why) => {
                eprintln!("wind-shell: não bloqueei: {why}");
                return glib::ExitCode::FAILURE;
            }
            Next::Again { wait, simple: s } => {
                if !compositor_alive() {
                    return glib::ExitCode::FAILURE; // a sessão acabou
                }
                eprintln!("wind-shell: a tela de bloqueio caiu ({code:?}); abrindo de novo");
                simple = s;
                std::thread::sleep(wait);
            }
        }
    }
}

// A tela.

struct Screen {
    lock: Instance,
    /// Todos os monitores mostram o mesmo campo.
    buffer: gtk::PasswordEntryBuffer,
    faces: RefCell<Vec<Face>>,
    busy: Cell<bool>,
    greeter_available: Cell<bool>,
    /// Enter com o campo vazio pede confirmação, para contas sem senha.
    empty_once: Cell<bool>,
    login: String,
    name: String,
    clock: Clock,
    wallpaper: Option<PathBuf>,
    net: RefCell<Option<net::Status>>,
    battery: Cell<Option<(f64, bool)>>,
    app_loop: glib::MainLoop,
}

struct Face {
    monitor: gdk::Monitor,
    window: gtk::Window,
    look: Front,
    switcher: gtk::Button,
}

pub fn screen(simple: bool) -> glib::ExitCode {
    secret::protect();
    let look = config::look(None);
    if !ui::prepare(&look) || !gtk4_session_lock::is_supported() {
        // Sem tela ou sem suporte. O vigia sabe distinguir de uma queda.
        return glib::ExitCode::from(UNSUPPORTED as u8);
    }
    let Some((login, name)) = pam::account(unsafe { libc::getuid() }) else { return glib::ExitCode::FAILURE };
    let me = Rc::new(Screen {
        lock: Instance::new(),
        buffer: gtk::PasswordEntryBuffer::new(),
        faces: RefCell::default(),
        busy: Cell::new(false),
        greeter_available: Cell::new(false),
        empty_once: Cell::new(false),
        login,
        name,
        clock: Clock::default(),
        wallpaper: (!simple).then(|| look.lock_wallpaper().to_path_buf()).filter(|w| w.is_file()),
        net: RefCell::default(),
        battery: Cell::default(),
        app_loop: glib::MainLoop::new(None, false),
    });
    let code = Rc::new(Cell::new(1));

    let m = me.clone();
    me.lock.connect_monitor(move |_, monitor| m.cover(monitor));
    let m = me.clone();
    me.lock.connect_locked(move |_| {
        let mut out = std::io::stdout();
        let _ = out.write_all(b"b").and_then(|_| out.flush());
        if !simple {
            m.watch_system();
        }
    });
    let (m, c) = (me.clone(), code.clone());
    me.lock.connect_failed(move |_| {
        c.set(TAKEN);
        m.app_loop.quit();
    });
    let (m, c) = (me.clone(), code.clone());
    me.lock.connect_unlocked(move |_| {
        // Só sai depois de o compositor receber o pedido; sair antes contaria como queda.
        if let Some(d) = gdk::Display::default() {
            d.sync();
        }
        c.set(UNLOCKED);
        let (m, m2) = (m.clone(), m.clone());
        glib::timeout_add_local_once(Duration::from_secs(1), move || m2.app_loop.quit());
        glib::spawn_future_local(async move {
            session_hint(false).await;
            m.app_loop.quit();
        });
    });
    // Um pedido de outro processo não prova que quem está diante da tela sabe a senha.
    unsafe { libc::signal(libc::SIGUSR1, libc::SIG_IGN) };

    me.lock.lock();
    me.clock.sync();
    if code.get() != TAKEN {
        me.app_loop.run();
    }
    glib::ExitCode::from(code.get() as u8)
}

impl Screen {
    /// Só chamado depois de PAM confirmar a senha desta conta.
    fn release(&self) {
        self.lock.unlock();
    }

    /// Cria a tela de um monitor. Vale também para os que forem ligados durante o bloqueio.
    fn cover(self: &Rc<Self>, monitor: &gdk::Monitor) {
        let window = gtk::Window::builder().css_classes(["wind-lock"]).build();
        let look = front::build(&window, monitor, self.wallpaper.as_deref(), &self.clock, &self.buffer);
        look.name.set_label(&self.name);
        let m = Rc::downgrade(self);
        look.on_enter(move |f| {
            if let Some(m) = m.upgrade() {
                m.submit(f);
            }
        });
        let (m, n) = (Rc::downgrade(self), Rc::downgrade(self));
        look.on_keys(
            &window,
            move || {
                if let Some(m) = m.upgrade().filter(|m| !m.busy.get()) {
                    m.empty_once.set(false);
                    m.say(front::caps_note(secret::caps_lock()));
                }
            },
            move |on| {
                if let Some(m) = n.upgrade().filter(|m| !m.busy.get()) {
                    m.say(front::caps_note(on));
                }
            },
        );

        // Só aparece se o gerenciador de entrada oferece outra sessão gráfica no mesmo assento.
        let switcher = gtk::Button::builder().label(tr("Trocar de usuário")).css_classes(["lock-pick"])
            .halign(gtk::Align::Center).visible(self.greeter_available.get()).sensitive(!self.busy.get()).build();
        let (m, field) = (Rc::downgrade(self), look.field.clone());
        switcher.connect_clicked(move |_| {
            let Some(m) = m.upgrade().filter(|m| !m.busy.get()) else { return };
            drop(Secret::take(&field));
            m.empty_once.set(false);
            m.set_busy(true);
            glib::spawn_future_local(async move {
                let ok = match bus::system().await {
                    Some(c) => power::switch_to_greeter(&c).await,
                    None => false,
                };
                m.set_busy(false);
                if !ok {
                    m.say(tr("Não consegui abrir a tela de entrada."));
                } else {
                    m.say("");
                }
                // Nunca pede a liberação deste bloqueio. Ao voltar, a senha desta conta é exigida.
            });
        });
        look.form.append(&switcher);

        // Um monitor que sai e volta ganha uma tela nova.
        self.faces.borrow_mut().retain(|f| f.monitor.is_valid() && &f.monitor != monitor);
        self.lock.assign_window_to_monitor(&window, monitor);
        self.faces.borrow_mut().push(Face { monitor: monitor.clone(), window, look, switcher });
        self.show_system();
    }

    fn say(&self, text: &str) {
        self.faces.borrow().iter().for_each(|f| f.look.note.set_label(text));
    }

    fn set_busy(&self, on: bool) {
        self.busy.set(on);
        for f in self.faces.borrow().iter() {
            f.look.go.set_sensitive(!on);
            f.look.field.set_editable(!on);
            f.switcher.set_sensitive(!on);
        }
    }

    fn submit(self: &Rc<Self>, field: &gtk::Text) {
        if self.busy.get() {
            return;
        }
        let password = Secret::take(field);
        if password.is_empty() && !self.empty_once.replace(true) {
            return self.say(tr("Digite a senha. Se a conta não tem senha, aperte Enter de novo."));
        }
        self.empty_once.set(false);
        self.set_busy(true);
        self.say(tr("Conferindo…"));
        let (tx, rx) = async_channel::unbounded::<Result<Answer, String>>();
        let (login, me) = (self.login.clone(), self.clone());
        let started = std::thread::Builder::new().spawn(move || {
            let notes = tx.clone();
            let answer = pam::check(pam::SERVICE, &login, &password, &|m| {
                let _ = notes.try_send(Err(m));
            });
            drop(password);
            let _ = tx.try_send(Ok(answer));
        });
        if started.is_err() {
            self.set_busy(false);
            return self.say(tr("Não consegui conferir a senha. Tente de novo."));
        }
        glib::spawn_future_local(async move {
            let mut from_system = String::new();
            // Se a thread morrer sem responder, conta como falha e nunca como senha certa.
            let answer = loop {
                match rx.recv().await {
                    Ok(Ok(a)) => break a,
                    Ok(Err(text)) if !text.is_empty() => {
                        me.say(&text);
                        from_system = text;
                    }
                    Ok(Err(_)) => {}
                    Err(_) => break Answer::Broken,
                }
            };
            if answer == Answer::Right {
                me.say("");
                return me.release();
            }
            me.set_busy(false);
            me.say(match answer {
                _ if !from_system.is_empty() => &from_system,
                Answer::Wait => tr("Muitas tentativas. Espere um pouco."),
                Answer::Broken => tr("Não consegui conferir a senha. Tente de novo."),
                _ => tr("Senha errada"),
            });
            for f in me.faces.borrow().iter().filter(|f| f.window.is_active()) {
                f.look.field.grab_focus();
            }
        });
    }

    // Rede e bateria no canto, e o pedido de liberar do sistema.

    fn watch_system(self: &Rc<Self>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            session_hint(true).await;
            let Some(c) = bus::system().await else { return };
            // SetLockedHint é informativo. Um sinal Unlock do logind não substitui o PAM.
            if std::env::var_os("WIND_NESTED").is_none() && power::has_greeter(&c).await {
                me.greeter_available.set(true);
                for face in me.faces.borrow().iter() {
                    face.switcher.set_visible(true);
                }
            }
            let (m, c2) = (me.clone(), c.clone());
            let update = move || {
                let (m, c) = (m.clone(), c2.clone());
                glib::spawn_future_local(async move {
                    *m.net.borrow_mut() = Some(net::status(&c).await);
                    m.battery.set(power::battery(&c).await);
                    m.show_system();
                });
            };
            // Uma vez por minuto, junto com o relógio.
            me.clock.on_tick(update);
        });
    }

    fn show_system(&self) {
        let net = self.net.borrow();
        for f in self.faces.borrow().iter() {
            f.look.show_system(net.as_ref(), self.battery.get());
        }
    }
}

/// Conta ao logind se a sessão está bloqueada, para outros programas saberem.
async fn session_hint(on: bool) {
    if std::env::var_os("WIND_NESTED").is_none()
        && let Some(c) = bus::system().await
        && let Some(s) = power::session(&c).await
    {
        let _ = bus::call(&c, &s, "org.freedesktop.login1.Session", "SetLockedHint", Some(&(on,).to_variant())).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_a_senha_certa_encerra_depois_de_bloqueado() {
        for code in [None, Some(1), Some(TAKEN), Some(UNSUPPORTED), Some(101), Some(134)] {
            for falls in [1, 3, 10, 1_000_000] {
                assert!(matches!(decide(code, true, falls), Next::Again { .. }), "{code:?} {falls}");
            }
        }
        assert_eq!(decide(Some(UNLOCKED), true, 1), Next::Stop);
    }

    #[test]
    fn queda_antes_de_confirmar_tambem_volta() {
        // O compositor pode ter bloqueado sem dar tempo de avisar.
        assert!(matches!(decide(None, false, 50), Next::Again { .. }));
        assert!(matches!(decide(Some(1), false, 50), Next::Again { .. }));
        assert!(matches!(decide(Some(UNSUPPORTED), false, 1), Next::GiveUp(_)));
        assert!(matches!(decide(Some(TAKEN), false, 1), Next::Again { .. }));
        assert!(matches!(decide(Some(TAKEN), false, 3), Next::GiveUp(_)));
    }

    #[test]
    fn quedas_seguidas_usam_a_tela_simples_e_esperam() {
        assert_eq!(decide(None, true, 1), Next::Again { wait: Duration::ZERO, simple: false });
        assert!(matches!(decide(None, true, 3), Next::Again { simple: true, .. }));
        assert_eq!(decide(None, true, 99), Next::Again { wait: Duration::from_secs(5), simple: true });
    }
}
