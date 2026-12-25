//! Preferências em ~/.config/wind/wind.conf. Sem o arquivo, valem os padrões.

use gtk::gio::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// Paletas prontas. O tema claro entra aqui quando existir.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Theme {
    /// 100% preto.
    Dark,
    /// Grafite.
    Escuro,
}

impl Theme {
    pub fn colors(self) -> &'static str {
        match self {
            Theme::Dark => include_str!("../data/cores/dark.css"),
            Theme::Escuro => include_str!("../data/cores/escuro.css"),
        }
    }
}

pub struct Data {
    pub look: Look,
    pub pinned: Vec<String>,
    pub favorites: Vec<String>,
    pub by_category: bool,
    pub side_panel: bool,
    pub web_search: String,
    /// Minutos parado até a tela apagar. 0 nunca apaga.
    pub blank_minutes: u32,
    pub quiet: bool,
}

#[derive(Clone)]
pub struct Config(Rc<RefCell<Data>>);

const SYSTEM_DIR: &str = "/usr/share/wind";

fn path() -> PathBuf {
    glib::user_config_dir().join("wind/wind.conf")
}

/// Procura um arquivo de dados: primeiro na pasta indicada em WIND_DATA, depois no sistema.
pub fn data_file(name: &str) -> PathBuf {
    std::env::var_os("WIND_DATA").map(PathBuf::from).unwrap_or(SYSTEM_DIR.into()).join(name)
}

/// Terminal, navegador e arquivos que já estão instalados, nessa ordem.
fn default_apps() -> Vec<String> {
    const TERMINALS: [&str; 9] = [
        "org.gnome.Ptyxis",
        "org.gnome.Terminal",
        "org.gnome.Console",
        "com.mitchellh.ghostty",
        "org.kde.konsole",
        "kitty",
        "Alacritty",
        "foot",
        "xterm",
    ];
    let terminal = TERMINALS.iter().map(|t| format!("{t}.desktop")).find(|id| crate::apps::find(id).is_some());
    let browser = gio::AppInfo::default_for_uri_scheme("https").and_then(|a| a.id()).map(|s| s.to_string());
    let files = gio::AppInfo::default_for_type("inode/directory", false).and_then(|a| a.id()).map(|s| s.to_string());
    [terminal, browser, files].into_iter().flatten().collect()
}

/// Os da dock, alguns básicos e, se sobrar espaço, os outros aplicativos instalados.
fn default_favorites(pinned: &[String]) -> Vec<String> {
    const BASICS: [&str; 14] = [
        "steam",
        "com.valvesoftware.Steam",
        "discord",
        "com.discordapp.Discord",
        "org.gnome.TextEditor",
        "org.gnome.Calculator",
        "org.gnome.Loupe",
        "org.gnome.eog",
        "org.gnome.Calendar",
        "org.gnome.Papers",
        "org.gnome.Software",
        "snap-store_snap-store",
        "org.gnome.SystemMonitor",
        "org.gnome.Resources",
    ];
    let mut out = pinned.to_vec();
    let basics = BASICS.iter().map(|b| format!("{b}.desktop")).filter(|id| crate::apps::find(id).is_some());
    let rest = crate::apps::all().into_iter().filter(|a| a.category != "Sistema").map(|a| a.id);
    for id in basics.chain(rest) {
        if out.len() >= 12 {
            break;
        }
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// Só a aparência, para a tela de bloqueio e a janela de senha abrirem sem ler os aplicativos.
pub struct Look {
    pub theme: Theme,
    /// Tamanho da interface. 1 é o padrão.
    pub scale: f64,
    pub wallpaper: PathBuf,
}

fn read() -> glib::KeyFile {
    let kf = glib::KeyFile::new();
    let _ = kf.load_from_file(path(), glib::KeyFileFlags::KEEP_COMMENTS);
    kf
}

pub fn look(kf: Option<&glib::KeyFile>) -> Look {
    let own;
    let kf = match kf {
        Some(k) => k,
        None => {
            own = read();
            &own
        }
    };
    let text = |g: &str, k: &str| kf.string(g, k).ok().map(|s| s.to_string()).filter(|s| !s.is_empty());
    Look {
        theme: if text("aparencia", "tema").as_deref() == Some("escuro") { Theme::Escuro } else { Theme::Dark },
        scale: kf.double("aparencia", "escala").ok().filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0),
        wallpaper: text("fundo", "imagem").map(PathBuf::from).unwrap_or_else(|| data_file("wallpapers/montanhas.png")),
    }
}

impl Config {
    pub fn load() -> Self {
        let kf = read();
        let list =
            |g: &str, k: &str| -> Option<Vec<String>> { kf.string_list(g, k).ok().map(|l| l.iter().map(|s| s.to_string()).collect()) };
        let text = |g: &str, k: &str| kf.string(g, k).ok().map(|s| s.to_string()).filter(|s| !s.is_empty());
        let pinned = list("dock", "fixados").unwrap_or_else(default_apps);
        let favorites = list("menu", "favoritos").unwrap_or_else(|| default_favorites(&pinned));
        Config(Rc::new(RefCell::new(Data {
            look: look(Some(&kf)),
            pinned,
            favorites,
            by_category: text("menu", "ordem").as_deref() == Some("categoria"),
            side_panel: kf.boolean("menu", "painel_favoritos").unwrap_or(true),
            web_search: text("busca", "web").unwrap_or("https://www.google.com/search?q=%s".into()),
            blank_minutes: kf.integer("tela", "apagar_minutos").ok().and_then(|m| u32::try_from(m).ok()).unwrap_or(10).min(24 * 60),
            quiet: kf.boolean("notificacoes", "nao_perturbe").unwrap_or(false),
        })))
    }

    pub fn get(&self) -> std::cell::Ref<'_, Data> {
        self.0.borrow()
    }

    fn save(&self, group: &str, key: &str, value: Value) {
        let file = path();
        let kf = glib::KeyFile::new();
        let _ = kf.load_from_file(&file, glib::KeyFileFlags::KEEP_COMMENTS);
        match value {
            Value::List(l) => kf.set_value(group, key, &l.iter().map(|s| format!("{s};")).collect::<String>()),
            Value::Text(t) => kf.set_string(group, key, t),
        }
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = kf.save_to_file(&file) {
            eprintln!("wind-shell: não consegui salvar {}: {e}", file.display());
        }
    }

    pub fn toggle_pinned(&self, id: &str) {
        let list = {
            let mut d = self.0.borrow_mut();
            toggle(&mut d.pinned, id);
            d.pinned.clone()
        };
        self.save("dock", "fixados", Value::List(list));
    }

    pub fn toggle_favorite(&self, id: &str) {
        let list = {
            let mut d = self.0.borrow_mut();
            toggle(&mut d.favorites, id);
            d.favorites.clone()
        };
        self.save("menu", "favoritos", Value::List(list));
    }

    pub fn set_quiet(&self, on: bool) {
        self.0.borrow_mut().quiet = on;
        self.save("notificacoes", "nao_perturbe", Value::Text(if on { "true" } else { "false" }));
    }

    pub fn set_by_category(&self, on: bool) {
        self.0.borrow_mut().by_category = on;
        self.save("menu", "ordem", Value::Text(if on { "categoria" } else { "alfabetica" }));
    }
}

enum Value {
    List(Vec<String>),
    Text(&'static str),
}

fn toggle(list: &mut Vec<String>, id: &str) {
    match list.iter().position(|x| x == id) {
        Some(i) => {
            list.remove(i);
        }
        None => list.push(id.to_string()),
    }
}
