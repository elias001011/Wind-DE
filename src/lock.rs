//! Tela de bloqueio (protocolo ext-session-lock).
//!
//! São dois processos, separados da interface:
//! - o vigia (`wind-shell bloquear`), que não desenha nada e reabre a tela se ela cair;
//! - a tela em si, que pede a senha.
//!
//! Quem esconde a área de trabalho é o compositor. Se a tela de bloqueio cair, ele continua
//! mostrando uma tela vazia até outra tela de bloqueio assumir e liberar com a senha certa.

use crate::clock::{self, Clock};
use crate::i18n::tr;
use crate::icon::{self, Icon};
use crate::pam::{self, Answer};
use crate::secret::{self, Secret};
use crate::ui::{self, px};
use crate::{bus, config, net, power, wl};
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
    field: gtk::Text,
    go: gtk::Button,
    note: gtk::Label,
    net: Icon,
    battery: Icon,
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
        empty_once: Cell::new(false),
        login,
        name,
        clock: Clock::default(),
        wallpaper: (!simple).then_some(look.wallpaper).filter(|w| w.is_file()),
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
    // Resgate sem depender do D-Bus: `pkill -USR1 wind-shell`, com a conta já aberta em outro terminal.
    let m = me.clone();
    on_signal(libc::SIGUSR1, move || m.release());

    me.lock.lock();
    me.clock.sync();
    if code.get() != TAKEN {
        me.app_loop.run();
    }
    glib::ExitCode::from(code.get() as u8)
}

/// Chama `f` no laço da interface quando o sinal chegar.
fn on_signal(signal: i32, f: impl Fn() + 'static) {
    unsafe extern "C" {
        fn g_unix_signal_add(
            signal: libc::c_int,
            f: unsafe extern "C" fn(*mut libc::c_void) -> libc::c_int,
            data: *mut libc::c_void,
        ) -> u32;
    }
    unsafe extern "C" fn run<F: Fn()>(data: *mut libc::c_void) -> libc::c_int {
        unsafe { (*(data as *const F))() };
        1
    }
    fn add<F: Fn() + 'static>(signal: i32, f: F) {
        // Vive até o processo acabar.
        unsafe { g_unix_signal_add(signal, run::<F>, Box::into_raw(Box::new(f)).cast()) };
    }
    add(signal, f);
}

impl Screen {
    fn release(&self) {
        self.lock.unlock();
    }

    /// Cria a tela de um monitor. Vale também para os que forem ligados durante o bloqueio.
    fn cover(self: &Rc<Self>, monitor: &gdk::Monitor) {
        let window = gtk::Window::builder().css_classes(["wind-lock"]).build();
        let root = gtk::Overlay::new();
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).build();
        root.set_child(Some(&picture));
        // Um monitor recém-ligado ainda não sabe o próprio tamanho; o fundo entra quando ele souber.
        let paint = {
            let (picture, wallpaper) = (picture.downgrade(), self.wallpaper.clone());
            move |m: &gdk::Monitor| {
                // Nesse começo o GTK chega a informar números sem sentido.
                let (w, h, k) = (m.geometry().width(), m.geometry().height(), m.scale_factor().clamp(1, 4));
                if let (Some(p), Some(file), true) = (picture.upgrade(), &wallpaper, (1..=16_384).contains(&w) && (1..=16_384).contains(&h))
                {
                    p.set_paintable(wl::dimmed(file, w * k, h * k, 0.45).ok().as_ref());
                }
            }
        };
        paint(monitor);
        monitor.connect_geometry_notify(paint);

        let top = gtk::Box::builder().orientation(gtk::Orientation::Vertical).halign(gtk::Align::Center).valign(gtk::Align::Start).build();
        let time = gtk::Label::builder().css_classes(["lock-time"]).build();
        let date = gtk::Label::builder().css_classes(["lock-date"]).build();
        top.append(&time);
        top.append(&date);
        root.add_overlay(&top);
        self.clock.on_tick(move || {
            time.set_label(&clock::time());
            date.set_label(&clock::date());
        });

        let form = gtk::Box::builder()
            .css_classes(["lock-form"])
            .orientation(gtk::Orientation::Vertical)
            .spacing(px(14))
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Start)
            .build();
        form.append(&gtk::Label::builder().label(&self.name).css_classes(["lock-name"]).build());
        let pill = gtk::Box::builder().css_classes(["lock-field"]).halign(gtk::Align::Center).build();
        let field = secret::field(tr("Senha"));
        field.set_buffer(&self.buffer);
        let go = ui::icon_button("next", px(18), tr("Entrar"), "lock-go");
        pill.append(&field);
        pill.append(&go);
        form.append(&pill);
        let note = gtk::Label::builder().css_classes(["lock-note"]).wrap(true).justify(gtk::Justification::Center).build();
        note.set_max_width_chars(48);
        form.append(&note);
        root.add_overlay(&form);
        // Relógio e senha ficam na mesma proporção em qualquer tela, sem um encostar no outro.
        let upper = top.clone();
        root.connect_get_child_position(move |all, child| {
            let at = |part: f64| (all.height() as f64 * part) as i32;
            let size = |w: &gtk::Widget| (w.measure(gtk::Orientation::Horizontal, -1).1, w.measure(gtk::Orientation::Vertical, -1).1);
            let y = if child == upper.upcast_ref::<gtk::Widget>() {
                at(0.208)
            } else if child.has_css_class("lock-form") {
                at(0.545).max(at(0.208) + size(upper.upcast_ref()).1 + px(12))
            } else {
                return None;
            };
            let (w, h) = size(child);
            Some(gdk::Rectangle::new((all.width() - w) / 2, y, w, h))
        });

        let (net, battery) = (Icon::new("", px(22)), Icon::new("", px(24)));
        let corner = gtk::Box::builder()
            .spacing(px(14))
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .margin_end(px(32))
            .margin_bottom(px(28))
            .build();
        corner.append(&net);
        corner.append(&battery);
        root.add_overlay(&corner);
        window.set_child(Some(&root));

        let m = Rc::downgrade(self);
        field.connect_activate(move |f| {
            if let Some(m) = m.upgrade() {
                m.submit(f);
            }
        });
        let (m, f) = (Rc::downgrade(self), field.clone());
        go.connect_clicked(move |_| {
            if let Some(m) = m.upgrade() {
                f.grab_focus();
                m.submit(&f);
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (m, f) = (Rc::downgrade(self), field.clone());
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(m) = m.upgrade() else { return glib::Propagation::Proceed };
            if key == gdk::Key::Escape {
                f.set_text("");
                return glib::Propagation::Stop;
            }
            // Começou a digitar: o recado da tentativa anterior sai.
            if key.to_unicode().is_some_and(|c| !c.is_control()) && !m.busy.get() {
                m.empty_once.set(false);
                m.say(if secret::caps_lock() { tr("O Caps Lock está ligado") } else { "" });
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
        let m = Rc::downgrade(self);
        if let Some(k) = gdk::Display::default().and_then(|d| d.default_seat()).and_then(|s| s.keyboard()) {
            k.connect_caps_lock_state_notify(move |k| {
                if let Some(m) = m.upgrade()
                    && !m.busy.get()
                {
                    m.say(if k.is_caps_locked() { tr("O Caps Lock está ligado") } else { "" });
                }
            });
        }
        gtk::prelude::GtkWindowExt::set_focus(&window, Some(&field));

        // Um monitor que sai e volta ganha uma tela nova.
        self.faces.borrow_mut().retain(|f| f.monitor.is_valid() && &f.monitor != monitor);
        self.lock.assign_window_to_monitor(&window, monitor);
        self.faces.borrow_mut().push(Face { monitor: monitor.clone(), window, field, go, note, net, battery });
        self.show_system();
    }

    fn say(&self, text: &str) {
        self.faces.borrow().iter().for_each(|f| f.note.set_label(text));
    }

    fn set_busy(&self, on: bool) {
        self.busy.set(on);
        for f in self.faces.borrow().iter() {
            f.go.set_sensitive(!on);
            f.field.set_editable(!on);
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
                f.field.grab_focus();
            }
        });
    }

    // Rede e bateria no canto, e o pedido de liberar do sistema.

    fn watch_system(self: &Rc<Self>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            session_hint(true).await;
            let Some(c) = bus::system().await else { return };
            if std::env::var_os("WIND_NESTED").is_none()
                && let Some(s) = power::session(&c).await
            {
                // `loginctl unlock-session`: exige que a mesma conta já tenha entrado em outro terminal.
                let m = me.clone();
                std::mem::forget(power::watch_session(&c, &s, "Unlock", move || m.release()));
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
            f.net.set_visible(net.is_some());
            if let Some(n) = &*net {
                f.net.set(n.icon());
            }
            f.battery.set_visible(self.battery.get().is_some());
            if let Some((pct, charging)) = self.battery.get() {
                f.battery.set_shape(&icon::battery(pct, charging));
            }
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
