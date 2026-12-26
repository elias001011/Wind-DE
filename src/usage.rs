//! O que ocupa o disco, em nomes que qualquer pessoa entende. Quem abre as pastas é o aplicativo de arquivos.

use crate::apps;
use crate::i18n::tr;
use crate::programs::{Installed, Origin};
use crate::space::{self, Sum};
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    System,
    Apps,
    Games,
    Photos,
    Videos,
    Music,
    Documents,
    Downloads,
    Others,
    Trash,
}

impl Kind {
    /// Na ordem da página.
    pub const ALL: [Kind; 10] = [
        Kind::System,
        Kind::Apps,
        Kind::Games,
        Kind::Photos,
        Kind::Videos,
        Kind::Music,
        Kind::Documents,
        Kind::Downloads,
        Kind::Others,
        Kind::Trash,
    ];

    pub fn icon(self) -> &'static str {
        match self {
            Kind::System => "chip",
            Kind::Apps => "app",
            Kind::Games => "gamepad",
            Kind::Photos => "image",
            Kind::Videos => "play",
            Kind::Music => "music",
            Kind::Documents => "file",
            Kind::Downloads => "download",
            Kind::Others => "folder",
            Kind::Trash => "trash",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Kind::System => tr("Sistema"),
            Kind::Apps => tr("Aplicativos"),
            Kind::Games => tr("Jogos"),
            Kind::Photos => tr("Fotos"),
            Kind::Videos => tr("Vídeos"),
            Kind::Music => tr("Músicas"),
            Kind::Documents => tr("Documentos"),
            Kind::Downloads => tr("Downloads"),
            Kind::Others => tr("Outros arquivos seus"),
            Kind::Trash => tr("Lixeira"),
        }
    }

    fn folder(self) -> Option<PathBuf> {
        let dir = glib::user_special_dir(match self {
            Kind::Photos => glib::UserDirectory::Pictures,
            Kind::Videos => glib::UserDirectory::Videos,
            Kind::Music => glib::UserDirectory::Music,
            Kind::Documents => glib::UserDirectory::Documents,
            Kind::Downloads => glib::UserDirectory::Downloads,
            _ => return None,
        })?;
        // Sem a pasta própria, o sistema aponta para a pasta pessoal inteira.
        (dir != glib::home_dir()).then_some(dir)
    }
}

/// Um pedaço de uma categoria.
#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    pub name: String,
    pub bytes: u64,
    /// O que o aplicativo de arquivos abre ao tocar.
    pub open: Option<PathBuf>,
}

fn part(name: impl Into<String>, bytes: u64) -> Part {
    Part { name: name.into(), bytes, open: None }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Use {
    pub bytes: u64,
    /// Do maior para o menor.
    pub parts: Vec<Part>,
}

impl Use {
    fn of(mut parts: Vec<Part>) -> Self {
        parts.retain(|p| p.bytes > 0);
        parts.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        Use { bytes: parts.iter().map(|p| p.bytes).sum(), parts }
    }
}

fn device(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok().map(|m| m.dev())
}

/// O que está dentro de uma pasta, item por item.
fn inside(sum: &mut Sum, dir: &Path, keep: impl Fn(&str) -> bool) -> Option<Vec<Part>> {
    let mut out = Vec::new();
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if keep(&name) {
            out.push(Part { name, bytes: sum.of(&f.path())?, open: Some(f.path()) });
        }
    }
    Some(out)
}

/// Mede tudo, uma categoria por vez, e conta cada uma assim que fica pronta. `None` se a página fechou no meio.
pub fn measure(stop: &AtomicBool, mut tell: impl FnMut(Kind, Use)) -> Option<()> {
    let home = glib::home_dir();
    let root = device("/".as_ref());
    let mut sum = Sum::new(stop);
    // Quanto do disco do sistema já tem dono. O resto é do próprio sistema.
    let owned = Cell::new(0);
    let mut say = |k: Kind, here: u64, u: Use| {
        owned.set(owned.get() + here);
        tell(k, u);
    };
    let here = |at: &Path, bytes: u64| if device(at) == root { bytes } else { 0 };

    let trash = glib::user_data_dir().join("Trash");
    let u = Use::of(inside(&mut sum, &trash.join("files"), |_| true)?);
    say(Kind::Trash, here(&trash, u.bytes), u);
    sum.skip(&[trash, glib::user_data_dir().join("flatpak")]);

    let games = space::games();
    let (mut all, mut near) = (Vec::new(), 0);
    for g in &games {
        // Na Steam os jogos ficam em "common"; o que sobra ao lado são os dados e as traduções deles.
        let common = g.join("common");
        let steam = common.is_dir();
        let mut list = inside(&mut sum, if steam { &common } else { g }, |_| true)?;
        if steam {
            sum.skip(&[common]);
            list.push(Part { open: Some(g.clone()), ..part(tr("Dados da Steam"), sum.of(g)?) });
        }
        near += here(g, list.iter().map(|p| p.bytes).sum());
        all.append(&mut list);
    }
    say(Kind::Games, near, Use::of(all));
    sum.skip(&games);

    let mut folders = Vec::new();
    for k in [Kind::Photos, Kind::Videos, Kind::Music, Kind::Documents, Kind::Downloads] {
        let Some(dir) = k.folder().filter(|d| !folders.contains(d)) else {
            say(k, 0, Use::default());
            continue;
        };
        let u = Use::of(inside(&mut sum, &dir, |_| true)?);
        say(k, here(&dir, u.bytes), u);
        folders.push(dir);
    }
    sum.skip(&folders);
    let u = Use::of(inside(&mut sum, &home, |n| !n.starts_with('.'))?);
    say(Kind::Others, here(&home, u.bytes), u);

    let hidden: u64 = inside(&mut sum, &home, |n| n.starts_with('.'))?.iter().map(|p| p.bytes).sum();
    let installed = Installed::read();
    let (mut parts, packages) = programs(&installed);
    let flat = Sum::new(stop).of("/var/lib/flatpak".as_ref())? + Sum::new(stop).of(&glib::user_data_dir().join("flatpak"))?;
    let known: u64 = parts.iter().map(|p| p.bytes).sum();
    let mine = flat.saturating_sub(known - packages);
    parts.push(part(tr("Peças que os Flatpaks dividem"), mine));
    parts.push(part(tr("Dados que os aplicativos guardam"), hidden));
    let near = packages + here("/var/lib/flatpak".as_ref(), flat) + here(&home, hidden);
    say(Kind::Apps, near, Use::of(parts));

    let mut parts = vec![
        part(tr("Programas e bibliotecas"), installed.apt_total().saturating_sub(packages)),
        part(tr("Pacotes guardados"), space::package_cache().iter().map(|c| c.1).sum()),
        part(tr("Registros"), sum.of("/var/log".as_ref())?),
        part(tr("Memória de troca"), swap()),
    ];
    let known: u64 = parts.iter().map(|p| p.bytes).sum();
    if let Some(d) = space::disks().into_iter().find(|d| d.at == Path::new("/")) {
        // Inclui o que esta conta não pode ler, como as cópias do sistema e as pastas de outras pessoas.
        parts.push(part(tr("Outros, como cópias e outras contas"), (d.total - d.free).saturating_sub(owned.get() + known)));
    }
    tell(Kind::System, Use::of(parts));
    Some(())
}

/// Os aplicativos que aparecem no menu, e quanto deles veio do apt.
fn programs(installed: &Installed) -> (Vec<Part>, u64) {
    let mut seen: BTreeMap<String, (String, u64, bool)> = BTreeMap::new();
    for a in gio::AppInfo::all().into_iter().filter(|a| a.should_show()) {
        let Some(file) = apps::file(&a) else { continue };
        let origin = installed.origin(&file);
        let (key, apt) = match &origin {
            Origin::Apt(p) => (p.clone(), true),
            Origin::Flatpak { id, .. } => (id.clone(), false),
            _ => continue,
        };
        let name = a.display_name().to_string();
        // Um pacote com vários atalhos, como o LibreOffice, conta uma vez, com o nome mais curto.
        let old = seen.entry(key).or_insert_with(|| (name.clone(), installed.bytes(&origin), apt));
        if name.len() < old.0.len() {
            old.0 = name;
        }
    }
    let apt = seen.values().filter(|v| v.2).map(|v| v.1).sum();
    (seen.into_values().map(|(name, bytes, _)| part(name, bytes)).collect(), apt)
}

/// Arquivos de memória de troca. Uma partição própria não ocupa espaço deste disco.
fn swap() -> u64 {
    let text = std::fs::read_to_string("/proc/swaps").unwrap_or_default();
    swap_files(&text)
}

fn swap_files(text: &str) -> u64 {
    let line = |l: &str| {
        let w: Vec<&str> = l.split_whitespace().collect();
        (w.get(1) == Some(&"file")).then(|| w.get(2)?.parse::<u64>().ok()).flatten()
    };
    text.lines().filter_map(line).sum::<u64>() * 1024
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_the_parts_and_forgets_empty_ones() {
        let u = Use::of(vec![part("b", 5), part("a", 5), part("vazio", 0), part("c", 90)]);
        assert_eq!((u.bytes, u.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>()), (100, vec!["c", "a", "b"]));
        let t = "Filename Type Size Used Priority\n/dev/zram0 partition 8000 0 100\n/swap.img file 4000 0 -2\n";
        assert_eq!(swap_files(t), 4_096_000);
    }

    #[test]
    fn counts_each_item_of_a_folder_once() {
        let dir = std::env::temp_dir().join(format!("wind-uso-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("pasta")).unwrap();
        std::fs::write(dir.join("pasta/a"), vec![1; 40_000]).unwrap();
        std::fs::write(dir.join(".oculto"), vec![1; 9_000]).unwrap();
        std::os::unix::fs::symlink("/usr", dir.join("atalho")).unwrap();
        let stop = AtomicBool::new(false);
        let u = Use::of(inside(&mut Sum::new(&stop), &dir, |n| !n.starts_with('.')).unwrap());
        assert_eq!(u.parts[0].name, "pasta");
        assert!((40_000..60_000).contains(&u.bytes), "{}", u.bytes);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
