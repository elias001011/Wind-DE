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
    pub theme: Theme,
    pub pinned: Vec<String>,
    pub favorites: Vec<String>,
    pub by_category: bool,
    pub side_panel: bool,
    pub web_search: String,
    pub wallpaper: PathBuf,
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

/// Os da dock e mais alguns básicos, se existirem.
fn default_favorites(pinned: &[String]) -> Vec<String> {
    const BASICS: [&str; 8] = [
        "steam",
        "com.valvesoftware.Steam",
        "org.gnome.TextEditor",
        "org.gnome.Calculator",
        "org.gnome.Loupe",
        "org.gnome.eog",
        "org.gnome.SystemMonitor",
        "org.gnome.Software",
    ];
    let mut out = pinned.to_vec();
    out.extend(BASICS.iter().map(|b| format!("{b}.desktop")).filter(|id| crate::apps::find(id).is_some()));
    out.dedup();
    out.truncate(8);
    out
}

impl Config {
    pub fn load() -> Self {
        let kf = glib::KeyFile::new();
        let _ = kf.load_from_file(path(), glib::KeyFileFlags::KEEP_COMMENTS);
        let list =
            |g: &str, k: &str| -> Option<Vec<String>> { kf.string_list(g, k).ok().map(|l| l.iter().map(|s| s.to_string()).collect()) };
        let text = |g: &str, k: &str| kf.string(g, k).ok().map(|s| s.to_string()).filter(|s| !s.is_empty());
        let pinned = list("dock", "fixados").unwrap_or_else(default_apps);
        let favorites = list("menu", "favoritos").unwrap_or_else(|| default_favorites(&pinned));
        let theme = match text("aparencia", "tema").as_deref() {
            Some("escuro") => Theme::Escuro,
            _ => Theme::Dark,
        };
        Config(Rc::new(RefCell::new(Data {
            theme,
            pinned,
            favorites,
            by_category: text("menu", "ordem").as_deref() == Some("categoria"),
            side_panel: kf.boolean("menu", "painel_favoritos").unwrap_or(true),
            web_search: text("busca", "web").unwrap_or("https://www.google.com/search?q=%s".into()),
            wallpaper: text("fundo", "imagem").map(PathBuf::from).unwrap_or_else(|| data_file("wallpapers/montanhas.png")),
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
