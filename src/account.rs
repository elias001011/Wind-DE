//! A conta de quem está usando o computador: o nome que aparece e a senha. O nome é mudado pelo ajudante, com a
//! senha de administrador. A senha é mudada pelo `passwd` do sistema, que pede a atual.

use crate::i18n::tr;
use crate::secret::Secret;
use crate::{pam, system};
use gtk::gio;
use std::io::{Read, Write};
use std::process::{Command, Stdio};

pub const LONGEST: usize = 60;

/// Nome de entrada e nome que aparece.
pub fn me() -> (String, String) {
    pam::account(unsafe { libc::getuid() }).unwrap_or_default()
}

/// O ajudante confere de novo.
pub fn good_name(name: &str) -> bool {
    let odd = |c: char| {
        c.is_control() || matches!(c, ':' | ',' | '=' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
    };
    !name.trim().is_empty() && name.trim().chars().count() <= LONGEST && !name.contains(odd)
}

/// As contas de pessoas são as mesmas que aparecem na tela de entrada.
pub fn others() -> Vec<crate::greeter::Account> {
    let (own, _) = me();
    crate::greeter::accounts(&std::fs::read_to_string("/etc/passwd").unwrap_or_default())
        .into_iter().filter(|a| a.login != own && good_login(&a.login)).collect()
}

/// Só nomes de entrada locais, sem espaços, opção de comando ou delimitador.
pub fn good_login(login: &str) -> bool {
    (1..=32).contains(&login.len()) && login.as_bytes()[0].is_ascii_lowercase()
        && login.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

pub async fn set_other_name(login: &str, name: &str) -> Result<(), String> {
    system::run(&["conta", "nome", login, name.trim()]).await
}

/// Administrador é quem está no grupo sudo, o mesmo que o instalador usa e o polkit confere.
pub fn is_admin(login: &str) -> bool {
    admin_in(&std::fs::read_to_string("/etc/group").unwrap_or_default(), login)
}

fn admin_in(groups: &str, login: &str) -> bool {
    let line = groups.lines().find(|l| l.starts_with("sudo:"));
    line.and_then(|l| l.rsplit(':').next()).is_some_and(|l| l.split(',').any(|u| u == login))
}

pub async fn set_admin(login: &str, on: bool) -> Result<(), String> {
    system::run(&["conta", "admin", login, if on { "sim" } else { "nao" }]).await
}

/// Sem `files`, a pasta pessoal fica guardada em /home, só para o administrador.
pub async fn delete(login: &str, files: bool) -> Result<(), String> {
    system::run(&["conta", "apagar", login, if files { "tudo" } else { "guardar" }]).await
}

pub async fn new_password(login: &str, new: Secret, create: bool) -> Result<(), String> {
    if !good_login(login) {
        return Err(tr("Nome de usuário inválido.").into());
    }
    if std::str::from_utf8(new.bytes()).map_or(true, |s| s.chars().count() < 8) {
        return Err(tr("Escolha uma senha mais comprida.").into());
    }
    if new.bytes().iter().any(|b| b.is_ascii_control()) {
        return Err(tr("A senha não pode conter caracteres de controle.").into());
    }
    system::run_secret(&["conta", if create { "criar" } else { "senha" }, login], new).await
}

pub async fn set_name(name: &str) -> Result<(), String> {
    system::run(&["nome", name.trim()]).await
}

/// A conta já tem senha? Sem uma, o `passwd` não pergunta a atual.
pub fn has_password() -> bool {
    let o = Command::new("passwd").arg("-S").env("LC_ALL", "C").stdin(Stdio::null()).stderr(Stdio::null()).output();
    o.map_or(true, |o| String::from_utf8_lossy(&o.stdout).split(' ').nth(1) != Some("NP"))
}

/// As senhas vão pela entrada do programa, porque argumentos aparecem para os outros. `now` é `None` sem senha atual.
pub async fn set_password(now: Option<Secret>, new: Secret) -> Result<(), String> {
    gio::spawn_blocking(move || {
        let missing = |_| tr("O pedido falhou.").to_string();
        let mut p = Command::new("passwd")
            .env("LC_ALL", "C")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(missing)?;
        let all = lines(now.as_ref(), &new);
        // Fechar a entrada faz o programa desistir se a senha nova não servir, em vez de perguntar outra vez.
        let sent = p.stdin.take().map(|mut i| i.write_all(all.bytes()));
        let mut said = String::new();
        if let Some(e) = p.stderr.take() {
            let _ = e.take(16 * 1024).read_to_string(&mut said);
        }
        let done = p.wait().is_ok_and(|s| s.success());
        if done && matches!(sent, Some(Ok(()))) { Ok(()) } else { Err(reason(&said).into()) }
    })
    .await
    .unwrap_or_else(|_| Err(tr("O pedido falhou.").into()))
}

fn lines(now: Option<&Secret>, new: &Secret) -> Secret {
    let mut v = Vec::with_capacity(now.map_or(0, |n| n.len() + 1) + 2 * (new.len() + 1));
    for s in now.into_iter().chain([new, new]) {
        v.extend_from_slice(s.bytes());
        v.push(b'\n');
    }
    Secret::from_bytes(v)
}

fn reason(said: &str) -> &'static str {
    let has = |all: &[&str]| all.iter().any(|t| said.contains(t));
    // Com a senha atual errada ele nem chega a perguntar a nova.
    if !has(&["New password", "new password"]) && has(&["Authentication token manipulation error", "Authentication failure"]) {
        tr("A senha atual não confere.")
    } else if has(&["longer password", "too short", "shorter than"]) {
        tr("Escolha uma senha mais comprida.")
    } else if has(&["has not been changed", "same as the old", "Password unchanged"]) {
        tr("A senha nova é igual à atual.")
    } else if has(&["too simple", "too similar", "simplistic", "palindrome", "dictionary", "BAD PASSWORD", "case changes", "is rotated"]) {
        tr("Escolha uma senha mais difícil de adivinhar.")
    } else {
        tr("O sistema não aceitou a senha nova.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(good_name("Ana Lúcia D'Ávila"));
        for bad in ["", "  ", "a:b", "a,b", "a=b", "a\nb", "a\u{202e}b"] {
            assert!(!good_name(bad), "{bad:?}");
        }
        assert!(good_name(&"é".repeat(LONGEST)) && !good_name(&"é".repeat(LONGEST + 1)));
    }

    #[test]
    fn who_is_admin() {
        let g = "root:x:0:\nsudo:x:27:ana,bia\nusers:x:100:caio\n";
        assert!(admin_in(g, "ana") && admin_in(g, "bia"));
        assert!(!admin_in(g, "caio") && !admin_in(g, "an") && !admin_in("", "ana") && !admin_in(g, ""));
    }

    #[test]
    fn login_names() {
        for good in ["ana", "ana-2", "ana_silva"] { assert!(good_login(good)); }
        for bad in ["", "-ana", "2ana", "ANA", "ana:root", "ana\nroot", "../root", "a b", "a$"] {
            assert!(!good_login(bad), "{bad:?}");
        }
        assert!(!good_login(&"a".repeat(33)));
    }

    #[test]
    fn what_passwd_gets() {
        let (a, b) = (Secret::from("velha"), Secret::from("nova"));
        assert_eq!(lines(Some(&a), &b).bytes(), b"velha\nnova\nnova\n");
        assert_eq!(lines(None, &b).bytes(), b"nova\nnova\n");
    }

    #[test]
    fn reasons() {
        let wrong = "Current password: passwd: Authentication token manipulation error\npasswd: password unchanged\n";
        assert_eq!(reason(wrong), "A senha atual não confere.");
        let ask = "Current password: New password: Retype new password: ";
        let end = "\nNew password: Password change has been aborted.\npasswd: Authentication token manipulation error\n";
        assert_eq!(reason(&format!("{ask}You must choose a longer password.{end}")), "Escolha uma senha mais comprida.");
        assert_eq!(reason(&format!("{ask}The password has not been changed.{end}")), "A senha nova é igual à atual.");
        assert_eq!(reason(&format!("{ask}Bad: new password is too simple{end}")), "Escolha uma senha mais difícil de adivinhar.");
        assert_eq!(reason(&format!("{ask}?{end}")), "O sistema não aceitou a senha nova.");
    }
}
