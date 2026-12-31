//! Programas que abrem junto com a sessão (padrão XDG autostart).
//!
//! Os que a pessoa ou um aplicativo dela puseram em `~/.config/autostart` abrem. Os que vieram com o
//! sistema ficam desligados. Tudo aparece nas configurações, com uma chave para cada um.
//!
//! O que a pessoa adiciona por lá roda só como ela e só na sessão dela, nunca como administrador. Um script que
//! outra conta possa mudar não entra, e isso é conferido de novo cada vez que a sessão começa.

use crate::apps;
use crate::config::{self, Config};
use crate::i18n::tr;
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
    /// Posto pelas configurações, e por elas sai.
    pub own: bool,
    /// O script que a pessoa escolheu.
    pub script: Option<PathBuf>,
}

const G: &str = "Desktop Entry";
/// Marca do que foi posto pelas configurações.
const OWN: &str = "X-Wind-Inicio";
const SCRIPT: &str = "X-Wind-Script";

/// Todos os que serviriam para a Wind, ligados ou não.
pub fn all(config: &Config) -> Vec<Program> {
    let mut found: BTreeMap<String, (PathBuf, bool)> = BTreeMap::new();
    let dirs = glib::system_config_dirs().into_iter().rev().map(|d| (d, true)).chain([(glib::user_config_dir(), false)]);
    for (dir, system) in dirs {
        for f in std::fs::read_dir(dir.join("autostart")).into_iter().flatten().flatten() {
            let id = f.file_name().to_string_lossy().into_owned();
            // O serviço de acessibilidade já é aberto pelo sistema quando algum app precisa, e as pastas da pessoa são
            // cuidadas pelo wind-session.
            let done = ["at-spi", "xdg-user-dirs", "user-dirs-update"].iter().any(|n| id.starts_with(n));
            if id.ends_with(".desktop") && !done {
                // O da pessoa toma o lugar do que tem o mesmo nome no sistema.
                found.insert(id, (f.path(), system));
            }
        }
    }
    let (on, off) = (config.get().startup_on.clone(), config.get().startup_off.clone());
    let mut out: Vec<Program> = found
        .into_iter()
        .filter_map(|(id, (path, system))| {
            let (info, kf) = read(&path)?;
            let own = !system && kf.boolean(G, OWN).unwrap_or(false);
            let script = kf.string(G, SCRIPT).ok().filter(|_| own).map(|s| s.as_str().into());
            let name = info.display_name().to_string();
            let on = if system { on.contains(&id) } else { !off.contains(&id) };
            Some(Program { id, info: info.upcast(), name, system, on, own, script })
        })
        .collect();
    out.sort_by_key(|p| (p.system, apps::fold(&p.name)));
    out
}

fn read(path: &Path) -> Option<(gio_unix::DesktopAppInfo, glib::KeyFile)> {
    let kf = glib::KeyFile::new();
    kf.load_from_file(path, glib::KeyFileFlags::NONE).ok()?;
    if !fits(&kf) {
        return None;
    }
    // Confere também se o programa está instalado (TryExec e Exec).
    Some((gio_unix::DesktopAppInfo::from_filename(path)?, kf))
}

/// O arquivo é para este ambiente e não foi desligado nele mesmo?
fn fits(kf: &glib::KeyFile) -> bool {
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
        match p.script.as_deref().map(check_saved) {
            Some(Err(e)) => eprintln!("wind-shell: {} não abriu com a sessão: {e}", p.name),
            _ => apps::launch(&p.info),
        }
    }
}

// Adicionar.

fn folder() -> PathBuf {
    glib::user_config_dir().join("autostart")
}

/// Um aplicativo do menu, com o mesmo arquivo dele.
pub fn add_app(info: &gio::AppInfo) -> Result<(), String> {
    let kf = glib::KeyFile::new();
    let file = apps::file(info).ok_or_else(|| tr("Não deu certo.").to_string())?;
    kf.load_from_file(&file, glib::KeyFileFlags::KEEP_TRANSLATIONS).map_err(|e| e.to_string())?;
    kf.set_boolean(G, OWN, true);
    save(&kf, &file.file_name().unwrap_or_default().to_string_lossy())
}

/// Um comando, escrito como no terminal.
pub fn add_command(text: &str) -> Result<(), String> {
    add_line(text, &format!("sh -c {}", apps::quote(text)), None)
}

pub fn add_script(path: &Path) -> Result<(), String> {
    // Guarde a pasta que foi realmente conferida, e não um atalho que outra conta pode trocar.
    let path = path.canonicalize().map_err(|_| tr("O arquivo não está mais lá.").to_string())?;
    let with = check_saved(&path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut line: String = with.iter().map(|w| apps::quote(w) + " ").collect();
    line += &apps::quote(&path.to_string_lossy());
    add_line(&name, &line, Some(&path))
}

fn add_line(name: &str, exec: &str, script: Option<&Path>) -> Result<(), String> {
    let kf = glib::KeyFile::new();
    kf.set_string(G, "Type", "Application");
    kf.set_string(G, "Name", name);
    kf.set_string(G, "Exec", exec);
    kf.set_string(G, "Icon", "utilities-terminal");
    kf.set_boolean(G, OWN, true);
    if let Some(s) = script {
        kf.set_string(G, SCRIPT, &s.to_string_lossy());
    }
    let free = (1..).map(|n| format!("wind-inicio-{n}.desktop")).find(|n| !folder().join(n).exists());
    save(&kf, &free.unwrap_or_default())
}

fn save(kf: &glib::KeyFile, id: &str) -> Result<(), String> {
    std::fs::create_dir_all(folder()).map_err(|e| e.to_string())?;
    kf.save_to_file(folder().join(id)).map_err(|e| e.to_string())
}

/// Tira o que as configurações puseram. O programa ou o script continua no lugar dele.
pub fn remove(config: &Config, p: &Program) -> Result<(), String> {
    if !p.own {
        return Ok(());
    }
    std::fs::remove_file(folder().join(&p.id)).map_err(|e| e.to_string())?;
    set(config, p, true); // esquece que ele estava desligado
    Ok(())
}

fn check_saved(path: &Path) -> Result<Vec<String>, String> {
    if path.canonicalize().ok().as_deref() != Some(path) {
        return Err(tr("O arquivo não está mais lá.").into());
    }
    check(path)
}

/// Só entra um script que nenhuma outra conta possa mudar, nem ele nem as pastas onde está. Responde com que
/// programa ele abre: nada, se ele mesmo já pode ser executado.
pub fn check(path: &Path) -> Result<Vec<String>, String> {
    use std::io::{BufRead, Read};
    use std::os::unix::fs::MetadataExt;
    let real = path.canonicalize().map_err(|_| tr("O arquivo não está mais lá.").to_string())?;
    let (me, group) = unsafe { (libc::getuid(), libc::getgid()) };
    for (i, p) in real.ancestors().enumerate() {
        let m = p.metadata().map_err(|e| e.to_string())?;
        if i == 0 && !m.is_file() {
            return Err(tr("Escolha um arquivo.").into());
        }
        // O grupo de cada pessoa é só dela no Debian e no Ubuntu.
        let theirs = m.uid() != me && m.uid() != 0;
        if theirs || m.mode() & 0o002 != 0 || (m.mode() & 0o020 != 0 && m.gid() != group && m.gid() != 0) {
            return Err(tr(
                "Outras contas podem mudar esse arquivo, então ele não pode abrir com a sessão. Guarde uma cópia na sua pasta.",
            )
            .into());
        }
    }
    if real.metadata().is_ok_and(|m| m.mode() & 0o100 != 0) {
        return Ok(Vec::new());
    }
    let mut first = String::new();
    let _ = std::fs::File::open(&real).map(|f| std::io::BufReader::new(f.take(300)).read_line(&mut first));
    let words: Vec<String> = first.strip_prefix("#!").unwrap_or("/bin/sh").split_whitespace().map(String::from).collect();
    Ok(if words.is_empty() { vec!["/bin/sh".into()] } else { words })
}

/// As primeiras linhas, para a pessoa ver o que vai rodar. Vazio se não for texto.
pub fn preview(path: &Path) -> Vec<String> {
    use std::io::Read;
    let mut data = Vec::new();
    let _ = std::fs::File::open(path).map(|f| f.take(16 * 1024).read_to_end(&mut data));
    if data.contains(&0) {
        return Vec::new();
    }
    String::from_utf8_lossy(&data).lines().take(200).map(|l| crate::markup::cut(l, 300)).collect()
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
    fn saved_script_does_not_follow_a_replaced_link() {
        let dir = std::env::temp_dir().join(format!("wind-inicio-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("real");
        let link = dir.join("link");
        std::fs::write(&file, "echo test").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(check_saved(&link).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_script_must_be_only_mine() {
        use std::os::unix::fs::PermissionsExt;
        let dir = glib::home_dir().join(format!(".cache/wind-inicio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("meu script.sh");
        std::fs::write(&f, "#!/usr/bin/env python3\nprint(1)\n").unwrap();
        let mode = |p: &Path, m| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        mode(&f, 0o644);
        // Onde os testes rodam a pasta pode já ser aberta a todos; aí só vale conferir a recusa.
        if check(&f).is_ok() {
            assert_eq!(check(&f).unwrap(), ["/usr/bin/env", "python3"]);
            mode(&f, 0o755);
            assert_eq!(check(&f).unwrap(), Vec::<String>::new());
            mode(&dir, 0o777);
            assert!(check(&f).is_err());
            mode(&dir, 0o755);
        }
        mode(&f, 0o646);
        assert!(check(&f).is_err() && check(&dir).is_err() && check(&dir.join("nada")).is_err());
        assert_eq!(preview(&f)[1], "print(1)");
        std::fs::remove_dir_all(&dir).unwrap();
        // O que a pessoa escreveu chega inteiro ao sh.
        let text = r#"echo "$HOME" `id` 50% \ 'fim'"#;
        let kf = entry("");
        kf.set_string(G, "Exec", &format!("sh -c {}", apps::quote(text)));
        let args = glib::shell_parse_argv(kf.string(G, "Exec").unwrap().as_str()).unwrap();
        assert_eq!(args[2].to_str().unwrap().replace("%%", "%"), text);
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
