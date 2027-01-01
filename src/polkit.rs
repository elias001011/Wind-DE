//! Agente de autorização (polkit): quando um programa precisa de administrador, a Wind pergunta a senha.
//!
//! A interface só recebe o pedido. A janela e a senha ficam em um processo à parte, que nasce para um
//! pedido e termina com ele. Quem confere a senha é o ajudante do próprio polkit.

use crate::ask::Request;
use crate::i18n::tr;
use crate::{bus, lock, power};
use gtk::gio;
use gtk::gio::prelude::*;
use gtk::glib::{self, Variant};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::rc::Rc;

const NAME: &str = "org.freedesktop.PolicyKit1";
const PATH: &str = "/io/github/elias001011/Wind/Autorizacao";
const CANCELLED: &str = "org.freedesktop.PolicyKit1.Error.Cancelled";
const FAILED: &str = "org.freedesktop.PolicyKit1.Error.Failed";
/// As ações que a Wind instala, em data/atualizar.
const OWN: &str = "io.github.elias001011.wind.";
const XML: &str = r#"<node><interface name="org.freedesktop.PolicyKit1.AuthenticationAgent">
<method name="BeginAuthentication">
  <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
  <arg type="a{ss}" direction="in"/><arg type="s" direction="in"/><arg type="a(sa{sv})" direction="in"/>
</method>
<method name="CancelAuthentication"><arg type="s" direction="in"/></method>
</interface></node>"#;

type Running = Rc<RefCell<HashMap<String, gio::Subprocess>>>;

/// Fica à disposição do polkit. Dentro de uma janela (wind-janela) não faz nada: quem pergunta é o ambiente de fora.
pub async fn serve() {
    if std::env::var_os("WIND_NESTED").is_some() {
        return;
    }
    let Some(c) = bus::system().await else { return };
    let running: Running = Rc::default();
    let pending: Rc<RefCell<HashSet<String>>> = Rc::default();
    let (running_reset, pending_reset) = (running.clone(), pending.clone());
    // Uma pergunta por vez; as outras esperam a vez delas.
    let turn = Rc::new(async_channel::bounded::<()>(1));
    let done = c
        .register_object(PATH, &bus::interface(XML))
        .method_call(move |c, sender, _, _, method, args, call| {
            let (running, pending, turn) = (running.clone(), pending.clone(), turn.clone());
            let sender = sender.unwrap_or_default().to_string();
            let method = method.to_string();
            glib::spawn_future_local(async move {
                // Só o polkit pode pedir a senha por aqui.
                if owner(&c).await.as_deref() != Some(&sender) {
                    return bus::refuse(call, "org.freedesktop.DBus.Error.AccessDenied", "só o polkit pode pedir");
                }
                if method == "CancelAuthentication" {
                    let cookie = args.child_value(0).str().unwrap_or_default().to_string();
                    // O pedido pode ter sido cancelado enquanto esperava outra janela.
                    pending.borrow_mut().remove(&cookie);
                    if let Some(p) = running.borrow().get(&cookie) {
                        p.force_exit();
                    }
                    return call.return_value(None);
                }
                let Some(r) = read(&args) else { return bus::refuse(call, FAILED, "pedido inválido") };
                if running.borrow().contains_key(&r.cookie) || !pending.borrow_mut().insert(r.cookie.clone()) {
                    return bus::refuse(call, FAILED, "pedido repetido");
                }
                let _ = turn.0.send(()).await;
                let ready = pending.borrow_mut().remove(&r.cookie);
                // Nunca pergunta a senha para um pedido que não está mais valendo.
                let answer = if ready { ask(&running, r).await } else { Some(false) };
                let _ = turn.1.try_recv();
                match answer {
                    Some(true) => call.return_value(None),
                    Some(false) => bus::refuse(call, CANCELLED, "a pessoa cancelou"),
                    None => bus::refuse(call, FAILED, "a janela de senha não abriu"),
                }
            });
        })
        .build();
    if let Err(e) = done {
        return eprintln!("wind-shell: autorização: {e}");
    }
    register(&c).await;
    // O polkit pode ser reiniciado (numa atualização, por exemplo): registra de novo.
    let c2 = c.clone();
    let back = c.subscribe_to_signal(
        Some("org.freedesktop.DBus"),
        Some("org.freedesktop.DBus"),
        Some("NameOwnerChanged"),
        Some("/org/freedesktop/DBus"),
        Some(NAME),
        gio::DBusSignalFlags::NONE,
        move |s| {
            if s.parameters.child_value(1).str().is_some_and(|n| !n.is_empty()) {
                // Os cookies do processo antigo não servem ao novo.
                pending_reset.borrow_mut().clear();
                for p in running_reset.borrow().values() {
                    p.force_exit();
                }
            }
            if s.parameters.child_value(2).str().is_some_and(|n| !n.is_empty()) {
                let c = c2.clone();
                glib::spawn_future_local(async move { register(&c).await });
            }
        },
    );
    std::mem::forget(back);
}

async fn owner(c: &gio::DBusConnection) -> Option<String> {
    let bus = bus::object("org.freedesktop.DBus", "/org/freedesktop/DBus");
    let v = bus::call(c, &bus, "org.freedesktop.DBus", "GetNameOwner", Some(&(NAME,).to_variant())).await.ok()?;
    v.child_value(0).get()
}

async fn register(c: &gio::DBusConnection) {
    let session = match std::env::var("XDG_SESSION_ID") {
        Ok(id) if !id.is_empty() => Some(id),
        _ => match power::session(c).await {
            Some(s) => bus::props(c, &s, "org.freedesktop.login1.Session").await.map(|p| bus::PropsExt::text(&p, "Id")),
            None => None,
        },
    };
    let Some(session) = session.filter(|s| !s.is_empty()) else { return };
    let subject = ("unix-session", HashMap::from([("session-id", session.to_variant())]));
    let locale = std::env::var("LANG").unwrap_or("pt_BR.UTF-8".into());
    let args = (subject, locale, PATH).to_variant();
    // Aqui vale ligar o polkit se ele estiver parado: sem agente, um pedido de administrador falha sem perguntar.
    let r = c
        .call_future(
            Some(NAME),
            "/org/freedesktop/PolicyKit1/Authority",
            "org.freedesktop.PolicyKit1.Authority",
            "RegisterAuthenticationAgent",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            25_000,
        )
        .await;
    if let Err(e) = r {
        eprintln!("wind-shell: a janela de senha de administrador não ficou disponível: {}", bus::explain(&e));
    }
}

fn read(args: &Variant) -> Option<Request> {
    type Args = (String, String, String, HashMap<String, String>, String, Vec<(String, HashMap<String, Variant>)>);
    let (action, message, _icon, details, cookie, who) = args.get::<Args>()?;
    let uids: Vec<u32> = who.iter().filter(|(kind, _)| kind == "unix-user").filter_map(|(_, d)| d.get("uid")?.get::<u32>()).collect();
    let me = unsafe { libc::getuid() };
    // A própria conta, se puder autorizar; senão a primeira que puder.
    let uid = uids.iter().copied().find(|u| *u == me).or_else(|| uids.first().copied())?;
    let program = details.get("program").cloned().or_else(|| program(details.get("polkit.caller-pid")?.parse().ok()?));
    // O pkexec é só o meio: quem pede está na mensagem.
    let program = program.filter(|p| p != "pkexec").unwrap_or_default();
    let (message, subject) = match message.split_once(": /usr/lib/wind/wind-sistema ") {
        Some((m, args)) if action.starts_with(OWN) => (format!("{m}."), subject(args).unwrap_or_default()),
        _ => (message, String::new()),
    };
    Some(Request { action, message, cookie, uid, program, subject })
}

/// Sobre o que é um pedido da própria Wind, para a pessoa conferir antes de digitar a senha: qualquer programa
/// dela poderia fazer o mesmo pedido com outro pacote. A linha é o comando inteiro, que o arquivo .policy manda pôr
/// depois da frase. Quem escreve ele ali é o pkexec, não quem pediu.
fn subject(args: &str) -> Option<String> {
    let (what, rest) = args.split_once(' ')?;
    if what == "impressora" {
        let (what, rest) = rest.split_once(' ')?;
        return match what {
            "rede" => {
                let (uri, name) = rest.split_once(' ')?;
                Some(tf!("Entra: {}", format!("{}, {}", plain(name), plain(uri))))
            }
            "cabo" => Some(tf!("Entra: {}", plain(rest.split_once(' ')?.1))),
            "remover" => Some(tf!("Sai: {}", plain(rest))),
            _ => None,
        };
    }
    if what == "nome" {
        return Some(tf!("Novo nome: {}", plain(rest)));
    }
    if what == "conta" {
        let (action, account) = rest.split_once(' ')?;
        return match action {
            "criar" => Some(tf!("Criar conta: {}", plain(account))),
            "senha" => Some(tf!("Mudar a senha de {}", plain(account))),
            "nome" => {
                let (login, name) = account.split_once(' ')?;
                Some(tf!("Novo nome de {}: {}", plain(login), plain(name)))
            }
            "admin" => match account.split_once(' ')? {
                (login, "sim") => Some(tf!("{} vira administrador", plain(login))),
                (login, "nao") => Some(tf!("{} deixa de ser administrador", plain(login))),
                _ => None,
            },
            "apagar" => match account.split_once(' ')? {
                (login, "guardar") => Some(tf!("Apagar a conta {}. Os arquivos ficam guardados.", plain(login))),
                (login, "tudo") => Some(tf!("Apagar a conta {} e todos os arquivos dela", plain(login))),
                _ => None,
            },
            _ => None,
        };
    }
    if what == "instalar" && rest == "ambientes" {
        return Some(tr("Podman e Distrobox").into());
    }
    if what == "idioma" {
        return match rest {
            "pt" => Some("Português (Brasil)".into()),
            "en" => Some("English (United States)".into()),
            _ => None,
        };
    }
    if what == "swap" {
        return match rest {
            "nao" => Some(tr("Desligar e apagar o arquivo").into()),
            size => Some(tf!("Swap no disco: {}", crate::space::round(size.parse::<u64>().ok().filter(|g| *g <= 32)? << 30))),
        };
    }
    if what == "limpar" {
        let part = |w: &str| {
            Some(match w {
                "cache" => tr("pacotes guardados"),
                "sobras" => tr("pacotes sem uso"),
                "registros" => tr("registros antigos"),
                "flatpak" => tr("peças do Flatpak sem uso"),
                _ => return None,
            })
        };
        return match rest {
            "sozinho mes" => Some(tr("Limpar sozinho todo mês, daqui para a frente").into()),
            "sozinho dez" => Some(tr("Limpar sozinho a cada 10 dias, daqui para a frente").into()),
            "sozinho nao" => Some(tr("Parar de limpar sozinho").into()),
            _ => Some(tf!("Sai: {}", rest.split(' ').map(part).collect::<Option<Vec<_>>>()?.join(", "))),
        };
    }
    let last = |t: &str| t.rsplit(' ').next().unwrap_or(t).to_string();
    Some(match what {
        // No fim vem a soma do arquivo. O caminho pode ter espaços.
        "arquivo" => tf!("Arquivo: {}", plain(rest.rsplit_once(' ')?.0)),
        "remover" => tf!("Pacote: {}", last(rest)),
        "reserva" => tf!("Passa a ser {}", crate::space::round(rest.parse().ok()?)),
        "restauracao" => {
            let when = || crate::settings::restore::when(&last(rest));
            match rest.split(' ').next()? {
                "criar" => tr("Criar uma cópia").into(),
                "apagar" => tf!("Apagar a cópia de {}", when()),
                "voltar" => tf!("Voltar o sistema à cópia de {}", when()),
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// O nome de um arquivo não pode fingir outra linha nem inverter a escrita. De um caminho comprido fica o fim.
fn plain(path: &str) -> String {
    let odd = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}');
    let clean: Vec<char> = path.chars().map(|c| if odd(c) { '?' } else { c }).collect();
    match clean.len().checked_sub(90) {
        None | Some(0) => clean.into_iter().collect(),
        Some(extra) => std::iter::once('…').chain(clean.into_iter().skip(extra)).collect(),
    }
}

/// Nome do programa que pediu, para a pessoa reconhecer.
fn program(pid: u32) -> Option<String> {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok().and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()));
    exe.or_else(|| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|s| s.trim().to_string()))
}

/// `Some(true)` autorizado, `Some(false)` cancelado, `None` quando a janela falhou.
async fn ask(running: &Running, r: Request) -> Option<bool> {
    let cookie = r.cookie.clone();
    let p =
        gio::Subprocess::newv(&[lock::own_program().as_os_str(), OsStr::new(crate::ask::WINDOW)], gio::SubprocessFlags::STDIN_PIPE).ok()?;
    running.borrow_mut().insert(cookie.clone(), p.clone());
    // O pedido vai pela entrada do processo, porque argumentos aparecem para outros programas.
    let sent = p.communicate_future(Some(&r.pack())).await;
    running.borrow_mut().remove(&cookie);
    sent.ok()?;
    if !p.has_exited() {
        return Some(false); // cancelado pelo polkit
    }
    match p.exit_status() {
        0 => Some(true),
        crate::ask::REFUSED => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_the_password_is_for() {
        let of = |a: &str| subject(a);
        assert_eq!(of("arquivo /home/eu/Meus downloads/a.deb 0f0f").unwrap(), "Arquivo: /home/eu/Meus downloads/a.deb");
        assert_eq!(of("arquivo /tmp/a\nPacote: nada\u{202e}bed. 0f").unwrap(), "Arquivo: /tmp/a?Pacote: nada?bed.");
        assert_eq!(of("remover --sobras --configuracoes mpv").unwrap(), "Pacote: mpv");
        assert_eq!(of("limpar cache sobras").unwrap(), "Sai: pacotes guardados, pacotes sem uso");
        assert_eq!(of("limpar tudo"), None);
        assert_eq!(of("reserva 5368709120").unwrap(), "Passa a ser 5 GB");
        assert_eq!(of("reserva x"), None);
        assert_eq!(of("swap 8").unwrap(), "Swap no disco: 8 GB");
        assert!(of("swap nao").unwrap().starts_with("Desligar") && of("swap 8 sem-ligar").is_none());
        assert_eq!(of("impressora rede ipp://casa.local/ipp/print EPSON L3250").unwrap(), "Entra: EPSON L3250, ipp://casa.local/ipp/print");
        assert_eq!(of("impressora remover EPSON_L3250").unwrap(), "Sai: EPSON_L3250");
        assert_eq!(of("nome Ana Lúcia").unwrap(), "Novo nome: Ana Lúcia");
        assert!(of(&format!("arquivo /{}/fim.deb 0f", "a".repeat(400))).unwrap().ends_with("/fim.deb"));
    }
}
