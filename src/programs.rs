//! Aplicativos instalados: de onde veio cada um, quanto ocupa e como desinstalar.

use crate::i18n::tr;
use crate::space;
use gtk::glib;
use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Clone, PartialEq, Debug)]
pub enum Origin {
    /// Pacote do sistema.
    Apt(String),
    Flatpak {
        id: String,
        user: bool,
    },
    /// Atalho criado por outro aplicativo (jogo da Steam, por exemplo) ou pela própria pessoa.
    Shortcut,
    /// Faz parte da Wind ou não dá para saber de quem é.
    Fixed,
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
        if file.starts_with(glib::user_data_dir()) {
            return Origin::Shortcut;
        }
        match self.owners.get(path.as_ref()) {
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
            _ => 0,
        }
    }
}

/// O que sai do computador ao desinstalar.
#[derive(PartialEq, Debug, Default)]
pub struct Plan {
    /// Além do próprio aplicativo.
    pub others: Vec<String>,
    pub bytes: u64,
}

/// Faz a conta sem mudar nada. O erro diz por que não dá.
pub fn plan(installed: &Installed, o: &Origin) -> Result<Plan, String> {
    let bytes = installed.bytes(o);
    match o {
        Origin::Flatpak { .. } => Ok(Plan { others: vec![], bytes }),
        Origin::Apt(p) => {
            let text = output("apt-get", &["-s", "-q", "remove", p]).unwrap_or_default();
            removal(&text, p, &installed.apt)
        }
        _ => Err(tr("Este não pode ser desinstalado por aqui.").into()),
    }
}

fn removal(text: &str, package: &str, sizes: &HashMap<String, u64>) -> Result<Plan, String> {
    let out: Vec<String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("Remv "))
        .filter_map(|l| l.split_whitespace().next())
        .map(|p| p.split(':').next().unwrap_or(p).to_string())
        .collect();
    if out.is_empty() {
        return Err(tr("O sistema está ocupado instalando algo ou precisa de reparo. Tente de novo mais tarde.").into());
    }
    if text.contains("WARNING: The following essential packages will be removed") || out.iter().any(|p| p == "wind") {
        return Err(tr("A Wind precisa dele para funcionar.").into());
    }
    let bytes = out.iter().filter_map(|p| sizes.get(p)).sum();
    Ok(Plan { others: out.into_iter().filter(|p| p != package).collect(), bytes })
}

/// Desinstala de verdade. O erro vazio quer dizer que a pessoa cancelou a senha.
pub async fn remove(o: &Origin) -> Result<(), String> {
    match o {
        Origin::Apt(p) => crate::system::run(&["remover", p]).await,
        Origin::Flatpak { id, user } => {
            let (id, place) = (id.clone(), if *user { "--user" } else { "--system" });
            let r = gtk::gio::spawn_blocking(move || {
                Command::new("flatpak").args(["uninstall", "-y", "--noninteractive", place, &id]).env("LC_ALL", "C.UTF-8").output()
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
        let sizes = kib("gimp\t100\ngimp-plugins\t50\n");
        let p = removal("Reading...\nRemv gimp-plugins [1] [x]\nRemv gimp [3.0]\n", "gimp", &sizes).unwrap();
        assert_eq!(p, Plan { others: vec!["gimp-plugins".into()], bytes: 150 * 1024 });
        assert!(removal("Remv labwc [1]\nRemv wind [0.4]\n", "labwc", &sizes).is_err());
        assert!(removal("E: Unmet dependencies.\n", "gimp", &sizes).is_err());
    }
}
