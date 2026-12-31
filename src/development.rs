//! Ambientes de programação sob demanda. Distrobox separa dependências, não é uma barreira
//! de segurança. A pasta do projeto é escolhida pela pessoa e nunca apagada pela Wind.
use crate::i18n::tr;
use crate::{dialog, system};
use gtk::prelude::*;
use gtk::{gio, glib};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::Duration;
use wind_ui::{pieces, style::px, window};

pub const COMMAND: &str = "ambientes";
pub const TERMINAL: &str = "ambiente-terminal";
const APP: &str = "io.github.elias001011.Wind.Ambientes";
const IMAGE: &str = "docker.io/library/debian:13-slim";
const LABEL: &str = "io.github.elias001011.wind.devenv";
const FLUTTER: &str = include_str!("../data/dev/flutter.py");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Kind { Node, Python, Flutter }

impl Kind {
    fn name(self) -> &'static str {
        match self { Self::Node => "Node.js", Self::Python => "Python", Self::Flutter => "Flutter" }
    }
    fn packages(self) -> &'static str {
        match self {
            Self::Node => "nodejs npm git ca-certificates build-essential",
            Self::Python => "python3 python3-venv python3-pip git ca-certificates build-essential",
            Self::Flutter => "python3 curl ca-certificates git unzip xz-utils zip libglu1-mesa clang cmake ninja-build pkg-config libgtk-3-dev build-essential",
        }
    }
    fn provision(self) -> Vec<&'static str> {
        match self {
            Self::Node => vec!["/bin/sh", "-c", "/usr/bin/node --version && /usr/bin/npm --version"],
            Self::Python => vec!["/bin/sh", "-c", "/usr/bin/python3 --version && /usr/bin/python3 -m venv --help >/dev/null"],
            Self::Flutter => vec!["/usr/bin/python3", "-c", FLUTTER],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Env {
    id: String,
    name: String,
    kind: Kind,
    project: PathBuf,
    #[serde(default)]
    container_id: Option<String>,
    ready: bool,
}
impl Env {
    fn container(&self) -> String { format!("wind-dev-{}", self.id) }
}

fn id_ok(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn random_id() -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Distrobox 1.x compõe o comando de criação no shell. Não entregamos nomes/caminhos com
/// metacaracteres a ele. A pasta do projeto não entra no comando de criação.
fn safe_home(path: &Path) -> bool {
    path.is_absolute() && path.to_str().is_some_and(|p| !p.is_empty()
        && !p.chars().any(|c| c.is_control() || "\\\"'`$;|&<>()!:".contains(c)))
}

#[derive(Clone)]
struct Store(PathBuf);

impl Store {
    fn new() -> Self { Self(glib::user_data_dir().join("wind/ambientes")) }
    fn dir(&self, e: &Env) -> PathBuf { self.0.join(&e.id) }
    fn home(&self, e: &Env) -> PathBuf { self.dir(e).join("home") }

    fn load(&self, id: &str) -> Option<Env> {
        if !id_ok(id) || self.0.is_symlink() { return None; }
        let dir = self.0.join(id);
        let file = dir.join("environment.json");
        if dir.is_symlink() || file.is_symlink() || !file.is_file() || fs::metadata(&file).ok()?.len() > 65536 {
            return None;
        }
        let e: Env = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        (e.id == id && e.project.is_absolute()).then_some(e)
    }

    fn all(&self) -> Vec<Env> {
        if self.0.is_symlink() { return vec![]; }
        let mut all: Vec<_> = fs::read_dir(&self.0).into_iter().flatten().flatten()
            .filter_map(|f| f.file_name().to_str().and_then(|id| self.load(id))).collect();
        all.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        all
    }

    fn create(&self, kind: Kind, name: String, project: PathBuf) -> Result<Env, String> {
        let project = project.canonicalize().map_err(|e| e.to_string())?;
        if !project.is_dir() || project.to_str().is_none() { return Err(tr("Escolha uma pasta de projeto válida.").into()); }
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.0).map_err(|e| e.to_string())?;
        if self.0.is_symlink() || !safe_home(&self.0) { return Err(tr("A pasta de ambientes não é segura para o Distrobox.").into()); }
        let e = Env { id: random_id().map_err(|e| e.to_string())?, name, kind, project, container_id: None, ready: false };
        // Diretório exclusivo; jamais reutiliza uma pasta que a pessoa já possuía.
        fs::DirBuilder::new().mode(0o700).create(self.dir(&e)).map_err(|e| e.to_string())?;
        fs::DirBuilder::new().mode(0o700).create(self.home(&e)).map_err(|e| e.to_string())?;
        self.save(&e)?;
        Ok(e)
    }

    fn save(&self, e: &Env) -> Result<(), String> {
        let dir = self.dir(e);
        if !id_ok(&e.id) || dir.is_symlink() || !dir.is_dir() { return Err(tr("Ambiente não reconhecido.").into()); }
        let tmp = dir.join(format!(".record-{}", random_id().map_err(|e| e.to_string())?));
        let mut out = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
        let data = serde_json::to_vec(e).map_err(|e| e.to_string())?;
        let result = out.write_all(&data).and_then(|_| out.sync_all()).and_then(|_| fs::rename(&tmp, dir.join("environment.json")));
        if result.is_err() { let _ = fs::remove_file(&tmp); }
        result.map_err(|e| e.to_string())
    }

    fn forget(&self, e: &Env) -> Result<(), String> {
        // Nunca remove a pasta pessoal ou a pasta do projeto: elas podem conter código.
        self.load(&e.id).ok_or_else(|| tr("Ambiente não reconhecido.").to_string())?;
        fs::remove_file(self.dir(e).join("environment.json")).map_err(|e| e.to_string())
    }
}

fn installed() -> bool {
    Path::new("/usr/bin/podman").is_file() && Path::new("/usr/bin/distrobox").is_file()
}

fn command(program: &str) -> Command {
    let mut c = Command::new(program);
    // Não herda tokens, conexões remotas Podman, DBX_* ou outros ambientes de ferramentas.
    c.env_clear().env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").env("SHELL", "/bin/bash")
        .env("DBX_CONTAINER_MANAGER", "podman").env("DBX_SUDO_PROGRAM", "/bin/false")
        .env("DBX_NON_INTERACTIVE", "0");
    if let Some((login, _)) = crate::pam::account(unsafe { libc::getuid() }) {
        c.env("USER", &login).env("LOGNAME", login);
    }
    for key in ["HOME", "XDG_RUNTIME_DIR", "XDG_DATA_HOME", "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME", "XDG_STATE_HOME", "XDG_DATA_DIRS", "XDG_CONFIG_DIRS", "DISPLAY",
        "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "XAUTHORITY", "TERM", "COLORTERM", "LANG", "LANGUAGE"] {
        if let Some(v) = std::env::var_os(key) { c.env(key, v); }
    }
    c
}

fn podman() -> Command { command("/usr/bin/podman") }
fn distrobox() -> Command { command("/usr/bin/distrobox") }

fn rootless() -> Result<(), String> {
    if !installed() || unsafe { libc::geteuid() } == 0 {
        return Err(tr("É necessário instalar o Podman e o Distrobox para uso sem root.").into());
    }
    if !safe_home(&glib::home_dir()) || std::env::var_os("HOME").is_some_and(|p| !safe_home(Path::new(&p))) || !crate::pam::account(unsafe { libc::getuid() }).is_some_and(|(login, _)| crate::account::good_login(&login)) {
        return Err(tr("A pasta de ambientes não é segura para o Distrobox.").into());
    }
    let o = podman().args(["info", "--format", "json"]).output().map_err(|e| e.to_string())?;
    if !o.status.success() { return Err(format!("{} {}", tr("Não consegui consultar o Podman."), String::from_utf8_lossy(&o.stderr).trim())); }
    let info: serde_json::Value = serde_json::from_slice(&o.stdout).map_err(|e| e.to_string())?;
    if info["host"]["security"]["rootless"].as_bool() != Some(true) || info["host"]["serviceIsRemote"].as_bool() != Some(false) {
        return Err(tr("Somente o Podman local e sem root é aceito.").into());
    }
    Ok(())
}

struct Container { id: String, running: bool }

fn owned_container(e: &Env, output: &str) -> Option<Container> {
    let mut fields = output.trim().split('|');
    let id = fields.next()?;
    let name = fields.next()?;
    let label = fields.next()?;
    let running = match fields.next()? { "true" => true, "false" => false, _ => return None };
    if fields.next().is_some() || id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit())
        || name.trim_start_matches('/') != e.container() || label != e.id
        || e.container_id.as_ref().is_some_and(|expected| expected != id) { return None; }
    Some(Container { id: id.into(), running })
}

fn inspect(e: &Env) -> Result<Option<Container>, String> {
    let name = e.container();
    let status = podman().args(["container", "exists", &name]).status().map_err(|e| e.to_string())?;
    if status.code() == Some(1) { return Ok(None); }
    if !status.success() { return Err(tr("Não consegui consultar o Podman.").into()); }
    let o = podman().args(["container", "inspect", &name]).output().map_err(|e| e.to_string())?;
    if !o.status.success() { return Err(format!("{} {}", tr("Não consegui consultar o Podman."), String::from_utf8_lossy(&o.stderr).trim())); }
    let info: serde_json::Value = serde_json::from_slice(&o.stdout).map_err(|e| e.to_string())?;
    let c = &info[0];
    let running = c["State"]["Running"].as_bool().ok_or_else(|| tr("Não consegui consultar o Podman.").to_string())?;
    let fields = format!("{}|{}|{}|{}", c["Id"].as_str().unwrap_or_default(), c["Name"].as_str().unwrap_or_default(),
        c["Config"]["Labels"][LABEL].as_str().unwrap_or_default(), running);
    owned_container(e, &fields).map(Some).ok_or_else(|| tr("O contêiner não pertence a este ambiente.").to_string())

}

fn create_args(e: &Env, home: &Path) -> Option<Vec<String>> {
    if !id_ok(&e.id) || !safe_home(home) { return None; }
    Some(vec!["create".into(), "--name".into(), e.container(), "--image".into(), IMAGE.into(),
        "--home".into(), home.to_str()?.into(), "--pull".into(), "--yes".into(), "--no-entry".into(),
        "--unshare-process".into(), "--unshare-netns".into(), "--additional-packages".into(), e.kind.packages().into(),
        "--additional-flags".into(), format!("--label {LABEL}={}", e.id)])
}

fn enter_args(id: &str, tty: bool, custom: &[&str]) -> Vec<String> {
    let mut a: Vec<String> = ["enter", "--name", id, "--clean-path", "--no-workdir"].into_iter().map(str::to_string).collect();
    if !tty { a.push("--no-tty".into()); }
    a.push("--".into());
    a.extend(custom.iter().map(|s| s.to_string()));
    a
}

enum Operation { Prepare, Update, Stop, Remove }
enum Event { Log(String), Done(Result<(), String>) }
type Sender = async_channel::Sender<Event>;

fn log(tx: &Sender, text: &str) { let _ = tx.try_send(Event::Log(text.to_string())); }

fn drain(mut reader: impl Read + Send + 'static, tx: Sender) {
    std::thread::spawn(move || {
        let mut bytes = [0u8; 4096];
        while let Ok(n) = reader.read(&mut bytes) {
            if n == 0 { break; }
            let s: String = String::from_utf8_lossy(&bytes[..n]).chars()
                .filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
            log(&tx, &s);
        }
    });
}

/// Só o processo criado para este pedido recebe o cancelamento. O contêiner criado para
/// preparar/atualizar é parado separadamente, pelo ID verificado.
fn run_command(mut c: Command, tx: &Sender, cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { return Err(tr("Operação cancelada.").into()); }
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0)
        .spawn().map_err(|e| e.to_string())?;
    // Caso o contêiner suma entre a conferência e o enter, responde NÃO ao pedido de recriar.
    if let Some(mut input) = child.stdin.take() { let _ = input.write_all(b"n\n"); }
    if let Some(out) = child.stdout.take() { drain(out, tx.clone()); }
    if let Some(err) = child.stderr.take() { drain(err, tx.clone()); }
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return if cancel.load(Ordering::Relaxed) { Err(tr("Operação cancelada.").into()) }
                else if status.success() { Ok(()) } else { Err(tf!("O comando terminou com erro: {}.", status)) };
        }
        if cancel.load(Ordering::Relaxed) {
            unsafe { libc::kill(-(child.id() as i32), libc::SIGTERM); }
            std::thread::sleep(Duration::from_millis(500));
            if child.try_wait().ok().flatten().is_none() {
                unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL); }
                let _ = child.wait();
            }
            return Err(tr("Operação cancelada.").into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn enter(id: &str, custom: &[&str], tx: &Sender, cancel: &AtomicBool) -> Result<(), String> {
    let mut c = distrobox();
    c.args(enter_args(id, false, custom));
    run_command(c, tx, cancel)
}

fn stop(id: &str, tx: &Sender) -> Result<(), String> {
    let mut c = podman();
    c.args(["stop", "--time", "8", id]);
    run_command(c, tx, &AtomicBool::new(false))
}

fn work(store: &Store, mut e: Env, op: Operation, tx: &Sender, cancel: &AtomicBool) -> Result<(), String> {
    rootless()?;
    let prior = inspect(&e)?;
    match op {
        Operation::Stop => {
            if let Some(c) = prior.filter(|c| c.running) { stop(&c.id, tx)?; }
            return Ok(());
        }
        Operation::Remove => {
            if let Some(c) = prior {
                // O ID imutável, não o nome, protege contra a substituição do contêiner.
                let mut remove = podman();
                remove.args(["rm", "--force", &c.id]);
                run_command(remove, tx, &AtomicBool::new(false))?;
            }
            return store.forget(&e);
        }
        Operation::Prepare | Operation::Update => {}
    }
    if prior.as_ref().is_some_and(|c| c.running) { return Err(tr("Pare o ambiente antes de preparar ou atualizar.").into()); }
    if matches!(op, Operation::Update) && prior.is_none() { return Err(tr("O contêiner não existe. Prepare o ambiente de novo.").into()); }
    let home = store.home(&e);
    if store.dir(&e).is_symlink() || home.is_symlink() || !home.is_dir() { return Err(tr("A pasta do ambiente não é segura.").into()); }
    e.ready = false;
    if prior.is_none() { e.container_id = None; }
    store.save(&e)?;
    let result: Result<(), String> = (|| {
        if prior.is_none() {
            log(tx, tr("Baixando a imagem oficial do Debian…"));
            let mut c = distrobox();
            c.args(create_args(&e, &home).ok_or_else(|| tr("A pasta de ambientes não é segura para o Distrobox.").to_string())?);
            run_command(c, tx, cancel)?;
        }
        let owned = inspect(&e)?.ok_or_else(|| tr("O contêiner não existe. Prepare o ambiente de novo.").to_string())?;
        e.container_id = Some(owned.id.clone());
        store.save(&e)?;
        log(tx, tr("Preparando os pacotes dentro do contêiner…"));
        if matches!(op, Operation::Update) {
            enter(&owned.id, &["/bin/sh", "-c", "sudo -n /usr/bin/apt-get update && sudo -n /usr/bin/env DEBIAN_FRONTEND=noninteractive /usr/bin/apt-get -y --no-remove upgrade"], tx, cancel)?;
        } else if prior.is_some() {
            // Um cancelamento pode ter interrompido o apt; só tenta reparar ao pedir de novo.
            let repair = format!("sudo -n /usr/bin/apt-get update && sudo -n /usr/bin/env DEBIAN_FRONTEND=noninteractive /usr/bin/apt-get -y --no-remove -f install && sudo -n /usr/bin/env DEBIAN_FRONTEND=noninteractive /usr/bin/apt-get -y --no-remove install {}", e.kind.packages());
            enter(&owned.id, &["/bin/sh", "-c", &repair], tx, cancel)?;
        }
        // A primeira entrada instala os pacotes adicionais. O teste confirma a ferramenta.
        enter(&owned.id, &e.kind.provision(), tx, cancel)?;
        Ok(())
    })();
    // Depois de preparar/atualizar, até no cancelamento, não deixamos o contêiner iniciado.
    let stopped = if let Some(c) = inspect(&e)?.filter(|c| c.running) { stop(&c.id, tx) } else { Ok(()) };
    match (result, stopped) {
        (Err(e), Err(s)) => return Err(format!("{e} {}: {s}", tr("Também não consegui parar o contêiner."))),
        (Err(e), _) => return Err(e),
        (_, Err(e)) => return Err(e),
        (Ok(()), Ok(())) => {}
    }
    e.ready = true;
    store.save(&e)
}

fn launch_terminal(e: &Env) -> Result<(), String> {
    let command = format!("wind-shell {TERMINAL} {}", e.id);
    let app = gio::AppInfo::create_from_commandline(&command, Some(&e.name), gio::AppInfoCreateFlags::NEEDS_TERMINAL)
        .map_err(|e| e.to_string())?;
    app.launch(&[], gio::AppLaunchContext::NONE).map_err(|e| e.to_string())
}

pub fn terminal(id: &str) -> glib::ExitCode {
    let result = (|| -> Result<(), String> {
        let store = Store::new();
        let e = store.load(id).filter(|e| e.ready).ok_or_else(|| tr("Ambiente não reconhecido.").to_string())?;
        rootless()?;
        let c = inspect(&e)?.ok_or_else(|| tr("O contêiner não existe. Prepare o ambiente de novo.").to_string())?;
        let project = e.project.canonicalize().map_err(|e| e.to_string())?;
        if !project.is_dir() || project != e.project { return Err(tr("Escolha uma pasta de projeto válida.").into()); }
        let project = format!("/run/host{}", project.to_str().ok_or_else(|| tr("Escolha uma pasta de projeto válida.").to_string())?);
        // O caminho vai como argumento, não por interpolação no script.
        let script = "cd -- \"$1\" || exit; if [ -d \"$HOME/.wind-sdk/current/bin\" ]; then export PATH=\"$HOME/.wind-sdk/current/bin:$PATH\"; fi; export FLUTTER_SUPPRESS_ANALYTICS=true DART_SUPPRESS_ANALYTICS=true; exec /bin/bash -i";
        let mut command = distrobox();
        command.args(enter_args(&c.id, true, &["/bin/bash", "-c", script, "wind", &project]));
        Err(command.exec().to_string())
    })();
    if let Err(e) = result { eprintln!("{e}"); glib::ExitCode::FAILURE } else { glib::ExitCode::SUCCESS }
}

struct Page {
    window: gtk::ApplicationWindow,
    store: Store,
    controls: gtk::Box,
    list: gtk::Box,
    status: gtk::Label,
    output: gtk::TextBuffer,
    output_view: gtk::ScrolledWindow,
    cancel: gtk::Button,
    busy: Cell<bool>,
    cancellation: RefCell<Option<Arc<AtomicBool>>>,
}

fn button(text: &str) -> gtk::Button {
    gtk::Button::builder().label(text).css_classes(["pill-button"]).build()
}

pub fn run() -> glib::ExitCode {
    wind_ui::style::own_env();
    let app = gtk::Application::builder().application_id(APP).build();
    wind_ui::follow(&app);
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() { return window.present(); }
        Page::new(app);
    });
    app.run_with_args::<&str>(&[])
}

impl Page {
    fn new(app: &gtk::Application) {
        let w = window::new(app, tr("Ambientes de programação"), (px(690), px(700)));
        let root = pieces::page();
        root.append(&pieces::head(tr("Ambientes de programação")));
        root.append(&crate::ui::note(tr("Cada ambiente tem dependências e pasta pessoal separadas. O Distrobox tem acesso aos seus arquivos e não é uma barreira de segurança.")));
        let controls = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(12)).build();
        root.append(&controls);
        let store = Store::new();
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(10)).build();
        let status = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["dim"]).build();
        let output = gtk::TextBuffer::new(None::<&gtk::TextTagTable>);
        let view = gtk::TextView::builder().buffer(&output).editable(false).cursor_visible(false).monospace(true).wrap_mode(gtk::WrapMode::Char).build();
        let scroll = gtk::ScrolledWindow::builder().height_request(px(125)).child(&view).visible(false).build();
        root.append(&status);
        root.append(&scroll);
        let cancel = button(tr("Cancelar"));
        cancel.set_visible(false);
        cancel.set_halign(gtk::Align::End);
        root.append(&cancel);
        let page = Rc::new(Page { window: w.clone(), store, controls, list, status, output, output_view: scroll, cancel, busy: Cell::new(false), cancellation: RefCell::default() });
        page.form();
        page.fill();
        let weak = Rc::downgrade(&page);
        page.cancel.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade()
                && let Some(c) = p.cancellation.borrow().as_ref() {
                c.store(true, Ordering::Relaxed);
                p.cancel.set_sensitive(false);
                p.status.set_label(tr("Cancelando…"));
            }
        });
        let p = page.clone();
        w.connect_close_request(move |_| {
            if p.busy.get() {
                p.status.set_label(tr("Aguarde o pedido ou cancele a preparação."));
                glib::Propagation::Stop
            } else { glib::Propagation::Proceed }
        });
        w.set_child(Some(&window::page(&w, tr("Ambientes de programação"), &root)));
        w.present();
    }

    fn form(self: &Rc<Self>) {
        pieces::clear(&self.controls);
        if !installed() {
            let install = button(tr("Instalar"));
            let card = pieces::Card::new();
            card.add(&pieces::row(Some("download"), tr("Podman e Distrobox"), tr("Instala uma vez, pelos repositórios do sistema. Nenhum contêiner abre com a sessão."), Some(install.upcast_ref())));
            self.controls.append(&card.0);
            let p = self.clone();
            install.connect_clicked(move |_| {
                p.set_busy(true, false);
                p.status.set_label(tr("Baixando o que falta. A senha é pedida uma vez."));
                let p = p.clone();
                glib::spawn_future_local(async move {
                    let r = system::run(&["instalar", "ambientes"]).await;
                    p.set_busy(false, false);
                    p.status.set_label(&match r {
                        Ok(()) if installed() => tr("Pronto").to_string(),
                        Ok(()) => tr("É necessário instalar o Podman e o Distrobox para uso sem root.").to_string(),
                        Err(e) => e,
                    });
                    p.form();
                    p.fill();
                });
            });
        } else {
            self.controls.append(&pieces::head(tr("Novo ambiente")));
            let card = pieces::Card::new();
            let kind = gtk::DropDown::from_strings(&["Node.js", "Python", "Flutter"]);
            card.add(&pieces::row(None, tr("Ferramentas"), "", Some(kind.upcast_ref())));
            let name = gtk::Entry::builder().placeholder_text(tr("Nome do projeto")).max_length(80).hexpand(true).build();
            name.update_property(&[gtk::accessible::Property::Label(tr("Nome do projeto"))]);
            card.add(&pieces::row(None, tr("Nome"), "", Some(name.upcast_ref())));
            let choose = button(tr("Escolher pasta"));
            let path = Rc::new(RefCell::new(None::<PathBuf>));
            let create = button(tr("Criar ambiente"));
            create.set_sensitive(false);
            let line = pieces::row(None, tr("Pasta do projeto"), tr("Os arquivos ficam onde já estão."), Some(choose.upcast_ref()));
            card.add(&line);
            card.add(&pieces::row(None, "", "", Some(create.upcast_ref())));
            self.controls.append(&card.0);
            self.controls.append(&crate::ui::note(tr("Usa a imagem oficial do Debian 13. O SDK do Flutter pode precisar de vários gigabytes de disco.")));
            let (w, path2, l, b) = (self.window.clone(), path.clone(), line.clone(), create.clone());
            choose.connect_clicked(move |_| {
                let (w, path, l, b) = (w.clone(), path2.clone(), l.clone(), b.clone());
                glib::spawn_future_local(async move {
                    let d = gtk::FileDialog::builder().title(tr("Escolher pasta")).modal(true).build();
                    if let Some(p) = d.select_folder_future(Some(&w)).await.ok().and_then(|f| f.path()) {
                        pieces::say(&l, &p.to_string_lossy());
                        path.replace(Some(p));
                        b.set_sensitive(true);
                    }
                });
            });
            let p = self.clone();
            create.connect_clicked(move |_| {
                let Some(project) = path.borrow().clone() else { return };
                let name = name.text().trim().to_string();
                let name = if name.is_empty() { project.file_name().unwrap_or_default().to_string_lossy().into_owned() } else { name };
                let kind = [Kind::Node, Kind::Python, Kind::Flutter][kind.selected().min(2) as usize];
                match p.store.create(kind, name, project) {
                    Ok(e) => p.start(e, Operation::Prepare),
                    Err(e) => p.status.set_label(&e),
                }
            });
        }
        if self.list.parent().is_some() { return; }
        self.controls.append(&pieces::head(tr("Seus ambientes")));
        self.controls.append(&self.list);
    }

    fn fill(self: &Rc<Self>) {
        pieces::clear(&self.list);
        let all = self.store.all();
        if all.is_empty() { self.list.append(&crate::ui::note(tr("Nenhum ambiente criado."))); }
        for e in all {
            let card = pieces::Card::new();
            card.add(&pieces::row(Some("terminal"), &e.name, &format!("{} · {} · {}", e.kind.name(),
                if e.ready { tr("Pronto") } else { tr("Preparação pendente") }, e.project.display()), None));
            let buttons = gtk::Box::builder().spacing(px(6)).build();
            let enter = button(if e.ready { tr("Abrir terminal") } else { tr("Preparar") });
            let update = button(tr("Atualizar"));
            update.set_sensitive(e.ready);
            let stop = button(tr("Parar"));
            let remove = button(tr("Remover"));
            for b in [&enter, &update, &stop, &remove] { buttons.append(b); }
            card.add(&pieces::row(None, "", "", Some(buttons.upcast_ref())));
            let (p, e1) = (self.clone(), e.clone());
            enter.connect_clicked(move |_| {
                if e1.ready {
                    if let Err(err) = launch_terminal(&e1) { p.status.set_label(&err); }
                } else { p.start(e1.clone(), Operation::Prepare); }
            });
            let (p, e1) = (self.clone(), e.clone());
            update.connect_clicked(move |_| p.start(e1.clone(), Operation::Update));
            let (p, e1) = (self.clone(), e.clone());
            stop.connect_clicked(move |_| p.confirm(e1.clone(), false));
            let p = self.clone();
            remove.connect_clicked(move |_| p.confirm(e.clone(), true));
            self.list.append(&card.0);
        }
    }

    fn confirm(self: &Rc<Self>, e: Env, remove: bool) {
        let p = self.clone();
        glib::spawn_future_local(async move {
            let (title, yes, lines) = if remove {
                (tr("Remover este ambiente?"), tr("Remover"), vec![e.name.clone(),
                    tr("O sistema de arquivos do contêiner será removido, inclusive os pacotes e arquivos que não estão no projeto ou na pasta pessoal. Os processos em andamento serão encerrados.").into(),
                    tr("Os arquivos do projeto e da pasta pessoal separada ficam no disco.").into(),
                    e.project.display().to_string(), p.store.home(&e).display().to_string()])
            } else {
                (tr("Parar este ambiente?"), tr("Parar"), vec![e.name.clone(), tr("Encerra os processos em andamento; os arquivos ficam no disco.").into()])
            };
            if dialog::ask("wind-ambientes", "terminal", title, &lines, &[], yes).await {
                p.start(e, if remove { Operation::Remove } else { Operation::Stop });
            }
        });
    }

    fn set_busy(&self, busy: bool, cancelable: bool) {
        self.busy.set(busy);
        self.controls.set_sensitive(!busy);
        self.cancel.set_visible(busy && cancelable);
        self.cancel.set_sensitive(true);
    }

    fn start(self: &Rc<Self>, e: Env, op: Operation) {
        if self.busy.get() { return; }
        let cancelable = matches!(op, Operation::Prepare | Operation::Update);
        self.set_busy(true, cancelable);
        self.status.set_label(tr("Aguarde…"));
        self.output.set_text("");
        self.output_view.set_visible(true);
        let flag = Arc::new(AtomicBool::new(false));
        self.cancellation.replace(Some(flag.clone()));
        let (tx, rx) = async_channel::bounded(128);
        let store = self.store.clone();
        std::thread::spawn(move || {
            let r = work(&store, e, op, &tx, &flag);
            let _ = tx.send_blocking(Event::Done(r));
        });
        let p = self.clone();
        glib::spawn_future_local(async move {
            while let Ok(event) = rx.recv().await {
                match event {
                    Event::Log(text) => {
                        p.output.insert(&mut p.output.end_iter(), &text);
                        if p.output.char_count() > 20_000 {
                            p.output.delete(&mut p.output.start_iter(), &mut p.output.iter_at_offset(p.output.char_count() - 16_000));
                        }
                    }
                    Event::Done(r) => {
                        p.status.set_label(&r.err().unwrap_or_else(|| tr("Pronto").to_string()));
                        p.cancellation.replace(None);
                        p.set_busy(false, false);
                        p.fill();
                        break;
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn env() -> Env { Env { id: "1234567890abcdef1234567890abcdef".into(), name: "my project".into(),
        kind: Kind::Python, project: "/home/me/my project".into(), container_id: None, ready: false } }
    #[test]
    fn arguments_are_fixed_and_rootless() {
        let e = env();
        let a = create_args(&e, Path::new("/home/me/.local/share/wind/home")).unwrap();
        assert!(a.contains(&IMAGE.to_string()) && a.contains(&"--no-entry".to_string()));
        assert!(a.contains(&format!("--label {LABEL}={}", e.id)));
        assert!(!a.iter().any(|s| s == "--root" || s == "--init" || s == "/home/me/my project"));
        assert!(create_args(&e, Path::new("/tmp/$HOME")).is_none());
        let a = enter_args("id", true, &["bash", "-c", "cd -- \"$1\"", "wind", "/home/me/a; b"]);
        assert_eq!(a.last().unwrap(), "/home/me/a; b");
        assert!(!a.contains(&"--yes".to_string()));
    }
    #[test]
    fn only_our_exact_container_is_accepted() {
        let e = env();
        let id = "a".repeat(64);
        let ok = format!("{id}|{}|{}|true", e.container(), e.id);
        assert_eq!(owned_container(&e, &ok).unwrap().id, id);
        assert!(owned_container(&e, &format!("{id}|{}|other|false", e.container())).is_none());
        assert!(owned_container(&e, &format!("{id}|unrelated|{}|false", e.id)).is_none());
        let mut old = e.clone();
        old.container_id = Some("b".repeat(64));
        assert!(owned_container(&old, &ok).is_none());
        assert!(!id_ok("../source"));
    }
    #[test]
    fn forgetting_never_removes_files() {
        let dir = std::env::temp_dir().join(format!("wind-dev-test-{}", random_id().unwrap()));
        let project = dir.join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("code"), "source").unwrap();
        let store = Store(dir.join("envs"));
        let e = store.create(Kind::Node, "Test".into(), project.clone()).unwrap();
        fs::write(store.home(&e).join("also-code"), "source").unwrap();
        store.forget(&e).unwrap();
        assert!(project.join("code").exists());
        assert!(store.home(&e).join("also-code").exists());
        assert!(store.all().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
