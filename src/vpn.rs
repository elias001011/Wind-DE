//! VPN pelo NetworkManager: a lista, ligar e desligar. A escolha do arquivo e as perguntas rodam num processo
//! próprio, que termina com a última janela: a interface não carrega nada disso.

use crate::bus::{self, Props, PropsExt};
use crate::dialog::Dialog;
use crate::i18n::tr;
use crate::net::{NM, path, root};
use crate::secret::{self, Secret};
use crate::ui::{self, px};
use crate::{config, dialog, system};
use gtk::glib::{Variant, VariantDict, VariantTy};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::collections::HashMap;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const COMMAND: &str = "vpn";
const LOGIN: &str = "--entrar";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const PLUGIN: &str = "/usr/lib/NetworkManager/VPN/nm-openvpn-service.name";

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Vpn {
    pub name: String,
    /// Pede usuário e senha.
    pub login: bool,
    pub state: State,
    /// Quando foi usada pela última vez.
    used: u64,
    saved: String,
    active: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum State {
    #[default]
    Off,
    Turning,
    On,
}

pub enum Failed {
    /// Falta a senha, ou ela não serve.
    Login,
    Other(String),
}

type All = HashMap<String, Props>;

fn is_vpn(kind: &str) -> bool {
    matches!(kind, "vpn" | "wireguard")
}

fn dict(v: Option<&Variant>) -> HashMap<String, String> {
    v.and_then(|v| v.get()).unwrap_or_default()
}

async fn settings(c: &gio::DBusConnection, saved: &str) -> Option<All> {
    let v = bus::call(c, &bus::object(NM, saved), "org.freedesktop.NetworkManager.Settings.Connection", "GetSettings", None).await.ok()?;
    v.child_value(0).get()
}

pub async fn all(c: &gio::DBusConnection) -> Vec<Vpn> {
    let place = bus::object(NM, "/org/freedesktop/NetworkManager/Settings");
    let Ok(list) = bus::call(c, &place, SETTINGS, "ListConnections", None).await else { return Vec::new() };
    let mut out = Vec::new();
    for saved in bus::object_paths(&list.child_value(0)) {
        let Some(s) = settings(c, &saved).await else { continue };
        let Some(one) = s.get("connection").filter(|x| is_vpn(&x.text("type"))) else { continue };
        let used = one.get("timestamp").and_then(|t| t.get()).unwrap_or(0);
        out.push(Vpn { name: one.text("id"), login: wants_login(&s), used, saved, ..Default::default() });
    }
    if out.is_empty() {
        return out;
    }
    let active = bus::props(c, &root(), NM).await.map(|p| p.paths("ActiveConnections")).unwrap_or_default();
    for a in active {
        let Some(p) = bus::props(c, &bus::object(NM, a.as_str()), ACTIVE).await else { continue };
        let saved = p.text("Connection");
        if let Some(v) = out.iter_mut().find(|v| v.saved == saved) {
            v.state = match p.uint("State") {
                2 => State::On,
                0 | 1 => State::Turning,
                _ => continue,
            };
            v.active = a;
        }
    }
    out.sort_by_key(|v| v.name.to_lowercase());
    out
}

fn wants_login(s: &All) -> bool {
    s.get("vpn").is_some_and(|v| dict(v.get("data")).get("connection-type").is_some_and(|t| t.starts_with("password")))
}

/// A que o botão liga: a última usada.
pub fn favourite(all: &[Vpn]) -> Option<&Vpn> {
    all.iter().max_by_key(|v| v.used)
}

/// Liga e espera conectar.
pub async fn turn_on(c: &gio::DBusConnection, v: &Vpn) -> Result<(), Failed> {
    let args = Variant::tuple_from_iter([path(&v.saved), path("/"), path("/")]);
    let r = bus::call(c, &root(), NM, "ActivateConnection", Some(&args)).await;
    let active = match r {
        Ok(r) => r.child_value(0).str().unwrap_or_default().to_string(),
        // Sem quem responda a senha, o NetworkManager recusa já no pedido.
        Err(e) if v.login && e.message().contains("ecrets") => return Err(Failed::Login),
        Err(e) => return Err(Failed::Other(tf!("Não deu certo: {}", bus::explain(&e)))),
    };
    for _ in 0..150 {
        match bus::props(c, &bus::object(NM, active.as_str()), ACTIVE).await.map(|p| p.uint("State")) {
            Some(2) => return Ok(()),
            Some(0 | 1) => glib::timeout_future(std::time::Duration::from_millis(400)).await,
            _ => break,
        }
    }
    Err(if v.login { Failed::Login } else { Failed::Other(tr("A VPN não conectou.").into()) })
}

pub async fn turn_off(c: &gio::DBusConnection, v: &Vpn) -> Result<(), glib::Error> {
    if v.active.is_empty() {
        return Ok(());
    }
    let args = Variant::tuple_from_iter([path(&v.active)]);
    bus::call(c, &root(), NM, "DeactivateConnection", Some(&args)).await.map(|_| ())
}

pub async fn remove(c: &gio::DBusConnection, v: &Vpn) -> Result<(), glib::Error> {
    crate::net::delete(c, &v.saved).await
}

/// Grava a conexão de novo com o que `edit` mudou.
async fn save(c: &gio::DBusConnection, saved: &str, edit: impl FnOnce(&mut All)) -> Result<(), glib::Error> {
    let Some(mut all) = settings(c, saved).await else { return Ok(()) };
    edit(&mut all);
    let entries = all.iter().map(|(section, props)| {
        let d = VariantDict::new(None);
        props.iter().for_each(|(k, v)| d.insert_value(k, v));
        Variant::from_dict_entry(&section.to_variant(), &d.end())
    });
    let map = Variant::array_from_iter_with_type(VariantTy::new("{sa{sv}}").unwrap(), entries);
    let o = bus::object(NM, saved);
    let args = Variant::tuple_from_iter([map]);
    bus::call(c, &o, "org.freedesktop.NetworkManager.Settings.Connection", "Update", Some(&args)).await.map(|_| ())
}

// Daqui para baixo, o processo próprio.

/// Abre a escolha de um arquivo.
pub fn open_add() {
    spawn(&[COMMAND]);
}

/// Pergunta usuário e senha e liga.
pub fn open_login(v: &Vpn) {
    spawn(&[COMMAND, LOGIN, &v.saved]);
}

fn spawn(args: &[&str]) {
    let r = Command::new(crate::lock::own_program()).args(args).stdin(Stdio::null()).spawn();
    match r {
        // Alguém tem que recolher o processo quando ele termina.
        Ok(mut p) => drop(std::thread::spawn(move || p.wait())),
        Err(e) => eprintln!("wind-shell: vpn: {e}"),
    }
}

pub fn run(args: Vec<String>) -> glib::ExitCode {
    glib::set_prgname(Some("wind-shell"));
    if !ui::prepare(&config::look(None)) || !gtk4_layer_shell::is_supported() {
        return glib::ExitCode::FAILURE;
    }
    let work = async move {
        let Some(c) = bus::system().await else { return };
        let r = match args.as_slice() {
            [flag, saved] if flag == LOGIN => login(&c, saved).await,
            [file] => add(&c, file.into()).await,
            _ => match choose().await {
                Some(f) => add(&c, f).await,
                None => Ok(()),
            },
        };
        if let Err(e) = r
            && !e.is_empty()
        {
            let d = Dialog::new("wind-vpn", "shield", tr("A VPN não ficou pronta"), &[e], None, tr("Fechar"));
            d.no.set_visible(false);
            d.answer().await;
        }
    };
    glib::MainContext::default().block_on(work);
    glib::ExitCode::SUCCESS
}

async fn choose() -> Option<PathBuf> {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(tr("Arquivos de VPN")));
    for end in ["ovpn", "conf"] {
        filter.add_suffix(end);
    }
    let filters = gio::ListStore::from_iter([filter]);
    let d = gtk::FileDialog::builder().title(tr("Escolher o arquivo da VPN")).accept_label(tr("Adicionar")).filters(&filters).build();
    d.open_future(None::<&gtk::Window>).await.ok()?.path()
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Kind {
    WireGuard,
    OpenVpn,
}

/// Pelo que está escrito nele: os dois jeitos usam ".conf".
fn kind(text: &str) -> Option<Kind> {
    let mut lines = text.lines().map(str::trim);
    if lines.clone().any(|l| l.eq_ignore_ascii_case("[Interface]")) && lines.clone().any(|l| l.starts_with("PrivateKey")) {
        return Some(Kind::WireGuard);
    }
    lines.any(|l| l == "client" || l.starts_with("remote ") || l == "tls-client").then_some(Kind::OpenVpn)
}

/// O WireGuard usa o nome do arquivo como nome da placa de rede, que é curto e simples.
fn device(stem: &str) -> String {
    let t: String = stem.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(15).collect();
    if t.is_empty() { "vpn".into() } else { t }
}

async fn add(c: &gio::DBusConnection, file: PathBuf) -> Result<(), String> {
    let small = std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() < 1024 * 1024);
    let text = if small { std::fs::read_to_string(&file).unwrap_or_default() } else { String::new() };
    let Some(kind) = kind(&text) else {
        return Err(tr("O arquivo não é de WireGuard nem de OpenVPN.").into());
    };
    let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "VPN".into());
    if kind == Kind::OpenVpn && !Path::new(PLUGIN).exists() {
        let lines = [tr("Falta baixar o programa do OpenVPN. A senha é pedida uma vez.").to_string()];
        if !dialog::ask("wind-vpn", "shield", &tf!("Adicionar {}?", name), &lines, &[], tr("Baixar")).await {
            return Ok(());
        }
        system::run(&["instalar", "vpn"]).await?;
    }
    let id = import(&file, kind, text, &name).await?;
    let args = Variant::tuple_from_iter([id.to_variant()]);
    let place = bus::object(NM, "/org/freedesktop/NetworkManager/Settings");
    let odd = |e: glib::Error| tf!("Não deu certo: {}", bus::explain(&e));
    let v = bus::call(c, &place, SETTINGS, "GetConnectionByUuid", Some(&args)).await.map_err(odd)?;
    let saved = v.child_value(0).str().unwrap_or_default().to_string();
    // Liga só quando a pessoa liga: sem isto, uma de WireGuard ligaria com o computador.
    let set = |all: &mut All| {
        let c = all.entry("connection".into()).or_default();
        c.insert("autoconnect".into(), false.to_variant());
        c.insert("id".into(), name.to_variant());
    };
    save(c, &saved, set).await.map_err(odd)?;
    let new = find(c, &saved).await.ok_or("")?;
    let _ = turn_off(c, &new).await;
    if new.login {
        return login(c, &saved).await;
    }
    let lines = [tr("Ela aparece no painel do sistema, onde você liga e desliga.").to_string()];
    let d = Dialog::new("wind-vpn", "shield", &tf!("{} adicionada", name), &lines, None, tr("Ligar agora"));
    d.no.set_label(tr("Depois"));
    if !d.answer().await {
        return Ok(());
    }
    match turn_on(c, &new).await {
        Err(Failed::Other(e)) => Err(e),
        _ => Ok(()),
    }
}

async fn find(c: &gio::DBusConnection, saved: &str) -> Option<Vpn> {
    all(c).await.into_iter().find(|v| v.saved == saved)
}

/// A configuração WireGuard contém chaves. Retire a cópia também se escrever/importar falhar.
struct TempVpn(PathBuf);
impl Drop for TempVpn {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Devolve o identificador da conexão nova.
async fn import(file: &Path, kind: Kind, text: String, name: &str) -> Result<String, String> {
    let (file, name) = (file.to_path_buf(), device(name));
    let work = move || {
        let mut copy = None;
        let (word, from) = match kind {
            // O de OpenVPN pode citar certificados que estão na mesma pasta: vai o próprio arquivo.
            Kind::OpenVpn => ("openvpn", file),
            Kind::WireGuard => {
                let dir = glib::user_runtime_dir().join(format!("wind-vpn-{}", glib::uuid_string_random()));
                std::fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
                let f = dir.join(format!("{name}.conf"));
                copy = Some(TempVpn(dir));
                // Tem a chave dentro: só o dono lê.
                let mut o = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&f).ok()?;
                std::io::Write::write_all(&mut o, text.as_bytes()).ok()?;
                ("wireguard", f)
            }
        };
        let o = Command::new("nmcli")
            .args(["connection", "import", "type", word, "file"])
            .arg(from)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output();
        drop(copy);
        let o = o.ok()?;
        if !o.status.success() {
            // A saída do importador pode incluir a linha da configuração que contém uma chave.
            eprintln!("wind-shell: vpn: importador saiu com {:?}", o.status.code());
            return None;
        }
        uuid(&String::from_utf8_lossy(&o.stdout))
    };
    let r = gio::spawn_blocking(work).await.ok().flatten();
    r.ok_or_else(|| tr("O NetworkManager não aceitou o arquivo.").into())
}

/// "Connection 'casa' (6f3c…) successfully added."
fn uuid(said: &str) -> Option<String> {
    let id = said.rsplit_once('(')?.1.split_once(')')?.0;
    (id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then(|| id.to_string())
}

async fn login(c: &gio::DBusConnection, saved: &str) -> Result<(), String> {
    let Some(v) = find(c, saved).await else { return Ok(()) };
    let before = settings(c, saved).await.and_then(|s| dict(s.get("vpn")?.get("data")).remove("username")).unwrap_or_default();
    secret::protect();
    let fields = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(10)).build();
    let user = gtk::Text::builder().placeholder_text(tr("Usuário")).text(before).hexpand(true).build();
    let password = secret::field(tr("Senha"));
    for f in [&user, &password] {
        let pill = gtk::Box::builder().css_classes(["ask-field"]).build();
        pill.append(f);
        fields.append(&pill);
    }
    let lines = [tr("Quem oferece a VPN dá um usuário e uma senha. Ficam guardados só neste computador.").to_string()];
    let d = Dialog::new("wind-vpn", "shield", &tf!("Entrar em {}", v.name), &lines, Some(fields.upcast_ref()), tr("Ligar"));
    d.keep_note();
    let (tx, rx) = async_channel::unbounded();
    let t = tx.clone();
    d.on_cancel(move || {
        let _ = t.send_blocking(false);
    });
    d.yes.connect_clicked(move |_| {
        let _ = tx.send_blocking(true);
    });
    let (p, yes) = (password.clone(), d.yes.clone());
    user.connect_activate(move |_| {
        p.grab_focus();
    });
    password.connect_activate(move |_| yes.emit_clicked());
    let (u, p, yes) = (user.clone(), password.clone(), d.yes.clone());
    let ready = move || yes.set_sensitive(u.text_length() > 0 && p.text_length() > 0);
    ready();
    let r = ready.clone();
    user.connect_changed(move |_| r());
    password.connect_changed(move |_| ready());
    d.window.present();
    if user.text_length() > 0 {
        password.grab_focus()
    } else {
        user.grab_focus()
    };
    while rx.recv().await.unwrap_or(false) {
        if password.text_length() == 0 || user.text_length() == 0 {
            continue;
        }
        let (name, typed) = (user.text().to_string(), Secret::take(&password));
        d.note.set_label(tr("Conectando…"));
        d.yes.set_sensitive(false);
        let set = |all: &mut All| {
            let vpn = all.entry("vpn".into()).or_default();
            let mut data = dict(vpn.get("data"));
            data.insert("username".into(), name);
            // Zero: o próprio NetworkManager guarda, num arquivo que só o administrador lê.
            data.insert("password-flags".into(), "0".into());
            vpn.insert("data".into(), data.to_variant());
            let word = String::from_utf8_lossy(typed.bytes()).into_owned();
            vpn.insert("secrets".into(), HashMap::from([("password".to_string(), word)]).to_variant());
        };
        if let Err(e) = save(c, saved, set).await {
            d.note.set_label(&tf!("Não deu certo: {}", bus::explain(&e)));
            continue;
        }
        match turn_on(c, &v).await {
            Ok(()) => break,
            Err(Failed::Login) => d.note.set_label(tr("Não conectou. Confira o usuário e a senha.")),
            Err(Failed::Other(e)) => d.note.set_label(&e),
        }
        password.grab_focus();
    }
    d.window.destroy();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_vpn_key_is_removed_when_import_aborts() {
        let dir = std::env::temp_dir().join(format!("wind-vpn-test-{}", glib::uuid_string_random()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let file = dir.join("test.conf");
        std::fs::write(&file, "test only").unwrap();
        drop(TempVpn(dir.clone()));
        assert!(!dir.exists());
    }

    #[test]
    fn tells_the_files_apart() {
        assert_eq!(kind("[Interface]\nPrivateKey = x\n[Peer]\n"), Some(Kind::WireGuard));
        assert_eq!(kind("client\ndev tun\nremote vpn.exemplo.com 1194\n"), Some(Kind::OpenVpn));
        assert_eq!(kind("[Interface]\nnada\n"), None);
        assert_eq!(kind(""), None);
    }

    #[test]
    fn names_the_device() {
        assert_eq!(device("wg0"), "wg0");
        assert_eq!(device("Minha VPN de São Paulo (casa)"), "MinhaVPNdeSoPau");
        assert_eq!(device("日本"), "vpn");
    }

    #[test]
    fn reads_the_new_one() {
        let said = "Connection 'casa (2)' (6f3c2f0e-1111-2222-3333-444455556666) successfully added.\n";
        assert_eq!(uuid(said).as_deref(), Some("6f3c2f0e-1111-2222-3333-444455556666"));
        assert_eq!(uuid("Error: failed (x)"), None);
    }

    #[test]
    fn the_button_uses_the_last_one() {
        let v = |n: &str, used| Vpn { name: n.into(), used, ..Default::default() };
        let all = [v("a", 1), v("b", 9), v("c", 0)];
        assert_eq!(favourite(&all).map(|v| v.name.as_str()), Some("b"));
    }
}
