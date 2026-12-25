//! Programas que abrem junto com a sessão (padrão XDG autostart).
//!
//! Os que a pessoa ou um aplicativo dela puseram em `~/.config/autostart` abrem. Os que vieram com o
//! sistema ficam desligados. Tudo aparece nas configurações, com uma chave para cada um.

use crate::apps;
use crate::config::{self, Config};
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct Program {
    /// Nome do arquivo .desktop.
    pub id: String,
    pub info: gio::AppInfo,
    pub name: String,
    /// Veio com o sistema, e não da pasta da pessoa.
    pub system: bool,
    pub on: bool,
}

/// Todos os que serviriam para a Wind, ligados ou não.
pub fn all(config: &Config) -> Vec<Program> {
    let mut found: BTreeMap<String, (PathBuf, bool)> = BTreeMap::new();
    let dirs = glib::system_config_dirs().into_iter().rev().map(|d| (d, true)).chain([(glib::user_config_dir(), false)]);
    for (dir, system) in dirs {
        for f in std::fs::read_dir(dir.join("autostart")).into_iter().flatten().flatten() {
            let id = f.file_name().to_string_lossy().into_owned();
            // O serviço de acessibilidade já é aberto pelo sistema quando algum app precisa.
            if id.ends_with(".desktop") && !id.starts_with("at-spi") {
                // O da pessoa toma o lugar do que tem o mesmo nome no sistema.
                found.insert(id, (f.path(), system));
            }
        }
    }
    let (on, off) = (config.get().startup_on.clone(), config.get().startup_off.clone());
    let mut out: Vec<Program> = found
        .into_iter()
        .filter_map(|(id, (path, system))| {
            let info = read(&path)?;
            let name = info.display_name().to_string();
            let on = if system { on.contains(&id) } else { !off.contains(&id) };
            Some(Program { id, info: info.upcast(), name, system, on })
        })
        .collect();
    out.sort_by_key(|p| (p.system, apps::fold(&p.name)));
    out
}

fn read(path: &Path) -> Option<gio_unix::DesktopAppInfo> {
    let kf = glib::KeyFile::new();
    kf.load_from_file(path, glib::KeyFileFlags::NONE).ok()?;
    if !fits(&kf) {
        return None;
    }
    // Confere também se o programa está instalado (TryExec e Exec).
    gio_unix::DesktopAppInfo::from_filename(path)
}

/// O arquivo é para este ambiente e não foi desligado nele mesmo?
fn fits(kf: &glib::KeyFile) -> bool {
    const G: &str = "Desktop Entry";
    let flag = |k: &str| kf.boolean(G, k).ok();
    let has_us = |k: &str| kf.string_list(G, k).ok().map(|l| l.iter().any(|d| d.as_str() == "Wind"));
    flag("Hidden") != Some(true)
        && flag("X-GNOME-Autostart-enabled") != Some(false)
        && has_us("OnlyShowIn") != Some(false)
        && has_us("NotShowIn") != Some(true)
}

pub fn set(config: &Config, p: &Program, on: bool) {
    let (list, key) =
        if p.system { (config.get().startup_on.clone(), "ligados") } else { (config.get().startup_off.clone(), "desligados") };
    let listed = on == p.system;
    let mut list: Vec<String> = list.into_iter().filter(|i| *i != p.id).collect();
    if listed {
        list.push(p.id.clone());
    }
    config::save("inicio", key, &config::join(&list));
}

/// Abre os que estão ligados, uma vez por sessão: se a interface cair e voltar, não abre tudo de novo.
pub fn run(config: &Config) {
    if std::env::var_os("WIND_NESTED").is_some() || !crate::session::first_time() {
        return;
    }
    for p in all(config).into_iter().filter(|p| p.on) {
        apps::launch(&p.info);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(more: &str) -> glib::KeyFile {
        let kf = glib::KeyFile::new();
        kf.load_from_data(&format!("[Desktop Entry]\nType=Application\nName=X\nExec=true\n{more}"), glib::KeyFileFlags::NONE).unwrap();
        kf
    }

    #[test]
    fn respeita_o_que_o_arquivo_diz() {
        assert!(fits(&entry("")));
        assert!(!fits(&entry("Hidden=true")));
        assert!(!fits(&entry("X-GNOME-Autostart-enabled=false")));
        assert!(!fits(&entry("OnlyShowIn=GNOME;Unity;")));
        assert!(fits(&entry("OnlyShowIn=GNOME;Wind;")));
        assert!(!fits(&entry("NotShowIn=Wind;")));
    }
}
