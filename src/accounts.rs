//! Contas na internet, pelo GNOME Online Accounts, e a busca no Nextcloud.
//! Sem conta adicionada nada disto está instalado nem rodando.

use crate::bus::{self, Props, PropsExt, Watch};
use crate::i18n::tr;
use gtk::gio::{self, prelude::*};
use gtk::glib::{self, Variant};
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};

/// Janela que adiciona a conta.
pub const PROGRAM: &str = "gnome-online-accounts-gtk";
const GOA: &str = "org.gnome.OnlineAccounts";
const ROOT: &str = "/org/gnome/OnlineAccounts";
const ACCOUNT: &str = "org.gnome.OnlineAccounts.Account";

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Account {
    path: String,
    /// "Nextcloud", "Google".
    pub provider: String,
    kind: String,
    /// Nome de entrada no servidor.
    user: String,
    pub name: String,
    /// A senha ou a permissão venceu.
    pub attention: bool,
    /// Endereço da pasta para o aplicativo de arquivos, como "davs://eu@nuvem/remote.php/webdav/".
    files: String,
}

impl Account {
    pub fn is_nextcloud(&self) -> bool {
        self.kind == "owncloud" && !self.files.is_empty()
    }
}

async fn call(path: &str, iface: &str, method: &str, args: Option<&Variant>) -> Result<Variant, glib::Error> {
    let c = gio::bus_get_future(gio::BusType::Session).await?;
    c.call_future(Some(GOA), path, iface, method, args, None, gio::DBusCallFlags::NONE, 10_000).await
}

/// Pergunta ao serviço de contas, que abre se estiver parado. Só chame se `PROGRAM` estiver instalado.
pub async fn all() -> Vec<Account> {
    let Ok(v) = call(ROOT, "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None).await else { return Vec::new() };
    let mut out: Vec<Account> = v.child_value(0).iter().filter_map(|e| read(&e)).collect();
    out.sort_by(|a, b| (&a.provider, &a.name).cmp(&(&b.provider, &b.name)));
    out
}

fn read(entry: &Variant) -> Option<Account> {
    let path = entry.child_value(0).str()?.to_string();
    let ifaces = entry.child_value(1).get::<HashMap<String, Props>>()?;
    let a = ifaces.get(ACCOUNT)?;
    let files =
        ifaces.get("org.gnome.OnlineAccounts.Files").filter(|_| !a.flag("FilesDisabled")).map(|f| f.text("Uri")).unwrap_or_default();
    Some(Account {
        path,
        provider: a.text("ProviderName"),
        kind: a.text("ProviderType"),
        user: a.text("Identity"),
        name: a.text("PresentationIdentity"),
        attention: a.flag("AttentionNeeded"),
        files,
    })
}

/// Avisa quando uma conta entra, sai ou muda.
pub async fn watch(f: impl Fn() + 'static) -> Vec<Watch> {
    let Some(c) = bus::session().await else { return Vec::new() };
    let f = std::rc::Rc::new(f);
    let subscribe = |iface: &str, signal: &str| {
        let f = f.clone();
        c.subscribe_to_signal(Some(GOA), Some(iface), Some(signal), None, None, gio::DBusSignalFlags::NONE, move |_| f())
    };
    vec![
        subscribe("org.freedesktop.DBus.ObjectManager", "InterfacesAdded"),
        subscribe("org.freedesktop.DBus.ObjectManager", "InterfacesRemoved"),
        subscribe("org.freedesktop.DBus.Properties", "PropertiesChanged"),
    ]
}

pub async fn remove(a: &Account) -> Result<(), String> {
    call(&a.path, ACCOUNT, "Remove", None).await.map(|_| ()).map_err(|e| {
        eprintln!("wind-shell: contas: {}", bus::explain(&e));
        tr("A conta não pôde ser removida.").into()
    })
}

// Busca no Nextcloud.

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    /// Pasta onde está, a partir da raiz da nuvem.
    pub folder: String,
    pub is_dir: bool,
    /// Para o aplicativo de arquivos, que baixa só na hora de abrir.
    pub uri: String,
}

/// Procura pelo nome nas contas do Nextcloud. Para logo se o servidor demorar.
pub async fn search(query: &str, limit: usize) -> Vec<Found> {
    let mut out = Vec::new();
    for a in all().await.into_iter().filter(Account::is_nextcloud) {
        let args = ("password",).to_variant();
        let Ok(v) = call(&a.path, "org.gnome.OnlineAccounts.PasswordBased", "GetPassword", Some(&args)).await else { continue };
        let Some(password) = v.child_value(0).str().map(str::to_string) else { continue };
        let q = query.to_string();
        out.extend(gio::spawn_blocking(move || ask(&a, &password, &q, limit)).await.unwrap_or_default());
    }
    out.truncate(limit);
    out
}

/// "davs://eu@nuvem.com/remote.php/webdav/" vira "https://nuvem.com".
fn server(files: &str) -> Option<String> {
    let (kind, rest) = files.split_once("://")?;
    let (host, path) = rest.split_once('/')?;
    let host = host.rsplit_once('@').map_or(host, |h| h.1);
    let web = if kind == "davs" { "https" } else { "http" };
    // O Nextcloud pode morar em uma subpasta do site.
    let before = path.split_once("remote.php").map_or("", |p| p.0);
    Some(format!("{web}://{host}/{before}").trim_end_matches('/').to_string())
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn body(user: &str, query: &str, limit: usize) -> String {
    // No LIKE do servidor, "%" e "_" valem qualquer coisa: aqui são letras comuns.
    let q = escape(&query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><d:searchrequest xmlns:d=\"DAV:\"><d:basicsearch>\
         <d:select><d:prop><d:resourcetype/></d:prop></d:select>\
         <d:from><d:scope><d:href>/files/{}</d:href><d:depth>infinity</d:depth></d:scope></d:from>\
         <d:where><d:like><d:prop><d:displayname/></d:prop><d:literal>%{q}%</d:literal></d:like></d:where>\
         <d:orderby/><d:limit><d:nresults>{limit}</d:nresults></d:limit></d:basicsearch></d:searchrequest>",
        escape(user)
    )
}

fn ask(a: &Account, password: &str, query: &str, limit: usize) -> Vec<Found> {
    let Some(server) = server(&a.files) else { return Vec::new() };
    let quote = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], "");
    // Pela entrada do curl, para a senha não aparecer na lista de processos.
    let config = format!(
        "url = \"{}/remote.php/dav/\"\nuser = \"{}:{}\"\nheader = \"Content-Type: text/xml\"\ndata = \"{}\"\n",
        quote(&server),
        quote(&a.user),
        quote(password),
        quote(&body(&a.user, query, limit)),
    );
    let child = Command::new("curl")
        .args(["--disable", "--silent", "--fail", "--max-time", "4", "--connect-timeout", "2", "--max-filesize", "1000000"])
        .args(["--user-agent", "Wind", "--request", "SEARCH", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return Vec::new() };
    if let Some(mut i) = child.stdin.take() {
        let _ = i.write_all(config.as_bytes());
    }
    let text = child.wait_with_output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    answers(&text, &a.files)
}

/// Lê os blocos `<d:response>` da resposta.
fn answers(xml: &str, files: &str) -> Vec<Found> {
    let part = |b: &str, tag: &str| {
        let from = b.find(&format!("<{tag}>"))? + tag.len() + 2;
        let to = b[from..].find(&format!("</{tag}>"))? + from;
        Some(b[from..to].to_string())
    };
    xml.split("<d:response>")
        .skip(1)
        .filter_map(|b| {
            let href = part(b, "d:href")?.replace("&amp;", "&");
            // "/remote.php/dav/files/usuário/Fotos/a.jpg": interessa o que vem depois do usuário.
            let inside = href.split_once("/dav/files/")?.1.split_once('/')?.1.trim_end_matches('/').to_string();
            let path = glib::Uri::unescape_string(&inside, None::<&str>)?.to_string();
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
            (!name.is_empty()).then(|| Found {
                name: name.into(),
                folder: folder.into(),
                is_dir: b.contains("<d:collection"),
                uri: format!("{}/{inside}", files.trim_end_matches('/')),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_server() {
        assert_eq!(server("davs://eu@nuvem.com/remote.php/webdav/").as_deref(), Some("https://nuvem.com"));
        assert_eq!(server("dav://eu%40x@10.0.0.2:8080/nc/remote.php/dav/files/eu/").as_deref(), Some("http://10.0.0.2:8080/nc"));
        assert_eq!(server("lixo"), None);
    }

    #[test]
    fn reads_the_answer_and_escapes_the_question() {
        let xml = "<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\">\
            <d:response><d:href>/remote.php/dav/files/eu/Fotos/Fam%c3%adlia%20%26%20amigos/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>\
            <d:response><d:href>/remote.php/dav/files/eu/lista.txt</d:href><d:propstat><d:prop><d:resourcetype/></d:prop></d:propstat></d:response></d:multistatus>";
        let f = answers(xml, "davs://eu@nuvem.com/remote.php/webdav/");
        assert_eq!((f[0].name.as_str(), f[0].folder.as_str(), f[0].is_dir), ("Família & amigos", "Fotos", true));
        assert_eq!(
            f[1],
            Found {
                name: "lista.txt".into(),
                folder: "".into(),
                is_dir: false,
                uri: "davs://eu@nuvem.com/remote.php/webdav/lista.txt".into()
            }
        );
        assert!(answers("<html>erro</html>", "").is_empty());
        assert!(body("eu", "a%<b>", 5).contains("%a\\%&lt;b&gt;%"));
    }
}
