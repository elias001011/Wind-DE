//! Projetos que a pessoa abriu: sem índice, sem procura de repositórios e sem acesso à rede.
//! Só a pasta e o último programa escolhido entram na pequena lista particular.

use crate::i18n::tr;
use gtk::prelude::*;
use gtk::{gio, glib};
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub const COMMAND: &str = "projeto";
const LIMIT: usize = 8;
const MAX_FILE: u64 = 256 * 1024;
const MAX_PATH: usize = 4096;
const CODE: &str = "com.visualstudio.code";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tool {
    Code,
    Terminal,
}

impl Tool {
    pub fn title(self) -> &'static str {
        match self {
            Self::Code => tr("Abrir projeto no VS Code"),
            Self::Terminal => tr("Abrir projeto no terminal"),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Code => "VS Code",
            Self::Terminal => tr("Terminal"),
        }
    }
}

/// Os bytes guardam também nomes de arquivo que não são UTF-8 no Linux.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    folder: Vec<u8>,
    pub tool: Tool,
}

impl Recent {
    fn new(folder: &Path, tool: Tool) -> Self {
        Self { folder: folder.as_os_str().as_bytes().to_vec(), tool }
    }

    pub fn path(&self) -> PathBuf {
        PathBuf::from(OsString::from_vec(self.folder.clone()))
    }

    fn valid(&self) -> bool {
        self.folder.len() <= MAX_PATH && !self.folder.contains(&0) && self.path().is_absolute()
    }
}

fn history_file() -> PathBuf {
    glib::user_config_dir().join("wind/projetos.json")
}

fn read(file: &Path) -> Vec<Recent> {
    let Ok(f) = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(file) else { return Vec::new() };
    let Ok(meta) = f.metadata() else { return Vec::new() };
    if !meta.is_file() || meta.len() > MAX_FILE || meta.permissions().mode() & 0o077 != 0 {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if f.take(MAX_FILE + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_FILE {
        return Vec::new();
    }
    let all: Vec<Recent> = serde_json::from_slice(&bytes).unwrap_or_default();
    let mut list: Vec<Recent> = Vec::new();
    for recent in all.into_iter().filter(Recent::valid) {
        if !list.iter().any(|r| r.folder == recent.folder) {
            list.push(recent);
        }
        if list.len() >= LIMIT {
            break;
        }
    }
    list
}

pub fn recent() -> Vec<Recent> {
    // Não consulta as pastas: elas podem estar em um disco que a pessoa tirou.
    read(&history_file())
}

fn change(file: &Path, f: impl FnOnce(&mut Vec<Recent>)) -> io::Result<()> {
    let dir = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file.with_extension("lock"))?;
    if !lock.metadata()?.is_file() || unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::other("project history busy"));
    }
    let mut list = read(file);
    f(&mut list);
    if list.is_empty() {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        };
    }
    let temporary = dir.join(format!(".projetos-{}.json", glib::uuid_string_random()));
    let saved = (|| {
        let mut out = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
        serde_json::to_writer(&mut out, &list).map_err(io::Error::other)?;
        out.flush()?;
        std::fs::rename(&temporary, file)
    })();
    if saved.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    saved
}

fn remember_at(file: &Path, folder: &Path, tool: Tool) -> io::Result<()> {
    let recent = Recent::new(folder, tool);
    if !recent.valid() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    change(file, |list| {
        list.retain(|r| r.folder != recent.folder);
        list.insert(0, recent);
        list.truncate(LIMIT);
    })
}

pub fn remove(folder: &Path) -> io::Result<()> {
    change(&history_file(), |list| list.retain(|r| r.path() != folder))
}

pub fn clear() -> io::Result<()> {
    change(&history_file(), Vec::clear)
}

/// Nemo entrega uma URI local (%U), que não divide nomes com espaços em vários argumentos.
/// Também aceitamos caminhos absolutos ao usar a linha de comando.
fn from_arg(arg: &OsStr) -> Option<PathBuf> {
    let path = PathBuf::from(arg);
    if path.is_absolute() {
        return Some(path);
    }
    let uri = arg.to_str()?;
    if !uri.starts_with("file:///") {
        return None;
    }
    gio::File::for_uri(uri).path().filter(|p| p.is_absolute())
}

/// Os nomes são fixos. Resolva o programa antes de entrar na pasta que a pessoa escolheu:
/// um PATH com "." nunca deve executar um código que estivesse dentro do projeto.
fn program_dirs() -> Vec<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).filter(|p| p.is_absolute()).collect()
}

fn program(name: &str) -> Option<PathBuf> {
    program_dirs()
        .into_iter()
        .map(|p| p.join(name))
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

fn with_folder(program: PathBuf, option: &str, folder: &Path) -> Vec<OsString> {
    let mut arg = OsString::from(option);
    arg.push(folder);
    vec![program.into_os_string(), arg]
}

fn code(folder: &Path) -> Option<Vec<OsString>> {
    if let Some(code) = program("code") {
        return Some(vec![code.into_os_string(), folder.as_os_str().to_owned()]);
    }
    let flatpak = program("flatpak")?;
    // Consulta o ref instalado, nunca procura ou baixa no Flathub.
    if std::process::Command::new(&flatpak)
        .args(["info", "--show-ref", CODE])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        // Respeita as permissões já dadas ao aplicativo; não concede acesso extra a arquivos.
        Some(vec![flatpak.into_os_string(), "run".into(), CODE.into(), folder.as_os_str().to_owned()])
    } else {
        None
    }
}

fn terminal(folder: &Path) -> Option<Vec<OsString>> {
    // É o lançador padrão do Wind OS; respeita o terminal escolhido no sistema.
    if let Some(exe) = program("xdg-terminal-exec") {
        return Some(with_folder(exe, "--dir=", folder));
    }
    // Também funciona em distribuições que ainda não o trazem.
    for (name, option) in [
        ("ptyxis", "--working-directory="),
        ("gnome-terminal", "--working-directory="),
        ("kgx", "--working-directory="),
        ("xfce4-terminal", "--working-directory="),
        ("foot", "--working-directory="),
        ("alacritty", "--working-directory="),
    ] {
        if let Some(exe) = program(name) {
            return Some(with_folder(exe, option, folder));
        }
    }
    for (name, option) in [("konsole", "--workdir"), ("kitty", "--directory")] {
        if let Some(exe) = program(name) {
            return Some(vec![exe.into_os_string(), option.into(), folder.as_os_str().to_owned()]);
        }
    }
    for name in ["xterm", "x-terminal-emulator"] {
        if let Some(exe) = program(name) {
            return Some(vec![exe.into_os_string()]);
        }
    }
    None
}

/// `Ok(false)` significa que o programa foi chamado, mas não foi possível guardar a lista.
pub fn open(folder: &Path, tool: Tool) -> Result<bool, &'static str> {
    let folder = folder.canonicalize().ok().filter(|p| p.is_dir()).ok_or(tr("A pasta do projeto não está disponível."))?;
    let args = match tool {
        Tool::Code => code(&folder).ok_or(tr("O VS Code não está instalado."))?,
        Tool::Terminal => terminal(&folder).ok_or(tr("Nenhum terminal instalado"))?,
    };
    let args: Vec<_> = args.iter().map(OsString::as_os_str).collect();
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE);
    launcher.set_cwd(&folder);
    // Também as ferramentas que o lançador chamar não devem procurar executáveis dentro do projeto.
    if let Ok(path) = std::env::join_paths(program_dirs()) {
        launcher.setenv("PATH", &path, true);
    }
    for (key, _) in wind_ui::style::OWN_ENV {
        launcher.unsetenv(key);
    }
    // GSubprocess cuida do filho sem esperar o editor ou terminal fechar.
    launcher.spawn(&args).map_err(|_| tr("Não consegui abrir o projeto."))?;
    Ok(remember_at(&history_file(), &folder, tool).is_ok())
}

pub fn open_in_ui(notices: &std::rc::Rc<crate::notices::Notices>, folder: &Path, tool: Tool) {
    match open(folder, tool) {
        Ok(true) => {}
        Ok(false) => notices.say("alert", tr("Projetos"), tr("O projeto abriu, mas não consegui guardar a lista."), None),
        Err(e) => notices.say("alert", tr("Projetos"), e, None),
    }
}

pub fn cli(args: Vec<OsString>) -> glib::ExitCode {
    let result = match args.as_slice() {
        [mode, folder] => {
            let tool = match mode.to_str() {
                Some("codigo") => Some(Tool::Code),
                Some("terminal") => Some(Tool::Terminal),
                _ => None,
            };
            match (tool, from_arg(folder)) {
                (Some(tool), Some(folder)) => open(&folder, tool),
                _ => Err(tr("Escolha uma pasta local para abrir o projeto.")),
            }
        }
        _ => Err(tr("Escolha uma pasta local para abrir o projeto.")),
    };
    match result {
        Ok(true) => glib::ExitCode::SUCCESS,
        Ok(false) => {
            notify(tr("O projeto abriu, mas não consegui guardar a lista."));
            glib::ExitCode::SUCCESS
        }
        Err(e) => {
            notify(e);
            glib::ExitCode::FAILURE
        }
    }
}

/// Só uma mensagem local e sem nomes de pasta.
fn notify(text: &str) {
    eprintln!("wind-shell: {text}");
    let hints: std::collections::HashMap<String, glib::Variant> = Default::default();
    let args = ("Wind", 0u32, "dialog-warning", tr("Projetos"), text, Vec::<String>::new(), hints, -1i32).to_variant();
    if let Ok(c) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        let _ = c.call_sync(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "Notify",
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            1000,
            gio::Cancellable::NONE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_data_and_remote_uris_are_rejected() {
        let sample = Path::new("/tmp/a project; '$(touch should-not-exist)'");
        let uri = gio::File::for_path(sample).uri();
        assert_eq!(from_arg(OsStr::new(uri.as_str())).as_deref(), Some(sample));
        assert_eq!(from_arg(sample.as_os_str()).as_deref(), Some(sample));
        assert!(from_arg(OsStr::new("smb://host/project")).is_none());
        assert!(from_arg(OsStr::new("file://other-host/tmp/project")).is_none());
        assert!(from_arg(OsStr::new("--help")).is_none());
        let args = with_folder("/usr/bin/terminal".into(), "--dir=", sample);
        assert_eq!(args.len(), 2);
        assert_eq!(args[1], OsString::from(format!("--dir={}", sample.display())));
    }

    #[test]
    fn recent_is_bounded_private_and_keeps_latest_tool() {
        let dir = std::env::temp_dir().join(format!("wind-projects-{}", glib::uuid_string_random()));
        let file = dir.join("recent.json");
        for i in 0..12 {
            remember_at(&file, &PathBuf::from(format!("/tmp/projeto {i}")), Tool::Code).unwrap();
        }
        remember_at(&file, Path::new("/tmp/projeto 8"), Tool::Terminal).unwrap();
        let list = read(&file);
        assert_eq!(list.len(), LIMIT);
        assert_eq!(list[0], Recent::new(Path::new("/tmp/projeto 8"), Tool::Terminal));
        assert_eq!(list.iter().filter(|r| r.path() == Path::new("/tmp/projeto 8")).count(), 1);
        assert_eq!(std::fs::File::open(&file).unwrap().metadata().unwrap().permissions().mode() & 0o777, 0o600);
        change(&file, |list| list.retain(|r| r.path() != Path::new("/tmp/projeto 8"))).unwrap();
        assert_eq!(read(&file).len(), LIMIT - 1);
        change(&file, Vec::clear).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
