//! Espaço em disco: tamanhos escritos para gente, discos montados, soma de pastas e o que dá para limpar.
//!
//! As somas leem muitos arquivos: só rodam com a página aberta e param quando ela sai da tela.

use crate::i18n::{portuguese, tr};
use gtk::glib;
use std::collections::HashSet;
use std::ffi::CString;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// Como as lojas e os discos escrevem: 1 GB é um bilhão de bytes. Zero fica vazio.
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    let (v, unit) = match bytes {
        0 => return String::new(),
        ..1_000_000 => ((b / 1e3).max(1.0), "kB"),
        ..1_000_000_000 => (b / 1e6, "MB"),
        ..1_000_000_000_000 => (b / 1e9, "GB"),
        _ => (b / 1e12, "TB"),
    };
    // Uma casa só onde ela diz alguma coisa.
    let small = v < 10.0 && matches!(unit, "GB" | "TB");
    let n = if small { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {unit}", if portuguese() { n.replace('.', ",") } else { n })
}

/// "412.5 MB", como os programas escrevem.
pub fn parse(text: &str) -> u64 {
    let text = text.replace('\u{a0}', " ");
    let mut parts = text.split_whitespace();
    let n: f64 = parts.next().and_then(|n| n.replace(',', ".").parse().ok()).unwrap_or(0.0);
    let k = match parts.next().and_then(|u| u.chars().next()) {
        Some('k' | 'K') => 1e3,
        Some('M') => 1e6,
        Some('G') => 1e9,
        Some('T') => 1e12,
        _ => 1.0,
    };
    (n * k) as u64
}

// Discos.

#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    pub at: PathBuf,
    pub total: u64,
    pub free: u64,
}

impl Disk {
    pub fn name(&self) -> String {
        match self.at.to_str() {
            Some("/") => tr("Sistema").into(),
            Some("/home") => tr("Pasta pessoal").into(),
            _ => self.at.file_name().map_or_else(|| self.at.display().to_string(), |n| n.to_string_lossy().into_owned()),
        }
    }

    pub fn used(&self) -> f64 {
        1.0 - self.free as f64 / self.total.max(1) as f64
    }
}

/// Aparelho e pasta de cada disco de verdade. O mesmo aparelho em duas pastas conta uma vez só.
fn mounts(info: &str) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for l in info.lines() {
        let Some((left, right)) = l.split_once(" - ") else { continue };
        let mut right = right.split(' ');
        let (kind, device) = (right.next().unwrap_or_default(), right.next().unwrap_or_default());
        let Some(at) = left.split(' ').nth(4).map(unescape) else { continue };
        let real = device.starts_with("/dev/") && !device.starts_with("/dev/loop") && kind != "squashfs";
        let part = ["/boot", "/snap", "/var/lib", "/nix"].iter().any(|p| Path::new(&at).starts_with(p));
        if !real || part {
            continue;
        }
        match out.iter_mut().find(|(d, _)| d == device) {
            // Fica a pasta mais curta: a raiz, e não uma parte dela.
            Some((_, old)) if at.len() < old.as_os_str().len() => *old = at.into(),
            Some(_) => {}
            None => out.push((device.into(), at.into())),
        }
    }
    out
}

/// O mountinfo escreve espaço como \040.
fn unescape(s: &str) -> String {
    ["\\040", "\\011", "\\134"].iter().zip([" ", "\t", "\\"]).fold(s.to_string(), |s, (a, b)| s.replace(a, b))
}

pub fn disks() -> Vec<Disk> {
    let info = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let mut all: Vec<Disk> = mounts(&info).into_iter().filter_map(|(_, at)| disk(&at)).collect();
    all.sort_by_key(|d| (d.at != Path::new("/"), d.at.clone()));
    all
}

fn disk(at: &Path) -> Option<Disk> {
    let path = CString::new(at.as_os_str().as_encoded_bytes()).ok()?;
    let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(path.as_ptr(), s.as_mut_ptr()) } != 0 {
        return None;
    }
    let s = unsafe { s.assume_init() };
    let block = s.f_frsize;
    // O espaço reservado para o administrador não conta como livre nem como total.
    let free = s.f_bavail * block;
    let total = (s.f_blocks - s.f_bfree + s.f_bavail) * block;
    (total > 0).then(|| Disk { at: at.into(), total, free })
}

// Somas.

/// Soma pastas sem contar duas vezes o mesmo arquivo.
pub struct Sum<'a> {
    stop: &'a AtomicBool,
    seen: HashSet<(u64, u64)>,
    skip: Vec<PathBuf>,
}

impl<'a> Sum<'a> {
    pub fn new(stop: &'a AtomicBool) -> Self {
        Sum { stop, seen: HashSet::new(), skip: Vec::new() }
    }

    /// Pastas que as próximas somas pulam.
    pub fn skip(&mut self, paths: &[PathBuf]) {
        self.skip.extend(paths.iter().cloned());
    }

    /// Espaço ocupado por uma pasta ou arquivo, sem passar para outro disco. `None` se foi interrompida.
    pub fn of(&mut self, path: &Path) -> Option<u64> {
        let Ok(m) = std::fs::symlink_metadata(path) else { return Some(0) };
        self.walk(path, &m, m.dev())
    }

    fn walk(&mut self, path: &Path, m: &std::fs::Metadata, device: u64) -> Option<u64> {
        if self.stop.load(Ordering::Relaxed) {
            return None;
        }
        if m.dev() != device
            || self.skip.iter().any(|s| s == path)
            || (m.nlink() > 1 && !m.is_dir() && !self.seen.insert((m.dev(), m.ino())))
        {
            return Some(0);
        }
        let mut n = m.blocks() * 512;
        if m.is_dir() {
            for f in std::fs::read_dir(path).into_iter().flatten().flatten() {
                if let Ok(m) = f.metadata() {
                    n += self.walk(&f.path(), &m, device)?;
                }
            }
        }
        Some(n)
    }
}

/// Pastas de jogos instalados: as bibliotecas da Steam e as pastas do Heroic e do Lutris.
pub fn games() -> Vec<PathBuf> {
    let home = glib::home_dir();
    let steam = [
        ".local/share/Steam",
        ".steam/steam",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        ".var/app/com.valvesoftware.Steam/data/Steam",
    ];
    let mut out = Vec::new();
    for root in steam.iter().map(|s| home.join(s)) {
        let list = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
        out.push(root.join("steamapps"));
        out.extend(libraries(&list).into_iter().map(|l| l.join("steamapps")));
    }
    out.push(home.join("Games"));
    let mut real: Vec<PathBuf> = out.into_iter().filter_map(|p| p.canonicalize().ok()).collect();
    real.sort();
    real.dedup();
    real
}

/// Linhas `"path"  "/mnt/jogos/SteamLibrary"`.
fn libraries(vdf: &str) -> Vec<PathBuf> {
    vdf.lines().filter_map(|l| l.trim().strip_prefix("\"path\"")).map(|p| p.trim().trim_matches('"').into()).collect()
}

// Limpeza.

/// Lixeiras da pessoa: a da pasta pessoal e a de cada disco.
fn trashes() -> Vec<PathBuf> {
    let uid = unsafe { libc::getuid() };
    let mut out = vec![glib::user_data_dir().join("Trash")];
    out.extend(disks().into_iter().flat_map(|d| [d.at.join(format!(".Trash-{uid}")), d.at.join(format!(".Trash/{uid}"))]));
    out.retain(|p| p.join("files").is_dir());
    out
}

/// Nome e lugar de cada coisa na lixeira.
pub fn trash() -> Vec<(String, PathBuf)> {
    let list = |t: PathBuf| {
        std::fs::read_dir(t.join("files")).into_iter().flatten().flatten().map(|f| (f.file_name().to_string_lossy().into_owned(), f.path()))
    };
    let mut all: Vec<_> = trashes().into_iter().flat_map(list).collect();
    all.sort();
    all
}

/// Apaga de vez só o que foi mostrado: o que chegou depois na lixeira fica.
pub fn empty_trash(items: &[PathBuf]) -> Result<(), String> {
    let mut failed = 0;
    for p in items {
        let Some((dir, name)) = p.parent().zip(p.file_name()) else { continue };
        let gone = match std::fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() => std::fs::remove_dir_all(p),
            Ok(_) => std::fs::remove_file(p),
            Err(_) => Ok(()),
        };
        if let Err(e) = gone {
            eprintln!("wind-shell: lixeira, {}: {e}", p.display());
            failed += 1;
            continue;
        }
        let mut info = name.to_os_string();
        info.push(".trashinfo");
        let _ = std::fs::remove_file(dir.with_file_name("info").join(info));
    }
    match failed {
        0 => Ok(()),
        1 => Err(tr("1 item da lixeira não pôde ser apagado.").into()),
        n => Err(tf!("{} itens da lixeira não puderam ser apagados.", n)),
    }
}

/// Pacotes do apt que já foram instalados e continuam guardados.
pub fn package_cache() -> Vec<(String, u64)> {
    let dir = std::fs::read_dir("/var/cache/apt/archives").into_iter().flatten().flatten();
    let mut all: Vec<_> = dir
        .filter(|f| f.path().extension().is_some_and(|e| e == "deb"))
        .filter_map(|f| Some((f.file_name().to_string_lossy().split('_').next()?.to_string(), f.metadata().ok()?.len())))
        .collect();
    all.sort();
    all
}

fn run(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stderr(Stdio::null()).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// Pacotes que vieram junto de outros e ninguém mais usa.
pub fn leftovers() -> Vec<String> {
    let text = run("apt-get", &["-s", "-q", "autoremove"]);
    text.lines().filter_map(|l| l.strip_prefix("Remv ")).filter_map(|l| l.split_whitespace().next()).map(str::to_string).collect()
}

/// Peças do Flatpak que nenhum aplicativo usa. Sem confirmação, ele só mostra a lista e não apaga.
pub fn unused_flatpaks() -> Vec<String> {
    refs(&run("flatpak", &["uninstall", "--unused"]))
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

pub fn remove_unused_flatpaks() -> Result<(), String> {
    let out = Command::new("flatpak").args(["uninstall", "--unused", "-y", "--noninteractive"]).stdin(Stdio::null()).output();
    if out.is_ok_and(|o| o.status.success()) { Ok(()) } else { Err(tr("O Flatpak não conseguiu limpar.").into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_sizes() {
        for (b, t) in [
            (0, ""),
            (120, "1 kB"),
            (3_400_000, "3 MB"),
            (2_000_000_000, "2,0 GB"),
            (62_109_253_632, "62 GB"),
            (1_500_000_000_000, "1,5 TB"),
        ] {
            assert_eq!(size(b), t);
        }
        assert_eq!(parse("412.5 MB"), 412_500_000);
        assert_eq!(parse("1,3\u{a0}GB"), 1_300_000_000);
    }

    #[test]
    fn finds_real_disks_once() {
        let info = "22 1 259:2 / / rw - ext4 /dev/nvme0n1p2 rw\n30 22 259:1 / /boot/efi rw - vfat /dev/nvme0n1p1 rw\n31 22 0:5 / /dev rw - devtmpfs udev rw\n\
            40 22 7:0 / /snap/x rw - squashfs /dev/loop0 ro\n41 22 259:2 /home /srv/copia rw - ext4 /dev/nvme0n1p2 rw\n42 22 8:1 / /media/elias/HD\\040EXTERNO rw - ntfs3 /dev/sda1 rw\n";
        let m = mounts(info);
        assert_eq!(m.iter().map(|x| x.1.to_str().unwrap()).collect::<Vec<_>>(), ["/", "/media/elias/HD EXTERNO"]);
        assert_eq!(Disk { at: m[1].1.clone(), total: 100, free: 25 }.name(), "HD EXTERNO");
        assert_eq!(libraries("\t\"path\"\t\t\"/mnt/jogos\"\n\t\"label\"\t\"\"\n"), [PathBuf::from("/mnt/jogos")]);
        assert_eq!(
            refs("\n        ID                 Branch  Op\n 1.     org.gnome.Platform 49      r\nProceed? n\n"),
            ["org.gnome.Platform 49"]
        );
    }

    #[test]
    fn sums_and_empties_a_trash() {
        let dir = std::env::temp_dir().join(format!("wind-lixeira-{}", std::process::id()));
        let (files, info) = (dir.join("files"), dir.join("info"));
        std::fs::create_dir_all(files.join("pasta")).unwrap();
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(files.join("pasta/a"), vec![1; 50_000]).unwrap();
        std::fs::hard_link(files.join("pasta/a"), files.join("igual")).unwrap();
        std::fs::write(files.join("fica"), "x").unwrap();
        std::fs::write(info.join("igual.trashinfo"), "x").unwrap();
        let stop = AtomicBool::new(false);
        let n = Sum::new(&stop).of(&files).unwrap();
        assert!((49_000..90_000).contains(&n), "{n}");
        empty_trash(&[files.join("pasta"), files.join("igual")]).unwrap();
        assert!(files.join("fica").exists() && !files.join("pasta").exists() && !info.join("igual.trashinfo").exists());
        stop.store(true, Ordering::Relaxed);
        assert_eq!(Sum::new(&stop).of(&files), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
