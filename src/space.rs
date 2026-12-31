//! Espaço em disco: tamanhos escritos para gente, discos montados, soma de pastas e o que dá para limpar.
//!
//! As somas leem muitos arquivos: só rodam com a página aberta e param quando ela sai da tela.

use crate::i18n::tr;
use gtk::glib;
use std::collections::HashSet;
use std::ffi::CString;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use wind_ui::pieces::size;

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

/// Como `size`, mas "5 GB" para os tamanhos redondos que o sistema oferece, que ele conta em potências de dois.
pub fn round(bytes: u64) -> String {
    if bytes > 0 && bytes.is_multiple_of(1 << 30) { format!("{} GB", bytes >> 30) } else { size(bytes) }
}

/// O espaço que o Wind OS guarda para continuar abrindo com o disco cheio. Só existe nele.
#[derive(serde::Deserialize, Default, Clone)]
#[serde(default)]
pub struct Reserve {
    /// O que a pessoa escolheu.
    pub bytes: u64,
    /// O que está guardado agora. Zero se o disco encheu e o sistema precisou usar.
    pub guardado: u64,
    pub opcoes: Vec<u64>,
}

impl Reserve {
    pub fn load() -> Option<Self> {
        let r: Self = serde_json::from_str(&std::fs::read_to_string("/var/lib/windos/reserva.json").ok()?).ok()?;
        (!r.opcoes.is_empty()).then_some(r)
    }
}

/// O Wind OS achou o disco cheio ao ligar, e ele ainda está.
pub fn was_full() -> bool {
    Path::new("/run/windos/disco-cheio").exists() && disks().first().is_none_or(|d| d.free < 1 << 30)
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

/// O disco do sistema.
pub fn root() -> Option<Disk> {
    disk(Path::new("/"))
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

/// Identidade observada antes de pedir a confirmação.
#[derive(Clone, Debug)]
pub struct TrashItem {
    path: PathBuf,
    root: (u64, u64),
    entry: (u64, u64),
}

fn identity(m: &std::fs::Metadata) -> (u64, u64) { (m.dev(), m.ino()) }

/// A lixeira pode estar num disco de terceiros. Não siga diretórios simbólicos.
fn own_trash_dir(path: &Path) -> Option<std::fs::Metadata> {
    let m = path.symlink_metadata().ok()?;
    (m.is_dir() && m.uid() == unsafe { libc::getuid() } && path.canonicalize().ok().as_deref() == Some(path)).then_some(m)
}
fn trash_files(root: &Path) -> Option<std::fs::Metadata> {
    own_trash_dir(root)?;
    own_trash_dir(&root.join("files"))
}

fn trashes() -> Vec<PathBuf> {
    let uid = unsafe { libc::getuid() };
    let mut out = vec![glib::user_data_dir().join("Trash")];
    out.extend(disks().into_iter().flat_map(|d| [d.at.join(format!(".Trash-{uid}")), d.at.join(format!(".Trash/{uid}"))]));
    out.retain(|p| trash_files(p).is_some());
    out
}

fn list_trash(root: &Path) -> Vec<(String, TrashItem)> {
    let Some(m) = trash_files(root) else { return Vec::new(); };
    let root_id = identity(&m);
    std::fs::read_dir(root.join("files")).into_iter().flatten().flatten().filter_map(|f| {
        let m = f.metadata().ok()?;
        Some((f.file_name().to_string_lossy().into_owned(), TrashItem { path: f.path(), root: root_id, entry: identity(&m) }))
    }).collect()
}

/// Nome e identidade de cada coisa na lixeira.
pub fn trash() -> Vec<(String, TrashItem)> {
    let mut all: Vec<_> = trashes().iter().flat_map(|t| list_trash(t)).collect();
    all.sort_by(|a, b| (&a.0, &a.1.path).cmp(&(&b.0, &b.1.path)));
    all
}

/// Não atravessa nem montagens bind na árvore que vai ser apagada.
pub fn no_mounts(path: &Path) -> bool {
    std::fs::read_to_string("/proc/self/mountinfo").ok().and_then(|m| crate::development::mounts_within(&m, path)) == Some(false)
}

/// Apaga de vez só o que foi mostrado: o que chegou depois na lixeira fica.
pub fn empty_trash(items: &[TrashItem]) -> Result<(), String> {
    let mut failed = 0;
    for item in items {
        let p = &item.path;
        let Some((dir, name)) = p.parent().zip(p.file_name()) else { continue };
        let Some(root) = dir.parent() else { continue };
        if trash_files(root).is_none_or(|m| identity(&m) != item.root) {
            failed += 1;
            continue;
        }
        let m = match p.symlink_metadata() {
            Ok(m) if identity(&m) == item.entry => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => { failed += 1; continue; }
        };
        if m.is_dir() && !no_mounts(p) {
            failed += 1;
            continue;
        }
        let gone = if m.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
        if gone.is_err() {
            failed += 1;
            continue;
        }
        if own_trash_dir(&root.join("info")).is_some() {
            let mut info = name.to_os_string();
            info.push(".trashinfo");
            let _ = std::fs::remove_file(root.join("info").join(info));
        }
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
            40 22 7:0 / /snap/x rw - squashfs /dev/loop0 ro\n41 22 259:2 /home /srv/copia rw - ext4 /dev/nvme0n1p2 rw\n42 22 8:1 / /media/eu/HD\\040EXTERNO rw - ntfs3 /dev/sda1 rw\n";
        let m = mounts(info);
        assert_eq!(m.iter().map(|x| x.1.to_str().unwrap()).collect::<Vec<_>>(), ["/", "/media/eu/HD EXTERNO"]);
        assert_eq!(Disk { at: m[1].1.clone(), total: 100, free: 25 }.name(), "HD EXTERNO");
        assert_eq!(libraries("\t\"path\"\t\t\"/mnt/jogos\"\n\t\"label\"\t\"\"\n"), [PathBuf::from("/mnt/jogos")]);
    }

    #[test]
    fn refuses_substituted_trash_paths() {
        let dir = std::env::temp_dir().join(format!("wind-lixeira-link-{}", std::process::id()));
        let trash = dir.join("trash");
        let outside = dir.join("outside");
        std::fs::create_dir_all(trash.join("files")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep"), "x").unwrap();
        std::fs::write(trash.join("files/keep"), "x").unwrap();
        let items = list_trash(&trash).into_iter().map(|(_, item)| item).collect::<Vec<_>>();
        std::fs::rename(trash.join("files"), trash.join("old")).unwrap();
        std::os::unix::fs::symlink(&outside, trash.join("files")).unwrap();
        assert!(list_trash(&trash).is_empty());
        assert!(empty_trash(&items).is_err());
        assert!(outside.join("keep").exists());
        std::fs::remove_dir_all(dir).unwrap();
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
        let chosen = list_trash(&dir).into_iter().filter(|(n, _)| n != "fica").map(|(_, item)| item).collect::<Vec<_>>();
        empty_trash(&chosen).unwrap();
        assert!(files.join("fica").exists() && !files.join("pasta").exists() && !info.join("igual.trashinfo").exists());
        stop.store(true, Ordering::Relaxed);
        assert_eq!(Sum::new(&stop).of(&files), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
