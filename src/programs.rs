//! Aplicativos instalados: de onde veio cada um, quanto ocupa e como desinstalar.

use crate::i18n::tr;
use crate::{space, system};
use gtk::glib;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;

#[derive(Clone, PartialEq, Debug)]
pub enum Origin {
    /// Pacote do sistema.
    Apt(String),
    Flatpak {
        id: String,
        user: bool,
    },
    /// Programa baixado que a pessoa pôs no menu: um AppImage ou uma pasta.
    Local(Local),
    /// Atalho criado por outro aplicativo (jogo da Steam, por exemplo) ou pela própria pessoa.
    Shortcut,
    /// Faz parte da Wind ou não dá para saber de quem é.
    Fixed,
}

/// Quem põe um programa baixado no menu escreve estas chaves no atalho dele.
#[derive(Clone, PartialEq, Debug)]
pub struct Local {
    /// `X-Wind-Caminho`: o arquivo ou a pasta do programa.
    pub path: PathBuf,
    /// `X-Wind-Dados`: pastas que são só dele.
    pub data: Vec<PathBuf>,
    /// `X-Wind-Remover`: o comando que tira o programa sem perguntar. Com `--dados`, tira as pastas também.
    pub remove: Option<String>,
}

/// O que se sabe só de olhar o atalho, sem perguntar a ninguém. Serve para montar o menu na hora.
pub fn local(file: &Path) -> Option<Local> {
    // Só vale o que está na pasta da própria pessoa.
    if !file.starts_with(glib::user_data_dir().join("applications")) {
        return None;
    }
    let keys = glib::KeyFile::new();
    keys.load_from_file(file, glib::KeyFileFlags::NONE).ok()?;
    let get = |k: &str| keys.string("Desktop Entry", k).ok().map(|v| v.to_string()).filter(|v| !v.is_empty());
    let whole = |p: &str| Some(PathBuf::from(p)).filter(|p| p.is_absolute());
    Some(Local {
        path: get("X-Wind-Caminho").and_then(|p| whole(&p))?,
        data: get("X-Wind-Dados").unwrap_or_default().split(';').filter_map(whole).collect(),
        remove: get("X-Wind-Remover"),
    })
}

/// Vale oferecer "Desinstalar" no menu dele? A conta de verdade vem depois.
pub fn may_go(file: &Path) -> bool {
    if local(file).is_some_and(|l| l.remove.is_some()) || file.to_string_lossy().contains("/flatpak/exports/share/applications/") {
        return true;
    }
    let own = file.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("io.github.elias001011.wind"));
    file.starts_with("/usr/share/applications") && !own
}

/// Tudo que se descobre de uma vez: perguntar por aplicativo seria lento.
#[derive(Default, Clone)]
pub struct Installed {
    /// Arquivo .desktop e o pacote dono dele.
    owners: HashMap<String, String>,
    apt: HashMap<String, u64>,
    flatpak: HashMap<String, u64>,
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// "pacote:arch, outro: /caminho" por linha.
fn owners(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter(|l| !l.starts_with("diversion "))
        .filter_map(|l| l.split_once(": "))
        .map(|(p, path)| (path.to_string(), p.split(',').next().unwrap_or_default().split(':').next().unwrap_or_default().to_string()))
        .collect()
}

/// Linhas "nome<TAB>valor", com o tamanho em KiB (dpkg).
fn kib(text: &str) -> HashMap<String, u64> {
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .filter_map(|(n, k)| Some((n.to_string(), k.trim().parse::<u64>().ok()? * 1024)))
        .collect()
}

/// Linhas "id<TAB>412,5 MB".
fn flatpak_sizes(text: &str) -> HashMap<String, u64> {
    text.lines().filter_map(|l| l.split_once('\t')).map(|(id, s)| (id.to_string(), space::parse(s))).collect()
}

impl Installed {
    /// Demora uma fração de segundo: chame fora da linha principal.
    pub fn read() -> Self {
        std::thread::scope(|s| {
            let own = s.spawn(|| output("dpkg-query", &["-S", "/usr/share/applications/*.desktop"]).map(|t| owners(&t)));
            let apt = s.spawn(|| output("dpkg-query", &["-W", "-f", "${Package}\\t${Installed-Size}\\n"]).map(|t| kib(&t)));
            let flat = s.spawn(|| output("flatpak", &["list", "--app", "--columns=application,size"]).map(|t| flatpak_sizes(&t)));
            Installed {
                owners: own.join().ok().flatten().unwrap_or_default(),
                apt: apt.join().ok().flatten().unwrap_or_default(),
                flatpak: flat.join().ok().flatten().unwrap_or_default(),
            }
        })
    }

    pub fn origin(&self, file: &Path) -> Origin {
        let path = file.to_string_lossy();
        if let Some((base, name)) = path.split_once("/flatpak/exports/share/applications/") {
            // Alguns aplicativos trazem mais de um atalho: "org.x.App.Editor.desktop".
            let stem = name.trim_end_matches(".desktop");
            let id = self.flatpak.keys().filter(|k| stem == *k || stem.starts_with(&format!("{k}."))).max_by_key(|k| k.len());
            return match id {
                Some(id) => Origin::Flatpak { id: id.clone(), user: base == glib::user_data_dir().to_string_lossy() },
                None => Origin::Fixed,
            };
        }
        let mut path = path.into_owned();
        if file.starts_with(glib::user_data_dir()) {
            if let Some(l) = local(file) {
                return Origin::Local(l);
            }
            // Uma cópia mudada pela pessoa continua sendo do pacote.
            path = format!("/usr/share/applications/{}", file.file_name().unwrap_or_default().to_string_lossy());
            if !self.owners.contains_key(&path) {
                return Origin::Shortcut;
            }
        }
        match self.owners.get(&path) {
            Some(p) if p == "wind" => Origin::Fixed,
            Some(p) => Origin::Apt(p.clone()),
            None => Origin::Fixed,
        }
    }

    /// Tudo que veio pelo apt, em bytes.
    pub fn apt_total(&self) -> u64 {
        self.apt.values().sum()
    }

    pub fn apt_sum(&self, packages: &[String]) -> u64 {
        packages.iter().filter_map(|p| self.apt.get(p.split(':').next()?)).sum()
    }

    pub fn bytes(&self, o: &Origin) -> u64 {
        match o {
            Origin::Apt(p) => self.apt.get(p).copied().unwrap_or(0),
            Origin::Flatpak { id, .. } => self.flatpak.get(id).copied().unwrap_or(0),
            Origin::Local(l) => weigh(&l.path),
            _ => 0,
        }
    }
}

fn weigh(p: &Path) -> u64 {
    space::Sum::new(&AtomicBool::new(false)).of(p).unwrap_or(0)
}

/// O que sai do computador ao desinstalar.
#[derive(PartialEq, Debug, Default)]
pub struct Plan {
    /// Dependem dele e saem de qualquer jeito.
    pub others: Vec<String>,
    /// O programa e os que dependem dele.
    pub bytes: u64,
    /// Só ele usava.
    pub spare: Vec<String>,
    pub spare_bytes: u64,
    /// Pastas da pessoa que com certeza são só dele.
    pub folders: Vec<(PathBuf, u64)>,
    /// Parecem dele, mas não dá para ter certeza. Não são apagadas.
    pub unsure: Vec<PathBuf>,
}

/// O que a pessoa marcou.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Extra {
    pub spare: bool,
    pub settings: bool,
}

/// Faz a conta sem mudar nada. O erro diz por que não dá. `file` é o atalho dele.
pub fn plan(installed: &Installed, o: &Origin, file: &Path) -> Result<Plan, String> {
    let bytes = installed.bytes(o);
    match o {
        Origin::Flatpak { id, .. } => {
            let runtime = lone_runtime(id);
            let data = glib::home_dir().join(".var/app").join(id);
            Ok(Plan {
                bytes,
                spare: runtime.iter().map(|r| r.0.clone()).collect(),
                spare_bytes: runtime.map_or(0, |r| r.1),
                folders: data.is_dir().then(|| (data.clone(), weigh(&data))).into_iter().collect(),
                ..Plan::default()
            })
        }
        Origin::Apt(p) => {
            let out = Command::new(system::HELPER).args(["calcular", p]).stdin(Stdio::null()).stderr(Stdio::null()).output();
            let out = out.map_err(|_| tr("O sistema está ocupado instalando algo ou precisa de reparo. Tente de novo mais tarde.").to_string())?;
            let text = String::from_utf8_lossy(&out.stdout);
            if !out.status.success() && !text.lines().any(|l| l.starts_with("E: ")) {
                return Err(tr("O sistema está ocupado instalando algo ou precisa de reparo. Tente de novo mais tarde.").into());
            }
            let mut plan = removal(&text, p, &installed.apt)?;
            let stem = file.file_stem().unwrap_or_default().to_string_lossy();
            (plan.folders, plan.unsure) = installed.folders(p, &stem);
            Ok(plan)
        }
        Origin::Local(l) if l.remove.is_some() => {
            let folders = l.data.iter().filter(|d| safe(d)).map(|d| (d.clone(), weigh(d))).collect();
            Ok(Plan { bytes, folders, ..Plan::default() })
        }
        _ => Err(tr("Este não pode ser desinstalado por aqui.").into()),
    }
}

/// Entende o que `wind-sistema calcular` respondeu.
fn removal(text: &str, package: &str, sizes: &HashMap<String, u64>) -> Result<Plan, String> {
    if let Some(why) = text.lines().find_map(|l| l.strip_prefix("E: ")) {
        return Err(if why == "o apt não conseguiu calcular" {
            tr("O sistema está ocupado instalando algo ou precisa de reparo. Tente de novo mais tarde.").into()
        } else {
            tf!("Não dá para desinstalar: {}.", system::translated(why))
        });
    }
    let list = |kind: &str| -> Vec<String> { text.lines().filter_map(|l| l.strip_prefix(kind)).map(str::to_string).collect() };
    let sum = |all: &[String]| -> u64 { all.iter().filter_map(|p| sizes.get(p.split(':').next()?)).sum() };
    let (others, spare) = (list("junto "), list("sobra "));
    Ok(Plan { bytes: sum(&others) + sum(&[package.into()]), spare_bytes: sum(&spare), others, spare, ..Plan::default() })
}

/// A base que só este Flatpak usa, e o tamanho dela.
fn lone_runtime(id: &str) -> Option<(String, u64)> {
    let apps = output("flatpak", &["list", "--app", "--columns=application,runtime"])?;
    let all = output("flatpak", &["list", "--runtime", "--columns=ref,size"])?;
    lone(&apps, &all, id)
}

fn runtime_used(apps: &str, runtime: &str) -> bool {
    let bare = |s: &str| s.strip_prefix("runtime/").unwrap_or(s).to_string();
    apps.lines().any(|l| bare(l.trim()) == bare(runtime))
}

fn lone(apps: &str, runtimes: &str, id: &str) -> Option<(String, u64)> {
    let used: Vec<(&str, &str)> = apps.lines().filter_map(|l| l.split_once('\t')).map(|(a, r)| (a.trim(), r.trim())).collect();
    let mine = used.iter().find(|(a, _)| *a == id)?.1;
    if used.iter().any(|(a, r)| *a != id && *r == mine) {
        return None;
    }
    let (name, size) = runtimes.lines().filter_map(|l| l.split_once('\t')).find(|(r, _)| r.trim() == mine)?;
    Some((name.trim().into(), space::parse(size)))
}

/// Pastas que não são de um programa só, mesmo que algum tenha o nome delas.
const SHARED: [&str; 20] = [
    "applications",
    "autostart",
    "backgrounds",
    "dconf",
    "flatpak",
    "fontconfig",
    "fonts",
    "gtk-3.0",
    "gtk-4.0",
    "icons",
    "keyrings",
    "labwc",
    "mime",
    "pulse",
    "sounds",
    "systemd",
    "themes",
    "thumbnails",
    "trash",
    "wind",
];

/// Onde os programas guardam as coisas da pessoa.
fn bases() -> [PathBuf; 3] {
    [glib::user_config_dir(), glib::user_data_dir(), glib::user_cache_dir()]
}

/// É uma pasta de verdade, dentro da pasta pessoal, e não uma das que todos usam?
fn safe(dir: &Path) -> bool {
    let name = dir.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let home = glib::home_dir();
    let clean = dir.components().all(|c| matches!(c, std::path::Component::RootDir | std::path::Component::Normal(_)));
    let bases = bases();
    clean
        && dir != home
        && dir.starts_with(&home)
        && !bases.iter().any(|b| b.starts_with(dir))
        && !SHARED.contains(&name.as_str())
        && dir.symlink_metadata().is_ok_and(|m| m.is_dir())
        && bases.iter().any(|base| safe_child(dir, base, &home))
}

// Nunca apaga a pasta pessoal, uma base inteira, nem segue uma base redirecionada por link.
fn safe_child(dir: &Path, base: &Path, home: &Path) -> bool {
    if base == home || !base.starts_with(home) || dir.parent() != Some(base) {
        return false;
    }
    let (Ok(home), Ok(real_base), Ok(real_dir)) = (home.canonicalize(), base.canonicalize(), dir.canonicalize()) else { return false };
    real_base != home && real_base.starts_with(&home) && real_dir.parent() == Some(real_base.as_path()) && real_base == base
}

impl Installed {
    /// As pastas com exatamente o nome do pacote ou do atalho são dele. As parecidas ficam, e a janela diz quais são.
    fn folders(&self, package: &str, stem: &str) -> (Vec<(PathBuf, u64)>, Vec<PathBuf>) {
        let here = bases().into_iter().flat_map(|b| std::fs::read_dir(b).into_iter().flatten().flatten()).map(|e| e.path());
        let (sure, unsure) = self.sort_folders(here.filter(|p| safe(p)).collect(), package, stem);
        (sure.into_iter().map(|p| (p.clone(), weigh(&p))).collect(), unsure)
    }

    fn sort_folders(&self, all: Vec<PathBuf>, package: &str, stem: &str) -> (Vec<PathBuf>, Vec<PathBuf>) {
        // Outro pacote com um atalho de mesmo nome também usaria a pasta.
        let stem_of = |f: &String| Path::new(f).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let taken = |n: &str| {
            self.owners.iter().any(|(f, p)| p != package && (p == n || stem_of(f) == n)) || (n != package && self.apt.contains_key(n))
        };
        // "brave-browser" se parece com "BraveSoftware".
        let word = package.split(['-', '.']).find(|w| w.len() > 3).unwrap_or(package).to_lowercase();
        let (mut sure, mut unsure) = (Vec::new(), Vec::new());
        for p in all {
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if (name == package || name == stem) && !taken(&name) {
                sure.push(p);
            } else if name.eq_ignore_ascii_case(package)
                || name.eq_ignore_ascii_case(stem)
                || (word.len() > 3 && name.to_lowercase().starts_with(&word))
            {
                unsure.push(p);
            }
        }
        (sure, unsure)
    }
}

/// Desinstala de verdade. O erro vazio quer dizer que a pessoa cancelou a senha.
pub async fn remove(o: &Origin, plan: &Plan, extra: Extra) -> Result<(), String> {
    let folders: Vec<PathBuf> = plan.folders.iter().filter(|_| extra.settings).map(|f| f.0.clone()).collect();
    match o {
        Origin::Apt(p) => {
            let mut args = vec!["remover"];
            if extra.spare {
                args.push("--sobras");
            }
            if extra.settings {
                args.push("--configuracoes");
            }
            args.push(p);
            system::run(&args).await?;
            // Uma pasta por vez, conferida de novo na hora.
            let left = gtk::gio::spawn_blocking(move || {
                folders.into_iter().filter(|d| safe(d)).filter(|d| std::fs::remove_dir_all(d).is_err()).count()
            });
            match left.await {
                Ok(0) => Ok(()),
                _ => Err(tr("O aplicativo saiu, mas uma pasta dele não pôde ser apagada.").into()),
            }
        }
        Origin::Flatpak { id, user } => {
            let (id, place, runtime) =
                (id.clone(), if *user { "--user" } else { "--system" }, plan.spare.first().cloned().filter(|_| extra.spare));
            let r = gtk::gio::spawn_blocking(move || {
                let run = |args: &[&str]| {
                    Command::new("flatpak")
                        .args(["uninstall", "-y", "--noninteractive", place])
                        .args(args)
                        .env("LC_ALL", "C.UTF-8")
                        .output()
                };
                let out = if extra.settings { run(&["--delete-data", &id]) } else { run(&[&id]) }?;
                if let Some(r) = runtime.filter(|_| out.status.success()) {
                    // Confere o uso de novo, inclusive em outras instalações.
                    let apps = Command::new("flatpak").args(["list", "--app", "--columns=runtime"])
                        .env("LC_ALL", "C.UTF-8").output();
                    if apps.is_ok_and(|a| a.status.success() && !runtime_used(&String::from_utf8_lossy(&a.stdout), &r)) {
                        run(&[&r])?;
                    }
                }
                Ok::<_, std::io::Error>(out)
            });
            match r.await {
                Ok(Ok(out)) if out.status.success() => Ok(()),
                Ok(Ok(out)) => {
                    let text = String::from_utf8_lossy(&out.stderr).into_owned();
                    eprintln!("wind-shell: flatpak: {}", text.trim());
                    Err(if text.contains("not allowed") || text.contains("authorized") {
                        String::new()
                    } else {
                        tr("O Flatpak não conseguiu desinstalar.").into()
                    })
                }
                _ => Err(tr("O Flatpak não abriu.").into()),
            }
        }
        Origin::Local(Local { remove: Some(line), .. }) => {
            let mut argv = glib::shell_parse_argv(line).map_err(|_| tr("O atalho dele está com defeito.").to_string())?;
            if argv.is_empty() { return Err(tr("O atalho dele está com defeito.").into()); }
            if extra.settings {
                argv.push("--dados".into());
            }
            let r = gtk::gio::spawn_blocking(move || Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).output());
            match r.await {
                Ok(Ok(out)) if out.status.success() => Ok(()),
                Ok(Ok(out)) => {
                    let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    Err(if text.is_empty() { tr("Não deu certo.").into() } else { text })
                }
                _ => Err(tr("O programa que desinstala não abriu.").into()),
            }
        }
        _ => Err(tr("Este não pode ser desinstalado por aqui.").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_who_owns_each_app() {
        let i = Installed {
            owners: owners(
                "foot: /usr/share/applications/foot.desktop\nwind: /usr/share/applications/wind.desktop\nlibx:amd64, y: /usr/share/applications/x.desktop\n",
            ),
            apt: kib("foot\t300\nlibx\t10\n"),
            flatpak: flatpak_sizes("org.gimp.GIMP\t1.2 GB\n"),
        };
        let at = |p: &str| i.origin(Path::new(p));
        assert_eq!(at("/usr/share/applications/foot.desktop"), Origin::Apt("foot".into()));
        assert_eq!(at("/usr/share/applications/x.desktop"), Origin::Apt("libx".into()));
        assert_eq!(at("/usr/share/applications/wind.desktop"), Origin::Fixed);
        let gimp = at("/var/lib/flatpak/exports/share/applications/org.gimp.GIMP.Extra.desktop");
        assert_eq!(gimp, Origin::Flatpak { id: "org.gimp.GIMP".into(), user: false });
        assert_eq!(i.bytes(&gimp), 1_200_000_000);
        assert_eq!(i.bytes(&Origin::Apt("foot".into())), 307_200);
    }

    #[test]
    fn plans_the_removal() {
        let sizes = kib("gimp\t100\ngimp-plugins\t50\nlibbabl\t7\n");
        let p = removal("junto gimp-plugins\nsobra libbabl\n", "gimp", &sizes).unwrap();
        assert_eq!((p.others, p.bytes), (vec!["gimp-plugins".into()], 150 * 1024));
        assert_eq!((p.spare, p.spare_bytes), (vec!["libbabl".into()], 7 * 1024));
        let why = |t: &str| removal(t, "x", &sizes).unwrap_err();
        assert_eq!(why("E: a Wind precisa dele para funcionar\n"), "Não dá para desinstalar: a Wind precisa dele para funcionar.");
        assert!(why("E: isso levaria junto uma parte do sistema: libc6\n").ends_with("sistema: libc6."));
        assert!(why("E: o apt não conseguiu calcular\n").contains("ocupado"));
    }

    #[test]
    fn a_shared_runtime_stays() {
        let apps = "a.A\torg.gnome.Platform/x86_64/48\nb.B\torg.gnome.Platform/x86_64/48\nc.C\torg.kde.Platform/x86_64/6\n";
        let all = "org.gnome.Platform/x86_64/48\t1.0 GB\norg.kde.Platform/x86_64/6\t900 MB\n";
        assert_eq!(lone(apps, all, "a.A"), None);
        assert!(runtime_used("runtime/org.gnome.Platform/x86_64/48\n", "org.gnome.Platform/x86_64/48"));
        assert!(!runtime_used("org.gnome.Platform/x86_64/49\n", "org.gnome.Platform/x86_64/48"));
        assert_eq!(lone(apps, all, "c.C"), Some(("org.kde.Platform/x86_64/6".into(), 900_000_000)));
    }

    #[test]
    fn cleanup_never_crosses_a_symlinked_base_or_its_home() {
        let root = std::env::temp_dir().join(format!("wind-cleanup-{}", glib::uuid_string_random()));
        let home = root.join("home");
        let base = home.join(".config");
        let app = base.join("app");
        let outside = root.join("outside");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(outside.join("app")).unwrap();
        assert!(safe_child(&app, &base, &home));
        assert!(!safe_child(&base, &home, &home));
        let redirected = home.join(".cache");
        std::os::unix::fs::symlink(&outside, &redirected).unwrap();
        assert!(!safe_child(&redirected.join("app"), &redirected, &home));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_sure_folders_are_erased() {
        let i = Installed {
            owners: owners("vlc: /usr/share/applications/vlc.desktop\nbrave-browser: /usr/share/applications/brave-browser.desktop\n"),
            apt: kib("vlc\t1\nbrave-browser\t1\nbrave-keyring\t1\n"),
            ..Installed::default()
        };
        let at = |names: &[&str]| names.iter().map(|n| PathBuf::from("/casa/.config").join(n)).collect::<Vec<_>>();
        assert_eq!(i.sort_folders(at(&["vlc", "foot"]), "vlc", "vlc"), (at(&["vlc"]), vec![]));
        assert_eq!(i.sort_folders(at(&["BraveSoftware", "vlc"]), "brave-browser", "brave-browser"), (vec![], at(&["BraveSoftware"])));
        assert_eq!(i.sort_folders(at(&["VLC"]), "vlc", "vlc"), (vec![], at(&["VLC"])));
        // O nome é de outro pacote.
        assert_eq!(i.sort_folders(at(&["vlc"]), "vlc-extra", "vlc"), (vec![], at(&["vlc"])));
        let home = glib::home_dir();
        assert!(!safe(&home) && !safe(&home.join(".config")) && !safe(Path::new("/usr/share")) && !safe(&home.join(".config/../.ssh/x")));
    }
}
