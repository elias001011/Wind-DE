//! Relato de erro: junta em um arquivo de texto o que ajuda a entender um problema.
//! Só roda quando a pessoa pede, e nada é enviado a lugar nenhum.

use crate::config;
use gtk::glib;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Linhas mais novas guardadas de cada registro.
const LINES: usize = 150;

/// Grava o relato e devolve onde ele ficou. `facts` já vem pronto da página Sobre.
pub fn write(facts: &str) -> std::io::Result<PathBuf> {
    let now = glib::DateTime::now_local().and_then(|d| d.format("%Y-%m-%d-%H%M")).map(|d| d.to_string()).unwrap_or_default();
    let dir = glib::user_special_dir(glib::UserDirectory::Documents).filter(|d| d.is_dir()).unwrap_or_else(glib::home_dir);
    let file = dir.join(format!("wind-relato-{now}-{}.txt", glib::uuid_string_random()));
    let mut text = facts.to_string();
    let mut part = |title: &str, body: String| {
        text += &format!("\n== {title} ==\n{}\n", if body.trim().is_empty() { "(nada)" } else { body.trim_end() });
    };
    part("Versões", versions());
    part("Preferências", preferences(&std::fs::read_to_string(config::path()).unwrap_or_default()));
    part("Avisos desta sessão", ours(&journal(&["-b"])));
    part("Avisos da vez anterior", ours(&journal(&["-b", "-1"])));
    part("Quedas", output("coredumpctl", &["--no-pager", "-q", "list", "labwc", "wind-shell"]));
    part("Placa de vídeo e quedas, segundo o kernel", kernel(&output("journalctl", &["-k", "-b", "--no-pager", "-q", "-o", "cat"])));
    write_private(&file, &private(&text))?;
    Ok(file)
}

// Relatos podem trazer detalhes do sistema. Um arquivo novo, só para a pessoa, sem seguir
// um link nem sobrescrever outro relato feito no mesmo minuto.
fn write_private(path: &Path, content: &str) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(content.as_bytes())
}

fn output(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).env("LC_ALL", "C.UTF-8").output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// A sessão da Wind escreve no diário do sistema com o nome "wind".
fn journal(which: &[&str]) -> String {
    let args = [&["--user", "-t", "wind", "--no-pager", "-q", "-o", "short", "--no-hostname", "-n", "4000"], which].concat();
    let own = output("journalctl", &args);
    if own.is_empty() {
        // Sem o diário da pessoa, as mesmas linhas ficam no do sistema.
        output("journalctl", &args[1..])
    } else {
        own
    }
}

fn versions() -> String {
    let names = ["labwc", "libgtk-4-1", "xwayland", "xdg-desktop-portal-wlr", "xdg-desktop-portal-gtk", "pipewire", "wireplumber"];
    output("dpkg-query", &[&["-W", "-f", "${Package} ${Version}\n"], names.as_slice()].concat())
}

/// As preferências ajudam a repetir o problema. Ficam de fora a cidade do clima, os monitores, que têm número de série,
/// e os atalhos que a pessoa criou, que podem ter um comando com algo dela.
fn preferences(conf: &str) -> String {
    let mut group = "";
    let mut show = false;
    let keep = conf.lines().filter(|l| {
        if let Some(g) = l.strip_prefix('[').and_then(|g| g.strip_suffix(']')) {
            group = g;
            show = !["clima", "monitor", "inicio", crate::keys::OWN, crate::games::GROUP].iter().any(|prefix| g.starts_with(prefix));
            return show;
        }
        let key = l.split_once('=').map(|(k, _)| k.trim()).unwrap_or_default();
        show && !key.is_empty()
            && !matches!(
                (group, key),
                ("fundo", "imagem" | "bloqueio") | ("captura", "pasta") | ("busca", "web") | ("dock", "fixados") | ("menu", "favoritos")
            )
    });
    keep.collect::<Vec<_>>().join("\n")
}

/// Só o que a Wind e o labwc disseram: os aplicativos abertos escrevem no mesmo lugar, e isso não é da nossa conta.
fn ours(log: &str) -> String {
    let mut after_panic = false;
    let keep = |l: &&str| {
        let text = l.split_once("]: ").map_or(*l, |(_, t)| t);
        let labwc = text.contains(" [ERROR] [") || text.contains(" [INFO] [");
        let panic = text.starts_with("thread '") && text.contains("panicked");
        let keep = labwc || panic || after_panic || text.starts_with("wind-shell") || text.starts_with("(wind-shell:");
        after_panic = panic;
        keep
    };
    last(log.lines().filter(keep).collect())
}

fn kernel(log: &str) -> String {
    let wanted = |l: &&str| ["amdgpu", "i915", "nouveau", "[drm", "segfault", "traps:", "Out of memory"].iter().any(|w| l.contains(w));
    last(log.lines().filter(wanted).collect())
}

fn last(lines: Vec<&str>) -> String {
    lines[lines.len().saturating_sub(LINES)..].join("\n")
}

/// Tira o nome da pessoa e o do computador.
fn private(text: &str) -> String {
    let home = glib::home_dir().to_string_lossy().into_owned();
    let user = glib::user_name().to_string_lossy().into_owned();
    let host = glib::host_name().to_string();
    let mut text = if home.len() > 1 { text.replace(&home, "~") } else { text.to_string() };
    for (name, new) in [(host, "computador"), (user, "usuario")] {
        if name.len() > 2 && !["root", "wind", "debian", "localhost"].contains(&name.as_str()) {
            text = replace_word(&text, &name, new);
        }
    }
    text
}

/// Troca a palavra inteira, para um nome curto não estragar o resto.
fn replace_word(text: &str, word: &str, new: &str) -> String {
    let letter = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(word) {
        let (before, after) = (&rest[..at], &rest[at + word.len()..]);
        let whole = !letter(before.chars().next_back().or_else(|| out.chars().next_back())) && !letter(after.chars().next());
        out += before;
        out += if whole { new } else { word };
        rest = after;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_lines() {
        let log = "Dec 25 pc wind[9]: wind-shell: não consegui abrir X\n\
            Dec 25 pc wind[9]: steam: conversa privada\n\
            Dec 25 pc wind[9]: 00:00:01.120 [ERROR] [../src/server.c:80] ops\n\
            Dec 25 pc wind[9]: thread 'main' panicked at src/a.rs:1:2:\n\
            Dec 25 pc wind[9]: chegou aqui\n\
            Dec 25 pc wind[9]: outro aplicativo\n";
        let out = ours(log);
        assert_eq!(out.lines().count(), 4, "{out}");
        assert!(!out.contains("privada") && !out.contains("outro"));
    }

    #[test]
    fn report_is_private_and_never_overwrites() {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!("wind-report-{}", glib::uuid_string_random()));
        write_private(&p, "first").unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(write_private(&p, "second").is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "first");
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn nothing_personal() {
        let conf = "[dock]\ntamanho=48\n[clima]\ncidade=Lisboa\nlatitude=1\n[monitor Dell 123]\nmodo=1\n[atalho 1]\ncomando=x senha\n[atalhos]\ndock=W-j\n[tela]\nx=1\n";
        assert_eq!(preferences(conf), "[dock]\ntamanho=48\n[atalhos]\ndock=W-j\n[tela]\nx=1");
        assert_eq!(replace_word("ana banana ana_x (ana) ana", "ana", "u"), "u banana ana_x (u) u");
    }
}
