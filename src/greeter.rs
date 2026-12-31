//! Tela de entrada (`wind-shell entrada`), chamada pelo greetd dentro de um labwc só dela.
//!
//! Quem confere a senha e abre a sessão é o greetd, que roda como administrador. Esta tela só pergunta e
//! repassa: cada mensagem é um JSON com o tamanho na frente, em quatro bytes. A senha nunca é guardada nem
//! vai para registro; em disco ficam só o último usuário e a sessão que ele escolheu.

use crate::clock::Clock;
use crate::front::{self, Front};
use crate::i18n::{known, tr};
use crate::icon::Icon;
use crate::secret::{self, Secret};
use crate::ui::{self, px};
use crate::{bus, config, net, power};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use serde::Deserialize;
use std::cell::{Cell, RefCell};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub const COMMAND: &str = "entrada";
const SESSIONS: &str = "/usr/share/wayland-sessions";
/// Ambientes que ainda usam o X11, como o Cinnamon e o Xfce. Quem abre o servidor deles é o `startx`.
const OLD_SESSIONS: &str = "/usr/share/xsessions";

// Contas.

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Account {
    pub login: String,
    pub name: String,
}

/// Contas de pessoas em /etc/passwd: da 1000 em diante, menos a "nobody" e as que não podem entrar.
pub(crate) fn accounts(passwd: &str) -> Vec<Account> {
    let person = |line: &str| {
        let f: Vec<&str> = line.split(':').collect();
        let [login, _, uid, _, full, _, shell] = f[..] else { return None };
        let uid: u32 = uid.parse().ok()?;
        let closed = ["nologin", "false", "sync"].contains(&shell.rsplit('/').next().unwrap_or_default());
        ((1000..65534).contains(&uid) && !login.is_empty() && !closed)
            .then(|| Account { login: login.into(), name: crate::pam::shown_name(login, full) })
    };
    passwd.lines().filter_map(person).collect()
}

// Sessões.

#[derive(Clone, Debug, PartialEq)]
struct Session {
    /// Nome do arquivo, sem ".desktop".
    id: String,
    name: String,
    exec: String,
    /// Para XDG_CURRENT_DESKTOP.
    desktops: String,
    x11: bool,
}

fn session(path: &Path, x11: bool) -> Option<Session> {
    const GROUP: &str = "Desktop Entry";
    let kf = glib::KeyFile::new();
    kf.load_from_file(path, glib::KeyFileFlags::NONE).ok()?;
    let text = |k: &str| kf.string(GROUP, k).ok().map(|s| s.to_string()).filter(|s| !s.is_empty());
    let hidden = |k: &str| kf.boolean(GROUP, k).unwrap_or(false);
    if hidden("Hidden") || hidden("NoDisplay") || text("TryExec").is_some_and(|t| glib::find_program_in_path(t).is_none()) {
        return None;
    }
    Some(Session {
        id: path.file_stem()?.to_str()?.into(),
        name: kf.locale_string(GROUP, "Name", None).ok()?.to_string(),
        exec: text("Exec")?,
        desktops: text("DesktopNames").unwrap_or_default().trim_matches(';').replace(';', ":"),
        x11,
    })
}

/// A Wind primeiro, depois as outras por nome.
fn sessions(dir: &Path, old: &Path) -> Vec<Session> {
    let list = |dir: &Path, x11: bool| {
        let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path());
        files.filter(|p| p.extension().is_some_and(|e| e == "desktop")).filter_map(|p| session(&p, x11)).collect::<Vec<_>>()
    };
    let mut all = list(dir, false);
    for mut s in list(old, true) {
        // O GNOME e outros instalam as duas formas, às vezes com o mesmo nome e o mesmo arquivo.
        if all.iter().any(|a| a.name == s.name) {
            s.name += " (X11)";
        }
        if all.iter().any(|a| a.id == s.id) {
            s.id += "-x11";
        }
        all.push(s);
    }
    all.sort_by_key(|s| (s.id != "wind", s.name.to_lowercase()));
    // O labwc instala uma sessão dele, sem interface nenhuma. Com a Wind presente ela só confundiria.
    if all.first().is_some_and(|s| s.id == "wind") {
        all.retain(|s| s.id != "labwc");
    }
    all
}

/// Onde procurar as sessões. Os testes usam outra pasta.
fn place(var: &str, usual: &str) -> PathBuf {
    std::env::var_os(var).unwrap_or(usual.into()).into()
}

/// O idioma do sistema, que o greetd não entrega nem para esta tela nem para a sessão.
fn locale(files: &[String]) -> Vec<String> {
    let line = |l: &str| {
        let (k, v) = l.trim().split_once('=')?;
        let v = v.trim_matches(['"', '\'']);
        let safe = v.chars().all(|c| c.is_ascii_alphanumeric() || "_.-@:".contains(c));
        ((k == "LANG" || k == "LANGUAGE" || k.starts_with("LC_")) && !v.is_empty() && safe).then(|| format!("{k}={v}"))
    };
    files.iter().map(|f| f.lines().filter_map(line).collect::<Vec<_>>()).find(|v| !v.is_empty()).unwrap_or_default()
}

pub fn system_locale() -> Vec<String> {
    let files = ["/etc/locale.conf", "/etc/default/locale"].map(|f| std::fs::read_to_string(f).unwrap_or_default());
    locale(&files)
}

/// Precisa vir antes de qualquer texto ou outra linha de trabalho: muda o ambiente do processo.
pub fn adopt_locale() {
    if std::env::var_os("LANG").is_some_and(|l| !l.is_empty()) {
        return;
    }
    for (k, v) in system_locale().iter().filter_map(|l| l.split_once('=')) {
        unsafe { std::env::set_var(k, v) };
    }
}

// O que fica guardado: "ultimo" é o login, e "sessao-<login>" é a sessão dele.

fn memory() -> PathBuf {
    glib::user_cache_dir().join("wind-entrada")
}

fn remembered(key: &str) -> Option<String> {
    std::fs::read_to_string(memory().join(key)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn remember(login: &str, session: &str) {
    let dir = memory();
    let _ = std::fs::create_dir_all(&dir);
    for (key, value) in [("ultimo".to_string(), login), (format!("sessao-{login}"), session)] {
        // Sem conseguir gravar, só não lembra da próxima vez.
        if !key.contains('/') && std::fs::write(dir.join(key), value).is_err() {
            eprintln!("wind-shell: não consegui guardar o último usuário");
        }
    }
}

// Conversa com o greetd.

#[derive(Deserialize, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Reply {
    Success,
    Error {
        error_type: String,
        #[serde(default)]
        description: String,
    },
    AuthMessage {
        auth_message_type: String,
        #[serde(default)]
        auth_message: String,
    },
}

struct Greetd(UnixStream);

impl Greetd {
    fn connect() -> io::Result<Self> {
        let path = std::env::var_os("GREETD_SOCK").ok_or_else(|| io::Error::other("falta GREETD_SOCK"))?;
        let socket = UnixStream::connect(path)?;
        let limit = Some(std::time::Duration::from_secs(120));
        socket.set_read_timeout(limit)?;
        socket.set_write_timeout(limit)?;
        Ok(Greetd(socket))
    }

    fn ask(&mut self, message: &Secret) -> io::Result<Reply> {
        self.0.write_all(&(message.bytes().len() as u32).to_ne_bytes())?;
        self.0.write_all(message.bytes())?;
        let mut size = [0u8; 4];
        self.0.read_exact(&mut size)?;
        let size = u32::from_ne_bytes(size) as usize;
        if size > 64 * 1024 {
            return Err(io::Error::other("resposta grande demais"));
        }
        let mut text = vec![0u8; size];
        self.0.read_exact(&mut text)?;
        serde_json::from_slice(&text).map_err(io::Error::other)
    }

    fn plain(&mut self, message: serde_json::Value) -> io::Result<Reply> {
        self.ask(&Secret::from_bytes(message.to_string().into_bytes()))
    }
}

/// A resposta de uma pergunta, montada à mão para a senha existir só em memória que se apaga.
fn response(answer: &Secret) -> Secret {
    const START: &[u8] = br#"{"type":"post_auth_message_response","response":""#;
    // No pior caso cada letra vira seis: "\u001f". Reservar tudo evita cópias esquecidas ao crescer.
    let mut out = Vec::with_capacity(START.len() + answer.bytes().len() * 6 + 2);
    out.extend_from_slice(START);
    for b in answer.bytes() {
        match b {
            b'"' | b'\\' => out.extend_from_slice(&[b'\\', *b]),
            0..=0x1f => {
                let hex = |n: u8| b"0123456789abcdef"[n as usize];
                out.extend_from_slice(&[b'\\', b'u', b'0', b'0', hex(b >> 4), hex(b & 15)]);
            }
            _ => out.push(*b),
        }
    }
    out.extend_from_slice(b"\"}");
    Secret::from_bytes(out)
}

#[derive(Debug, PartialEq)]
enum End {
    /// O greetd vai abrir a sessão assim que esta tela sair.
    Open,
    Wrong,
    Broken(String),
}

enum Say {
    /// Recado do sistema, como "conta bloqueada".
    Note(String),
    /// Outra pergunta além da senha, como um código. Espera a próxima resposta.
    Question(String),
    End(End),
}

struct Entry {
    login: String,
    password: Secret,
    session: Session,
}

/// Uma tentativa inteira, em uma linha de trabalho própria. `more` entrega as respostas seguintes.
fn attempt(e: Entry, more: &async_channel::Receiver<Secret>, say: &dyn Fn(Say)) -> End {
    let mut g = match Greetd::connect() {
        Ok(g) => g,
        Err(e) => return End::Broken(e.to_string()),
    };
    let r = talk(&mut g, e, more, say);
    if !matches!(r, Ok(End::Open)) {
        let _ = g.plain(serde_json::json!({"type": "cancel_session"}));
    }
    r.unwrap_or_else(|e| End::Broken(e.to_string()))
}

fn talk(g: &mut Greetd, e: Entry, more: &async_channel::Receiver<Secret>, say: &dyn Fn(Say)) -> io::Result<End> {
    let mut first = Some(e.password);
    let create = serde_json::json!({"type": "create_session", "username": e.login});
    let mut reply = g.plain(create.clone())?;
    // Se esta tela caiu no meio de uma tentativa, ela ainda está aberta no greetd.
    if matches!(&reply, Reply::Error { error_type, .. } if error_type != "auth_error") {
        g.plain(serde_json::json!({"type": "cancel_session"}))?;
        reply = g.plain(create)?;
    }
    // Um módulo com defeito não pode perguntar para sempre.
    for _ in 0..20 {
        reply = match reply {
            Reply::Success => {
                let (cmd, env) = start(&e.session);
                let r = g.plain(serde_json::json!({"type": "start_session", "cmd": cmd, "env": env}))?;
                return Ok(match r {
                    Reply::Success => End::Open,
                    Reply::Error { description, .. } => End::Broken(description),
                    Reply::AuthMessage { .. } => End::Broken("resposta fora de hora".into()),
                });
            }
            Reply::Error { error_type, .. } if error_type == "auth_error" => return Ok(End::Wrong),
            Reply::Error { description, .. } => return Ok(End::Broken(description)),
            Reply::AuthMessage { auth_message_type: kind, auth_message: text } => match (kind.as_str(), first.take()) {
                // A primeira pergunta fechada é a senha, que a pessoa já digitou.
                ("secret", Some(password)) => g.ask(&response(&password))?,
                ("secret" | "visible", _) => {
                    say(Say::Question(text));
                    let Ok(answer) = more.recv_blocking() else { return Ok(End::Wrong) };
                    g.ask(&response(&answer))?
                }
                (_, kept) => {
                    first = kept;
                    say(Say::Note(text));
                    g.plain(serde_json::json!({"type": "post_auth_message_response"}))?
                }
            },
        };
    }
    Ok(End::Broken("perguntas demais".into()))
}

/// Comando e ambiente da sessão. O greetd entrega o comando a um shell da própria pessoa.
fn start(s: &Session) -> (Vec<String>, Vec<String>) {
    // "%f" e parecidos são só para aplicativos que abrem arquivos.
    let mut cmd: Vec<String> = s.exec.split_whitespace().filter(|w| !(w.len() == 2 && w.starts_with('%'))).map(String::from).collect();
    if s.x11 {
        // O roteiro do Debian prepara o que esses ambientes esperam. Sem ele, vai direto.
        let prepare = if Path::new("/etc/X11/Xsession").exists() { "/etc/X11/Xsession" } else { "/usr/bin/env" };
        cmd.splice(0..0, ["startx".to_string(), prepare.to_string()]);
    }
    let mut env = system_locale();
    env.push(format!("XDG_SESSION_TYPE={}", if s.x11 { "x11" } else { "wayland" }));
    env.push(format!("XDG_SESSION_DESKTOP={}", s.id.trim_end_matches("-x11")));
    if !s.desktops.is_empty() {
        env.push(format!("XDG_CURRENT_DESKTOP={}", s.desktops));
    }
    (cmd, env)
}

// A tela.

struct Screen {
    accounts: Vec<Account>,
    sessions: Vec<Session>,
    who: Cell<usize>,
    which: Cell<usize>,
    clock: Clock,
    wallpaper: Option<PathBuf>,
    front: RefCell<Option<Front>>,
    /// Botão com o nome, quando há mais de uma conta.
    name: gtk::Label,
    session_name: gtk::Label,
    busy: Cell<bool>,
    empty_once: Cell<bool>,
    /// Há uma pergunta do sistema esperando a próxima resposta.
    more: RefCell<Option<async_channel::Sender<Secret>>>,
    /// Desligar e reiniciar pedem um segundo toque.
    sure: Cell<Option<power::Action>>,
    windows: RefCell<Vec<(gdk::Monitor, gtk::Window)>>,
    net: RefCell<Option<net::Status>>,
    battery: Cell<Option<(f64, bool)>>,
    app_loop: glib::MainLoop,
}

pub fn run() -> glib::ExitCode {
    secret::protect();
    let look = config::look(None);
    if !ui::prepare(&look) || !gtk4_layer_shell::is_supported() {
        eprintln!("wind-shell: a tela de entrada precisa de um compositor que aceite barras (layer-shell)");
        return glib::ExitCode::FAILURE;
    }
    let mut accounts = accounts(&std::fs::read_to_string("/etc/passwd").unwrap_or_default());
    let last = remembered("ultimo");
    accounts.sort_by_key(|a| Some(&a.login) != last.as_ref());
    let me = Rc::new(Screen {
        accounts,
        sessions: sessions(&place("WIND_SESSOES", SESSIONS), &place("WIND_SESSOES_X11", OLD_SESSIONS)),
        who: Cell::new(0),
        which: Cell::new(0),
        clock: Clock::default(),
        wallpaper: Some(look.lock_wallpaper().to_path_buf()).filter(|w| w.is_file()),
        front: RefCell::default(),
        name: gtk::Label::builder().css_classes(["lock-name"]).build(),
        session_name: gtk::Label::new(None),
        busy: Cell::new(false),
        empty_once: Cell::new(false),
        more: RefCell::default(),
        sure: Cell::new(None),
        windows: RefCell::default(),
        net: RefCell::default(),
        battery: Cell::default(),
        app_loop: glib::MainLoop::new(None, false),
    });
    let Some(display) = gdk::Display::default() else { return glib::ExitCode::FAILURE };
    let monitors = display.monitors();
    me.cover(&monitors);
    let m = me.clone();
    monitors.connect_items_changed(move |all, _, _, _| m.cover(all));
    me.choose_account(0);
    if me.accounts.is_empty() {
        me.say(tr("Nenhuma conta neste computador pode entrar por aqui."));
        me.set_busy(true);
    } else if me.sessions.is_empty() {
        me.say(tr("Nenhum ambiente instalado."));
        me.set_busy(true);
    }
    me.clock.sync();
    me.watch_system();
    me.app_loop.run();
    glib::ExitCode::SUCCESS
}

impl Screen {
    /// Uma janela por monitor. A pergunta fica no principal; os outros mostram só o fundo.
    fn cover(self: &Rc<Self>, all: &gio::ListModel) {
        let monitors: Vec<gdk::Monitor> = all.iter::<gdk::Monitor>().flatten().filter(|m| m.is_valid()).collect();
        // O principal pode ter saído, e aí a pergunta vai para outro.
        for (_, w) in self.windows.take() {
            w.destroy();
        }
        self.front.replace(None);
        let main = ui::main_monitor().or(monitors.first().cloned());
        for monitor in &monitors {
            let asks = Some(monitor) == main.as_ref();
            let window = gtk::Window::builder().css_classes(["wind-lock"]).build();
            window.init_layer_shell();
            window.set_namespace(Some("wind-entrada"));
            window.set_layer(Layer::Overlay);
            window.set_monitor(Some(monitor));
            window.set_exclusive_zone(-1);
            [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right].into_iter().for_each(|e| window.set_anchor(e, true));
            window.set_keyboard_mode(if asks { KeyboardMode::Exclusive } else { KeyboardMode::None });
            if asks {
                self.fill(&window, monitor);
            } else {
                window.set_child(Some(&front::backdrop(monitor, self.wallpaper.as_deref())));
            }
            window.present();
            self.windows.borrow_mut().push((monitor.clone(), window));
        }
        self.show_names();
        self.show_system();
    }

    fn show_system(&self) {
        if let Some(f) = &*self.front.borrow() {
            f.show_system(self.net.borrow().as_ref(), self.battery.get());
        }
    }

    fn fill(self: &Rc<Self>, window: &gtk::Window, monitor: &gdk::Monitor) {
        let f = front::build(window, monitor, self.wallpaper.as_deref(), &self.clock, &gtk::PasswordEntryBuffer::new());
        let m = Rc::downgrade(self);
        f.on_enter(move |field| {
            if let Some(m) = m.upgrade() {
                m.submit(field);
            }
        });
        let (m, n) = (Rc::downgrade(self), Rc::downgrade(self));
        f.on_keys(
            window,
            move || {
                if let Some(m) = m.upgrade().filter(|m| !m.busy.get() && m.more.borrow().is_none()) {
                    m.empty_once.set(false);
                    m.sure.set(None);
                    m.say(front::caps_note(secret::caps_lock()));
                }
            },
            move |on| {
                if let Some(m) = n.upgrade().filter(|m| !m.busy.get() && m.more.borrow().is_none()) {
                    m.say(front::caps_note(on));
                }
            },
        );

        if self.accounts.len() > 1 {
            f.name.set_visible(false);
            let b = picker(&self.name, tr("Trocar de usuário"));
            b.set_halign(gtk::Align::Center);
            f.form.prepend(&b);
            let m = Rc::downgrade(self);
            b.connect_clicked(move |b| {
                let Some(m) = m.upgrade().filter(|m| !m.busy.get() && m.more.borrow().is_none()) else { return };
                let pick = |i: usize| -> Box<dyn Fn()> {
                    let m = m.clone();
                    Box::new(move || { if !m.busy.get() && m.more.borrow().is_none() { m.choose_account(i); } })
                };
                ui::menu(b, gtk::PositionType::Bottom, m.accounts.iter().enumerate().map(|(i, a)| (a.name.clone(), pick(i))).collect());
            });
        }

        // Embaixo, à esquerda, a sessão. À direita, desligar e reiniciar, depois da rede e da bateria.
        if self.sessions.len() > 1 {
            let b = picker(&self.session_name, tr("Trocar de ambiente"));
            b.set_halign(gtk::Align::Start);
            b.set_valign(gtk::Align::End);
            b.set_margin_start(px(20));
            b.set_margin_bottom(px(18));
            f.root.add_overlay(&b);
            let m = Rc::downgrade(self);
            b.connect_clicked(move |b| {
                let Some(m) = m.upgrade().filter(|m| !m.busy.get() && m.more.borrow().is_none()) else { return };
                let pick = |i: usize| -> Box<dyn Fn()> {
                    let m = m.clone();
                    Box::new(move || {
                        if !m.busy.get() && m.more.borrow().is_none() {
                            m.which.set(i);
                            m.show_names();
                            m.focus();
                        }
                    })
                };
                ui::menu(b, gtk::PositionType::Top, m.sessions.iter().enumerate().map(|(i, s)| (s.name.clone(), pick(i))).collect());
            });
        }
        // Todos os ícones do canto ocupam o mesmo lugar, para a distância entre eles ser uma só.
        f.corner.set_spacing(px(4));
        f.corner.set_margin_end(px(26));
        f.corner.set_margin_bottom(px(18));
        for icon in [&f.net, &f.battery] {
            icon.set_halign(gtk::Align::Center);
            icon.set_size_request(px(40), px(40));
        }
        for (icon, tip, note, action) in [
            ("restart", tr("Reiniciar"), tr("Toque de novo para reiniciar."), power::Action::Restart),
            ("power", tr("Desligar"), tr("Toque de novo para desligar."), power::Action::PowerOff),
        ] {
            let b = ui::icon_button(icon, px(20), tip, "lock-corner");
            let m = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(m) = m.upgrade() {
                    m.leave(action, note);
                }
            });
            f.corner.append(&b);
        }
        self.front.replace(Some(f));
    }

    fn choose_account(&self, i: usize) {
        if self.busy.get() || self.more.borrow().is_some() { return; }
        self.who.set(i);
        let own = self.accounts.get(i).and_then(|a| remembered(&format!("sessao-{}", a.login)));
        self.which.set(self.sessions.iter().position(|s| Some(&s.id) == own.as_ref()).unwrap_or(0));
        self.empty_once.set(false);
        self.sure.set(None);
        self.say("");
        self.show_names();
        self.focus();
    }

    fn show_names(&self) {
        let who = self.accounts.get(self.who.get()).map_or("", |a| a.name.as_str());
        self.name.set_label(who);
        self.session_name.set_label(self.sessions.get(self.which.get()).map_or("", |s| &s.name));
        if let Some(f) = &*self.front.borrow() {
            f.name.set_label(who);
        }
    }

    fn focus(&self) {
        if let Some(f) = &*self.front.borrow() {
            f.field.set_text("");
            f.field.grab_focus();
        }
    }

    fn say(&self, text: &str) {
        if let Some(f) = &*self.front.borrow() {
            f.note.set_label(text);
        }
    }

    fn set_busy(&self, on: bool) {
        self.busy.set(on);
        if let Some(f) = &*self.front.borrow() {
            f.go.set_sensitive(!on);
            f.field.set_editable(!on);
        }
    }

    fn submit(self: &Rc<Self>, field: &gtk::Text) {
        if self.busy.get() {
            return;
        }
        let password = Secret::take(field);
        self.sure.set(None);
        // Resposta de outra pergunta do sistema: a tentativa de antes continua com ela.
        if let Some(more) = self.more.take() {
            self.set_busy(true);
            self.say(tr("Conferindo…"));
            let _ = more.try_send(password);
            return;
        }
        if password.is_empty() && !self.empty_once.replace(true) {
            return self.say(tr("Digite a senha. Se a conta não tem senha, aperte Enter de novo."));
        }
        self.empty_once.set(false);
        let (Some(account), Some(session)) = (self.accounts.get(self.who.get()), self.sessions.get(self.which.get())) else { return };
        if session.x11 && glib::find_program_in_path("startx").is_none() {
            return self.say(tr("Para abrir este ambiente falta instalar o pacote xinit."));
        }
        self.set_busy(true);
        self.say(tr("Conferindo…"));
        let (login, id) = (account.login.clone(), session.id.clone());
        let entry = Entry { login: login.clone(), password, session: session.clone() };
        let (tx, rx) = async_channel::unbounded::<Say>();
        let (more, answers) = async_channel::bounded::<Secret>(1);
        let started = std::thread::Builder::new().spawn(move || {
            let end = attempt(entry, &answers, &|s| {
                let _ = tx.try_send(s);
            });
            let _ = tx.try_send(Say::End(end));
        });
        if started.is_err() {
            self.set_busy(false);
            return self.say(tr("Não consegui conferir a senha. Tente de novo."));
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            let mut from_system = String::new();
            // Se a linha de trabalho morrer sem responder, conta como falha.
            let end = loop {
                match rx.recv().await {
                    Ok(Say::Note(text)) if !text.trim().is_empty() => {
                        me.say(known(text.trim()));
                        from_system = text;
                    }
                    Ok(Say::Note(_)) => {}
                    Ok(Say::Question(text)) => {
                        me.more.replace(Some(more.clone()));
                        me.set_busy(false);
                        me.say(text.trim().trim_end_matches(':'));
                        me.focus();
                    }
                    Ok(Say::End(end)) => break end,
                    Err(_) => break End::Broken(String::new()),
                }
            };
            me.more.take();
            match end {
                End::Open => {
                    remember(&login, &id);
                    me.app_loop.quit();
                    return;
                }
                End::Wrong if from_system.trim().is_empty() => me.say(tr("Senha errada")),
                End::Wrong => me.say(known(from_system.trim())),
                End::Broken(why) => {
                    // O motivo vem do greetd e nunca traz a senha.
                    eprintln!("wind-shell: entrada: {why}");
                    me.say(tr("Não consegui abrir a sessão. Tente de novo."));
                }
            }
            me.set_busy(false);
            me.focus();
        });
    }

    fn leave(&self, action: power::Action, note: &str) {
        if self.sure.replace(Some(action)) != Some(action) {
            return self.say(note);
        }
        self.say("");
        glib::spawn_future_local(async move {
            if let Err(e) = power::run(action).await {
                eprintln!("wind-shell: entrada: {e}");
            }
        });
    }

    /// Rede e bateria, uma vez por minuto, junto com o relógio.
    fn watch_system(self: &Rc<Self>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            let Some(c) = bus::system().await else { return };
            let update = {
                let me = me.clone();
                move || {
                    let (m, c) = (me.clone(), c.clone());
                    glib::spawn_future_local(async move {
                        let (net, battery) = (net::status(&c).await, power::battery(&c).await);
                        m.net.replace(Some(net));
                        m.battery.set(battery);
                        m.show_system();
                    });
                }
            };
            me.clock.on_tick(update);
        });
    }
}

/// Botão discreto com um texto e as setinhas de escolha.
fn picker(text: &gtk::Label, tip: &str) -> gtk::Button {
    if let Some(old) = text.parent().and_downcast::<gtk::Box>() {
        old.remove(text);
    }
    let line = gtk::Box::builder().spacing(px(7)).build();
    line.append(text);
    line.append(&Icon::new("up-down", px(17)));
    gtk::Button::builder().child(&line).css_classes(["lock-pick"]).tooltip_text(tip).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_contas_de_pessoas() {
        let text = "root:x:0:0:root:/root:/bin/bash\n_greetd:x:980:980::/var/lib/greetd:/usr/sbin/nologin\n\
                    ana:x:1000:1000:Ana Souza,,,:/home/ana:/bin/bash\nbeto:x:1001:1001::/home/beto:/usr/bin/fish\n\
                    robo:x:1002:1002::/srv:/usr/sbin/nologin\nnobody:x:65534:65534:nobody:/:/bin/sh\nlinha torta\n";
        let all = accounts(text);
        assert_eq!(all.iter().map(|a| (a.login.as_str(), a.name.as_str())).collect::<Vec<_>>(), [("ana", "Ana Souza"), ("beto", "Beto")]);
    }

    #[test]
    fn a_senha_vira_json_certo() {
        for p in ["simples", "com \"aspas\" e \\barra", "ação €", "tab\te\u{1}controle", ""] {
            let json: serde_json::Value = serde_json::from_slice(response(&Secret::from(p)).bytes()).unwrap();
            assert_eq!(json["response"], p);
            assert_eq!(json["type"], "post_auth_message_response");
        }
    }

    #[test]
    fn idioma_vem_do_primeiro_arquivo_que_tiver() {
        let files = ["".to_string(), "# nota\nLANG=\"pt_BR.UTF-8\"\nLC_TIME=C.UTF-8\nPATH=/x\nLC_ALL=$(id)\n".to_string()];
        assert_eq!(locale(&files), ["LANG=pt_BR.UTF-8", "LC_TIME=C.UTF-8"]);
        assert!(locale(&[]).is_empty());
    }

    #[test]
    fn comando_da_sessao() {
        let s = Session {
            id: "wind".into(),
            name: "Wind".into(),
            exec: "/usr/bin/wind-session %U --x".into(),
            desktops: "Wind:wlroots".into(),
            x11: false,
        };
        let (cmd, env) = start(&s);
        assert_eq!(cmd, ["/usr/bin/wind-session", "--x"]);
        assert!(env.contains(&"XDG_CURRENT_DESKTOP=Wind:wlroots".to_string()));
        assert!(env.contains(&"XDG_SESSION_DESKTOP=wind".to_string()));
        let (cmd, env) = start(&Session { id: "gnome-x11".into(), exec: "gnome-session".into(), x11: true, ..s });
        assert_eq!((cmd[0].as_str(), cmd[2].as_str()), ("startx", "gnome-session"));
        assert!(env.contains(&"XDG_SESSION_TYPE=x11".to_string()) && env.contains(&"XDG_SESSION_DESKTOP=gnome".to_string()));
    }

    #[test]
    fn lists_old_and_new_sessions() {
        let dir = std::env::temp_dir().join(format!("wind-sessoes-{}", std::process::id()));
        let (new, old) = (dir.join("w"), dir.join("x"));
        let put = |d: &Path, id: &str, name: &str, more: &str| {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join(format!("{id}.desktop")), format!("[Desktop Entry]\nName={name}\nExec={id}\n{more}")).unwrap();
        };
        put(&new, "wind", "Wind", "");
        put(&new, "labwc", "Labwc", "");
        put(&new, "gnome", "GNOME", "");
        put(&old, "gnome", "GNOME", "");
        put(&old, "cinnamon", "Cinnamon", "");
        put(&old, "quebrada", "Quebrada", "TryExec=/nao/existe\n");
        let names = |old: &Path| sessions(&new, old).iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&old), ["Wind", "Cinnamon", "GNOME", "GNOME (X11)"]);
        assert_eq!(names(&dir.join("nada")), ["Wind", "GNOME"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Faz o papel do greetd: confere o que chega e devolve as respostas na ordem.
    fn fake(replies: &'static [(&'static str, &'static str)]) -> Greetd {
        let (here, mut there) = UnixStream::pair().unwrap();
        std::thread::spawn(move || {
            for (wanted, reply) in replies {
                let mut size = [0u8; 4];
                there.read_exact(&mut size).unwrap();
                let mut text = vec![0u8; u32::from_ne_bytes(size) as usize];
                there.read_exact(&mut text).unwrap();
                assert!(String::from_utf8(text).unwrap().contains(wanted), "{wanted}");
                there.write_all(&(reply.len() as u32).to_ne_bytes()).unwrap();
                there.write_all(reply.as_bytes()).unwrap();
            }
        });
        Greetd(here)
    }

    fn entry(password: &str) -> Entry {
        let session = Session { id: "wind".into(), name: "Wind".into(), exec: "wind-session".into(), desktops: String::new(), x11: false };
        Entry { login: "ana".into(), password: Secret::from(password), session }
    }

    #[test]
    fn conversa_com_o_greetd() {
        const SECRET: &str = r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password: "}"#;
        const INFO: &str = r#"{"type":"auth_message","auth_message_type":"info","auth_message":"oi"}"#;
        const CODE: &str = r#"{"type":"auth_message","auth_message_type":"visible","auth_message":"Código:"}"#;
        const OK: &str = r#"{"type":"success"}"#;
        const NO: &str = r#"{"type":"error","error_type":"auth_error","description":"pam"}"#;
        let (tx, rx) = async_channel::bounded(1);
        let said = RefCell::new(Vec::new());
        let say = |s: Say| match s {
            Say::Note(t) => said.borrow_mut().push(t),
            Say::Question(t) => {
                said.borrow_mut().push(t);
                tx.try_send(Secret::from("123")).unwrap();
            }
            Say::End(_) => {}
        };
        // Um recado antes da senha não gasta a senha, e o código é perguntado à parte.
        let mut g = fake(&[("\"ana\"", INFO), ("post_auth", SECRET), ("\"certa\"", CODE), ("\"123\"", OK), ("start_session", OK)]);
        assert_eq!(talk(&mut g, entry("certa"), &rx, &say).unwrap(), End::Open);
        assert_eq!(*said.borrow(), ["oi", "Código:"]);
        let mut g = fake(&[("\"ana\"", SECRET), ("\"errada\"", NO)]);
        assert_eq!(talk(&mut g, entry("errada"), &rx, &say).unwrap(), End::Wrong);
        // Conta sem senha entra sem pergunta nenhuma.
        let mut g = fake(&[("\"ana\"", OK), ("start_session", OK)]);
        assert_eq!(talk(&mut g, entry(""), &rx, &say).unwrap(), End::Open);
        // O greetd caiu no meio.
        let mut g = fake(&[("\"ana\"", SECRET)]);
        assert!(talk(&mut g, entry("x"), &rx, &say).is_err());
    }
}
