//! Impressoras, pelos programas do CUPS. Nada aqui fica rodando: o serviço acorda quando a página abre ou algo é
//! impresso, e dorme de novo sozinho. Quem acha as da rede é o Avahi, também só durante a procura.

use crate::i18n::tr;
use crate::system;
use gtk::gio;
use gtk::glib;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Printer {
    pub queue: String,
    pub name: String,
    pub place: String,
    pub uri: String,
    pub default: bool,
    pub state: State,
    /// Documentos esperando.
    pub waiting: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum State {
    #[default]
    Ready,
    Printing,
    Stopped,
    NoPaper,
    NoInk,
    Jam,
    Open,
    Away,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub place: String,
    pub way: Way,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    /// Fala IPP: o endereço completo.
    Net(String),
    /// Ligada pelo cabo e sem IPP: o nome da porta no sistema.
    Usb(String),
}

impl Printer {
    pub fn status(&self) -> String {
        let state = match self.state {
            State::Ready if self.waiting > 0 => tr("Esperando a impressora"),
            State::Ready => tr("Pronta"),
            State::Printing => tr("Imprimindo"),
            State::Stopped => tr("Parada"),
            State::NoPaper => tr("Sem papel"),
            State::NoInk => tr("Sem tinta"),
            State::Jam => tr("Papel preso"),
            State::Open => tr("Com a tampa aberta"),
            State::Away => tr("Desligada ou fora da rede"),
        };
        let mut all = vec![state.to_string()];
        if self.default {
            all.insert(0, tr("Padrão").into());
        }
        match self.waiting {
            0 => {}
            1 => all.push(tr("1 documento na fila").into()),
            n => all.push(tf!("{} documentos na fila", n)),
        }
        all.join(" · ")
    }
}

pub fn ready() -> bool {
    system::has("lpstat") && system::has("ippfind")
}

fn output(program: &str, args: &[&str]) -> String {
    let o = Command::new(program).args(args).env("LC_ALL", "C").stdin(Stdio::null()).stderr(Stdio::null()).output();
    o.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

pub async fn all() -> Vec<Printer> {
    let work = || {
        // Sem nenhuma, cada pergunta espera um segundo por uma que não vem.
        let list = output("lpstat", &["-l", "-p"]);
        if list.is_empty() {
            return Vec::new();
        }
        read(&(list + &output("lpstat", &["-d", "-v"])), &output("lpstat", &["-o"]))
    };
    gio::spawn_blocking(work).await.unwrap_or_default()
}

fn read(text: &str, jobs: &str) -> Vec<Printer> {
    let mut all: Vec<Printer> = Vec::new();
    let mut default = "";
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("printer ") {
            let Some((queue, state)) = rest.split_once(' ') else { continue };
            let state = match state {
                s if s.starts_with("disabled") => State::Stopped,
                s if s.starts_with("now printing") => State::Printing,
                _ => State::Ready,
            };
            all.push(Printer { queue: queue.into(), name: queue.replace('_', " "), state, ..Default::default() });
        } else if let Some(d) = line.strip_prefix("system default destination: ") {
            default = d;
        } else if let Some(rest) = line.strip_prefix("device for ") {
            // O endereço também tem dois pontos: o nome da fila não.
            if let Some((queue, uri)) = rest.split_once(": ")
                && let Some(p) = all.iter_mut().find(|p| p.queue == queue)
            {
                p.uri = uri.into();
            }
        } else if let (Some(p), Some((what, value))) = (all.last_mut(), line.trim().split_once(": ")) {
            match what {
                "Description" => p.name = value.into(),
                "Location" => p.place = value.into(),
                "Alerts" if p.state != State::Stopped => p.state = alert(value).unwrap_or(p.state),
                _ => {}
            }
        }
    }
    for p in &mut all {
        p.default = p.queue == default;
        // Cada linha começa com a fila, um traço e o número.
        let mine = |l: &&str| l.split(' ').next().and_then(|id| id.rsplit_once('-')).is_some_and(|(q, _)| q == p.queue);
        p.waiting = jobs.lines().filter(mine).count();
    }
    all
}

/// O que a impressora diz que falta. "-warning" e "-report" são só um aviso antecipado.
fn alert(all: &str) -> Option<State> {
    all.split([' ', ',']).filter(|a| !a.ends_with("-warning") && !a.ends_with("-report")).find_map(|a| {
        Some(match a.trim_end_matches("-error") {
            "media-empty" | "media-needed" => State::NoPaper,
            "marker-supply-empty" | "toner-empty" => State::NoInk,
            "media-jam" => State::Jam,
            "cover-open" | "door-open" => State::Open,
            "offline" | "shutdown" | "timed-out" | "connecting-to-device" => State::Away,
            _ => return None,
        })
    })
}

/// Procura na rede e no cabo. Leva uns segundos.
pub async fn nearby(known: Vec<Printer>) -> Vec<Found> {
    let look = move || {
        // Quem conversa com a rede local só acorda com um toque no seu canal.
        let _ = std::os::unix::net::UnixStream::connect("/run/avahi-daemon/socket");
        let say = ["{}", "{service_name}", "{txt_note}"].join("\t");
        let net = output("ippfind", &["-T", "3", "_ipp._tcp", "_ipps._tcp", "-x", "echo", &say, ";"]);
        let mut all = usb(Path::new("/sys/bus/usb/devices"));
        all.extend(network(&net));
        all.retain(|f| match &f.way {
            Way::Net(uri) => !known.iter().any(|p| same(&p.uri, uri)),
            Way::Usb(_) => !known.iter().any(|p| p.uri.starts_with("usb:") && p.name == f.name),
        });
        all
    };
    gio::spawn_blocking(look).await.unwrap_or_default()
}

/// O mesmo aparelho pode aparecer com e sem criptografia.
fn same(a: &str, b: &str) -> bool {
    let host = |u: &str| u.split_once("://").map(|(_, r)| r.trim_end_matches('/').to_string());
    host(a).is_some() && host(a) == host(b)
}

fn network(text: &str) -> Vec<Found> {
    let mut all: Vec<Found> = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('\t').map(str::trim);
        let (Some(uri), Some(name)) = (parts.next(), parts.next()) else { continue };
        if !good_uri(uri) || name.is_empty() {
            continue;
        }
        // Uma ligada pelo cabo que fala IPP aparece como se fosse deste computador.
        let local = uri.split_once("://").is_some_and(|(_, r)| r.starts_with("localhost"));
        let place = if local { tr("Pelo cabo USB") } else { parts.next().filter(|p| !p.is_empty()).unwrap_or(tr("Na rede")) };
        // Com as duas formas, vale a comum, que funciona também nas antigas. A lista vem com ela antes ou depois.
        match all.iter_mut().find(|f| f.name == name) {
            Some(f) if uri.starts_with("ipp:") => f.way = Way::Net(uri.into()),
            Some(_) => {}
            None => all.push(Found { name: name.into(), place: place.into(), way: Way::Net(uri.into()) }),
        }
    }
    all.sort_by_key(|f| f.name.to_lowercase());
    all
}

/// Só o que o ajudante aceita: IPP, um computador e um caminho simples.
pub fn good_uri(uri: &str) -> bool {
    let Some(rest) = uri.strip_prefix("ipp://").or_else(|| uri.strip_prefix("ipps://")) else { return false };
    let Some((host, path)) = rest.split_once('/') else { return false };
    let (host, port) = host.split_once(':').unwrap_or((host, "631"));
    let simple = |t: &str, more: &str| t.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c));
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with('-')
        && simple(host, "._-")
        && (1..=5).contains(&port.len())
        && port.chars().all(|c| c.is_ascii_digit())
        && path.len() <= 200
        && simple(path, "._~/-")
}

/// O endereço que a pessoa digitou: um número de IP, um nome ou o endereço inteiro.
pub fn typed(text: &str) -> Option<String> {
    let t = text.trim();
    let uri = if t.contains("://") { t.to_string() } else { format!("ipp://{t}/ipp/print") };
    good_uri(&uri).then_some(uri)
}

/// Impressoras no cabo que não falam IPP: as que falam o `ipp-usb` já põe entre as da rede.
fn usb(root: &Path) -> Vec<Found> {
    let text = |p: &Path, f: &str| std::fs::read_to_string(p.join(f)).map(|t| t.trim().to_string()).unwrap_or_default();
    let (mut old, mut modern) = (Vec::new(), Vec::new());
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // Uma parte do aparelho: "1-4:1.0". Impressora é a classe 7, e o IPP pelo cabo é o jeito 4 dela.
        let Some((port, _)) = name.split_once(':') else { continue };
        if text(&e.path(), "bInterfaceClass") != "07" {
            continue;
        }
        if text(&e.path(), "bInterfaceProtocol") == "04" { modern.push(port.to_string()) } else { old.push(port.to_string()) }
    }
    old.sort();
    old.dedup();
    old.retain(|p| !modern.contains(p));
    old.into_iter()
        .map(|port| {
            let d = root.join(&port);
            let (maker, product) = (text(&d, "manufacturer"), text(&d, "product"));
            let name = if product.starts_with(&maker) { product } else { format!("{maker} {product}").trim().into() };
            let name = if name.is_empty() { tr("Impressora").into() } else { name };
            Found { name, place: tr("Pelo cabo USB").into(), way: Way::Usb(port) }
        })
        .collect()
}

pub async fn add(f: &Found) -> Result<(), String> {
    let name: String = f.name.chars().filter(|c| !c.is_control()).take(100).collect();
    match &f.way {
        Way::Net(uri) => system::run(&["impressora", "rede", uri, &name]).await,
        Way::Usb(port) => system::run(&["impressora", "cabo", port, &name]).await,
    }
}

pub async fn remove(p: &Printer) -> Result<(), String> {
    system::run(&["impressora", "remover", &p.queue]).await
}

/// Roda como a pessoa, sem senha: a padrão, a página de teste e a própria fila são coisas dela.
async fn own(program: &'static str, args: &[&str]) -> bool {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let work = move || {
        let quiet = |c: &mut Command| c.stdin(Stdio::null()).stdout(Stdio::null()).status().is_ok_and(|s| s.success());
        quiet(Command::new(program).args(args))
    };
    gio::spawn_blocking(work).await.unwrap_or(false)
}

pub async fn set_default(p: &Printer) -> bool {
    own("lpoptions", &["-d", &p.queue]).await
}

pub async fn test_page(p: &Printer) -> bool {
    own("lp", &["-d", &p.queue, "-t", tr("Página de teste"), "/usr/share/cups/data/default-testpage.pdf"]).await
}

pub async fn clear(p: &Printer) -> bool {
    own("cancel", &["-u", &glib::user_name().to_string_lossy(), &p.queue]).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "printer Epson is idle.  enabled since Sat Dec 26 07:06:00 2026
\tDescription: EPSON L3250 Series
\tAlerts: toner-low-warning media-empty-error
\tLocation: Sala
printer HP_Laser now printing HP_Laser-12.  enabled since Sat Dec 26 07:06:00 2026
\tDescription: HP Laser
\tAlerts: none
printer Velha disabled since Sat Dec 26 07:06:00 2026 -
\tPaused
system default destination: HP_Laser
device for Epson: ipp://casa.local:631/ipp/print
device for HP_Laser: usb://HP/Laser?serial=1
";

    #[test]
    fn reads_the_printers() {
        let jobs = "HP_Laser-12  elias  1024  Sat\nHP_Laser-13  elias  1024  Sat\nHP-3  elias  1  Sat\n";
        let all = read(LIST, jobs);
        assert_eq!(all.len(), 3);
        assert_eq!((all[0].name.as_str(), all[0].place.as_str(), all[0].state), ("EPSON L3250 Series", "Sala", State::NoPaper));
        assert_eq!(all[0].uri, "ipp://casa.local:631/ipp/print");
        assert_eq!(all[1].status(), "Padrão · Imprimindo · 2 documentos na fila");
        assert_eq!((all[2].name.as_str(), all[2].state), ("Velha", State::Stopped));
    }

    #[test]
    fn reads_the_network() {
        let text = "ipps://casa.local:631/ipp/print\tEPSON L3250\tSala\nipp://casa.local:631/ipp/print\tEPSON L3250\tSala\n\
                    ipp://localhost:60000/ipp/print\tHP DeskJet (USB)\t\nipp://x.local/$(rm)\tRuim\t\n";
        let all = network(text);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].way, Way::Net("ipp://casa.local:631/ipp/print".into()));
        assert_eq!((all[0].place.as_str(), all[1].place.as_str()), ("Sala", "Pelo cabo USB"));
        assert!(same("ipps://casa.local:631/ipp/print", "ipp://casa.local:631/ipp/print"));
        assert!(!same("", ""));
    }

    #[test]
    fn only_simple_addresses() {
        assert_eq!(typed(" 192.168.0.50 ").as_deref(), Some("ipp://192.168.0.50/ipp/print"));
        assert_eq!(typed("ipp://casa:631/ipp/print").as_deref(), Some("ipp://casa:631/ipp/print"));
        for bad in ["", "a b", "-x", "file:///etc/passwd", "socket://1.2.3.4", "1.2.3.4;reboot", "ipp://a:123456/x", "a/../b?c"] {
            assert_eq!(typed(bad), None, "{bad}");
        }
    }

    #[test]
    fn finds_the_ones_on_the_cable() {
        let root = std::env::temp_dir().join(format!("wind-usb-{}", std::process::id()));
        let put = |f: &str, t: &str| {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        put("1-4/manufacturer", "HP\n");
        put("1-4/product", "HP LaserJet 1020\n");
        put("1-4:1.0/bInterfaceClass", "07\n");
        put("1-4:1.0/bInterfaceProtocol", "02\n");
        put("1-5/product", "Moderna\n");
        put("1-5:1.0/bInterfaceClass", "07\n");
        put("1-5:1.0/bInterfaceProtocol", "02\n");
        put("1-5:1.1/bInterfaceClass", "07\n");
        put("1-5:1.1/bInterfaceProtocol", "04\n");
        put("1-6:1.0/bInterfaceClass", "03\n");
        let all = usb(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].name.as_str(), &all[0].way), ("HP LaserJet 1020", &Way::Usb("1-4".into())));
    }
}
