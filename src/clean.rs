//! Limpar o sistema: acha o que sobra, mostra e só então apaga. Arquivos da pessoa nunca entram aqui.

use crate::i18n::tr;
use crate::programs::Installed;
use crate::{space, system};
use gtk::{gio, glib};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Cache,
    Leftovers,
    Logs,
    Flatpak,
    OwnFlatpak,
    Thumbnails,
}

impl What {
    /// A palavra que o ajudante de administrador entende. Sem ela, a limpeza é na pasta da pessoa.
    fn word(self) -> Option<&'static str> {
        Some(match self {
            What::Cache => "cache",
            What::Leftovers => "sobras",
            What::Logs => "registros",
            What::Flatpak => "flatpak",
            What::OwnFlatpak | What::Thumbnails => return None,
        })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    pub what: What,
    pub title: &'static str,
    pub detail: String,
    /// Zero quando não dá para saber.
    pub bytes: u64,
    pub list: Vec<String>,
}

/// O que dá para limpar agora. Leva um ou dois segundos.
pub fn find() -> Vec<Found> {
    let mut out = Vec::new();
    let mut add = |what, title, detail: &str, bytes, list: Vec<String>| {
        if !list.is_empty() {
            out.push(Found { what, title, detail: detail.into(), bytes, list });
        }
    };
    let cache = space::package_cache();
    let bytes = cache.iter().map(|c| c.1).sum();
    let names = cache.into_iter().map(|c| c.0).collect();
    add(What::Cache, tr("Pacotes guardados"), tr("Já foram instalados. O sistema baixa de novo se precisar."), bytes, names);
    let left = leftovers();
    let bytes = if left.is_empty() { 0 } else { Installed::read().apt_sum(&left) };
    add(What::Leftovers, tr("Pacotes sem uso"), tr("Vieram com programas que já saíram ou mudaram."), bytes, left);
    let logs = old_logs("/var/log".as_ref(), SystemTime::now());
    let bytes = logs.iter().map(|l| l.1).sum();
    let names = logs.into_iter().map(|l| l.0.to_string_lossy().into_owned()).collect();
    add(What::Logs, tr("Registros antigos"), tr("O que o sistema anotou há mais de duas semanas."), bytes, names);
    let (all, own) = (unused_flatpaks("--system"), unused_flatpaks("--user"));
    add(What::Flatpak, tr("Peças do Flatpak sem uso"), tr("Nenhum aplicativo instalado depende delas."), 0, all);
    add(What::OwnFlatpak, tr("Peças do Flatpak sem uso, suas"), tr("Nenhum aplicativo instalado depende delas."), 0, own);
    let small = thumbnails();
    let (n, bytes) = weigh(&small);
    let names = if n > 0 { vec![if n == 1 { tr("1 miniatura").into() } else { tf!("{} miniaturas", n) }] } else { Vec::new() };
    add(What::Thumbnails, tr("Miniaturas"), tr("Imagens pequenas das suas fotos. São refeitas quando você abre a pasta."), bytes, names);
    out
}

/// Pacotes que vieram junto de outros e ninguém mais usa.
fn leftovers() -> Vec<String> {
    let text = run("apt-get", &["-s", "-q", "autoremove"]);
    text.lines().filter_map(|l| l.strip_prefix("Remv ")).filter_map(|l| l.split_whitespace().next()).map(str::to_string).collect()
}

fn run(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stderr(Stdio::null()).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

const OLD: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// Registros encerrados há mais de duas semanas. É a mesma regra do ajudante, que faz a conta de novo.
fn old_logs(dir: &Path, now: SystemTime) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = f.metadata() else { continue };
        let old = m.modified().is_ok_and(|t| now.duration_since(t).is_ok_and(|d| d > OLD));
        if m.is_dir() {
            out.extend(old_logs(&f.path(), now));
        } else if m.is_file() && old && closed(&f.file_name().to_string_lossy()) {
            out.push((f.path(), m.blocks() * 512));
        }
    }
    out.sort();
    out
}

/// "syslog.2.gz", "dpkg.log.1", "Xorg.0.log.old" e os arquivos que o journal já fechou, com "@" no nome.
fn closed(name: &str) -> bool {
    name.ends_with(".gz")
        || name.ends_with(".xz")
        || name.ends_with(".old")
        || (name.ends_with(".journal") && name.contains('@'))
        || name.rsplit_once('.').is_some_and(|(_, n)| (1..=2).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Peças do Flatpak que nenhum aplicativo usa. Sem confirmação, ele só mostra a lista e não apaga.
fn unused_flatpaks(place: &str) -> Vec<String> {
    refs(&run("flatpak", &["uninstall", place, "--unused"]))
}

/// Linhas "1. [-] org.gnome.Platform  49  r".
fn refs(text: &str) -> Vec<String> {
    let line = |l: &str| {
        let mut w = l.split_whitespace();
        w.next()?.strip_suffix('.')?.parse::<u32>().ok()?;
        let name = w.find(|x| x.contains('.') && x.starts_with(|c: char| c.is_ascii_alphabetic()))?;
        Some(format!("{name} {}", w.next().unwrap_or_default()).trim().to_string())
    };
    text.lines().filter_map(line).collect()
}

fn thumbnails() -> PathBuf {
    glib::user_cache_dir().join("thumbnails")
}

/// Quantos arquivos e quantos bytes. Um atalho no lugar da pasta não conta.
fn weigh(dir: &Path) -> (usize, u64) {
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return (0, 0);
    }
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    all.fold((0, 0), |(n, b), f| match f.metadata() {
        Ok(m) if m.is_dir() => {
            let (k, c) = weigh(&f.path());
            (n + k, b + c)
        }
        Ok(m) if m.is_file() => (n + 1, b + m.blocks() * 512),
        _ => (n, b),
    })
}

/// Limpa o que foi escolhido. A senha é pedida uma vez só. O erro vazio quer dizer que a pessoa cancelou.
pub async fn go(all: &[What]) -> Result<(), String> {
    let words: Vec<&str> = std::iter::once("limpar").chain(all.iter().filter_map(|w| w.word())).collect();
    if words.len() > 1 {
        system::run(&words).await?;
    }
    let (flat, small) = (all.contains(&What::OwnFlatpak), all.contains(&What::Thumbnails));
    let done = gio::spawn_blocking(move || {
        if small && weigh(&thumbnails()).0 > 0 {
            // Não segue atalhos: o que estiver fora daqui fica.
            let path = thumbnails();
            if path.canonicalize().ok().as_deref() != Some(&path) || !space::no_mounts(&path) {
                return Err(tr("Não consegui conferir os pontos de montagem.").into());
            }
            std::fs::remove_dir_all(path).map_err(|e| e.to_string())?;
        }
        if flat {
            let out =
                Command::new("flatpak").args(["uninstall", "--user", "--unused", "-y", "--noninteractive"]).stdin(Stdio::null()).output();
            if !out.is_ok_and(|o| o.status.success()) {
                return Err(tr("O Flatpak não conseguiu limpar.").to_string());
            }
        }
        Ok(())
    });
    done.await.unwrap_or_else(|_| Err(tr("Não deu certo.").into()))
}

// Limpar sozinho.

const TIMER: &str = "/usr/lib/systemd/system/wind-limpeza.timer";
const ON: &str = "/etc/systemd/system/timers.target.wants/wind-limpeza.timer";
const LAST: &str = "/var/lib/wind/limpeza";

/// O que muda quando a escolha não é a de todo mês.
const TEN_DAYS: &str = "/etc/systemd/system/wind-limpeza.timer.d/dez-dias.conf";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Every {
    Never,
    TenDays,
    Month,
}

impl Every {
    pub const ALL: [Every; 3] = [Every::Never, Every::TenDays, Every::Month];

    /// A palavra que o ajudante entende. Ele tem as datas escritas nele: daqui não vai nenhuma.
    fn word(self) -> &'static str {
        match self {
            Every::Never => "nao",
            Every::TenDays => "dez",
            Every::Month => "mes",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Every::Never => tr("Não"),
            Every::TenDays => tr("A cada 10 dias"),
            Every::Month => tr("Uma vez por mês"),
        }
    }
}

/// De quanto em quanto tempo. `None` onde não dá para agendar.
pub fn automatic() -> Option<Every> {
    if !Path::new("/run/systemd/system").is_dir() || !Path::new(TIMER).exists() {
        return None;
    }
    Some(match (Path::new(ON).symlink_metadata().is_ok(), Path::new(TEN_DAYS).exists()) {
        (false, _) => Every::Never,
        (true, true) => Every::TenDays,
        (true, false) => Every::Month,
    })
}

pub async fn set_automatic(every: Every) -> Result<(), String> {
    system::run(&["limpar", "sozinho", every.word()]).await
}

/// Quando foi a última automática e quanto ela liberou.
pub fn last() -> Option<(i64, u64)> {
    read_last(&std::fs::read_to_string(LAST).ok()?)
}

fn read_last(text: &str) -> Option<(i64, u64)> {
    let (at, bytes) = text.trim().split_once(' ')?;
    Some((at.parse().ok()?, bytes.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_closed_log() {
        for n in ["syslog.2.gz", "dpkg.log.1", "Xorg.0.log.old", "system@0006-00.journal", "alternatives.log.12"] {
            assert!(closed(n), "{n}");
        }
        for n in ["syslog", "system.journal", "Xorg.0.log", "wtmp", "x.2026", "@.txt"] {
            assert!(!closed(n), "{n}");
        }
        assert_eq!(read_last("1798251504 2048\n"), Some((1798251504, 2048)));
        assert_eq!(read_last("lixo"), None);
    }

    #[test]
    fn only_old_logs_and_never_through_links() {
        let dir = std::env::temp_dir().join(format!("wind-registros-{}", std::process::id()));
        let fora = dir.with_extension("fora");
        std::fs::create_dir_all(dir.join("apt")).unwrap();
        std::fs::create_dir_all(&fora).unwrap();
        std::fs::write(dir.join("apt/term.log.1.gz"), "x").unwrap();
        std::fs::write(dir.join("vivo.log"), "x").unwrap();
        std::fs::write(fora.join("meu.gz"), "x").unwrap();
        std::os::unix::fs::symlink(&fora, dir.join("atalho")).unwrap();
        let later = SystemTime::now() + OLD + Duration::from_secs(60);
        assert_eq!(old_logs(&dir, SystemTime::now()), Vec::new());
        assert_eq!(old_logs(&dir, later).iter().map(|l| l.0.clone()).collect::<Vec<_>>(), [dir.join("apt/term.log.1.gz")]);
        assert_eq!(weigh(&dir.join("atalho")), (0, 0));
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&fora).unwrap();
    }

    #[test]
    fn reads_the_flatpak_list() {
        assert_eq!(
            refs("\n        ID                 Branch  Op\n 1.     org.gnome.Platform 49      r\nProceed? n\n"),
            ["org.gnome.Platform 49"]
        );
    }
}
