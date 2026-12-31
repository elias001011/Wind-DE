//! Mudanças no sistema que precisam da senha de administrador: baixar o programa de uma função opcional,
//! desinstalar um aplicativo, liberar espaço e cuidar dos pontos de restauração.

use crate::i18n::{known, tr};
use gtk::gio;
use std::io::Write;
use std::process::{Command, Stdio};

pub const HELPER: &str = "/usr/lib/wind/wind-sistema";
const LOG: &str = "/var/log/wind-sistema.log";

/// O programa está instalado?
pub fn has(program: &str) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|d| d.join(program).is_file())
}

/// Pede a senha e espera terminar. O erro vazio quer dizer que a pessoa cancelou.
pub async fn run(args: &[&str]) -> Result<(), String> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    gio::spawn_blocking(move || {
        let status = Command::new("pkexec")
            .arg(HELPER)
            .args(args)
            .stdin(Stdio::null())
            .status()
            .map_err(|_| tr("Falta o programa pkexec para pedir a senha.").to_string())?;
        match status.code() {
            Some(0) => Ok(()),
            // 126 é cancelado e 127 é sem autorização (senha errada até o fim, por exemplo).
            Some(126) => Err(String::new()),
            Some(127) => Err(tr("A senha de administrador não foi confirmada.").into()),
            _ => Err(reason(&std::fs::read_to_string(LOG).unwrap_or_default())),
        }
    })
    .await
    .unwrap_or_else(|_| Err(tr("O pedido falhou.").into()))
}

/// O ajudante recebe a nova senha por um pipe, nunca pelos argumentos ou pelo ambiente.
pub async fn run_secret(args: &[&str], secret: crate::secret::Secret) -> Result<(), String> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    gio::spawn_blocking(move || {
        let mut child = Command::new("pkexec")
            .arg("--disable-internal-agent")
            .arg(HELPER)
            .args(args)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|_| tr("Falta o programa pkexec para pedir a senha.").to_string())?;
        let sent = child.stdin.take().is_some_and(|mut pipe|
            pipe.write_all(secret.bytes()).and_then(|_| pipe.write_all(b"\n")).is_ok());
        drop(secret);
        match child.wait().ok().and_then(|s| s.code()) {
            Some(0) if sent => Ok(()),
            Some(126) => Err(String::new()),
            Some(127) => Err(tr("A senha de administrador não foi confirmada.").into()),
            _ => Err(reason(&std::fs::read_to_string(LOG).unwrap_or_default())),
        }
    })
    .await
    .unwrap_or_else(|_| Err(tr("O pedido falhou.").into()))
}

fn reason(log: &str) -> String {
    let line = log.lines().rev().find_map(|l| l.strip_prefix("E: ")).unwrap_or_default();
    if line.to_lowercase().contains("lock") {
        return tr("Outro programa está instalando pacotes. Tente de novo quando ele terminar.").into();
    }
    if line.contains("Unable to locate package") || line.contains("Failed to fetch") {
        return tr("Não consegui baixar. Confira a internet.").into();
    }
    if line.is_empty() { tr("Não deu certo.").into() } else { tf!("Não deu certo: {}.", translated(line)) }
}

/// Um motivo do ajudante. Alguns terminam em ": " e o nome de um pacote.
pub fn translated(line: &str) -> String {
    let line = line.trim_end_matches('.');
    match line.rsplit_once(": ") {
        Some((what, name)) => format!("{}: {name}", known(what)),
        None => known(line).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motivos_em_portugues() {
        assert!(reason("x\nE: Could not get lock /var/lib/dpkg/lock\n").starts_with("Outro programa"));
        assert!(reason("E: Unable to locate package wlsunset").contains("internet"));
        assert_eq!(reason("E: ele faz parte do sistema"), "Não deu certo: ele faz parte do sistema.");
        assert_eq!(reason(""), "Não deu certo.");
    }
}
