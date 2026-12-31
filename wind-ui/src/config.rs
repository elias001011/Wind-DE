//! Preferências em ~/.config/wind/wind.conf que valem para todos os programas da Wind: a aparência.

use crate::colors::{Accent, Theme};
use gtk::glib;
use std::path::PathBuf;

const SYSTEM_DIR: &str = "/usr/share/wind";

pub fn path() -> PathBuf {
    glib::user_config_dir().join("wind/wind.conf")
}

/// Procura um arquivo de dados: primeiro na pasta indicada em WIND_DATA, depois no sistema.
pub fn data_file(name: &str) -> PathBuf {
    std::env::var_os("WIND_DATA").map(PathBuf::from).unwrap_or(SYSTEM_DIR.into()).join(name)
}

pub fn default_wallpaper() -> PathBuf {
    data_file("wallpapers/montanhas.png")
}

/// Só a aparência, para a tela de bloqueio e a janela de senha abrirem sem ler os aplicativos.
#[derive(Clone, PartialEq)]
pub struct Look {
    pub theme: Theme,
    pub accent: Accent,
    /// Tamanho da interface. 1 é o padrão.
    pub scale: f64,
    /// Nome da letra. Vazio é a da Wind.
    pub font: String,
    /// Tamanho só do texto, em porcentagem.
    pub text: i32,
    /// Linhas e textos mais fortes.
    pub contrast: bool,
    /// Sem animações.
    pub still: bool,
    /// Sombra em volta das janelas.
    pub shadows: bool,
    pub wallpaper: PathBuf,
    /// Fundo da tela de bloqueio; vazio mantém o da área de trabalho.
    pub lock_wallpaper: Option<PathBuf>,
}

impl Look {
    /// Uma imagem removida do disco não deixa o bloqueio sem o fundo de antes.
    pub fn lock_wallpaper(&self) -> &std::path::Path {
        self.lock_wallpaper.as_deref().filter(|p| p.is_file()).unwrap_or(&self.wallpaper)
    }
}

/// Letra da Wind.
pub const FONT: &str = "Inter";
/// Tamanhos de texto que a interface aguenta sem cortar nada.
pub const TEXT: [(i32, &str, &str); 5] =
    [(100, "100", "Normal"), (90, "90", "Pequeno"), (110, "110", "Grande"), (120, "120", "Maior"), (130, "130", "O maior")];

pub fn read() -> glib::KeyFile {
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
    // Até a 0.2.0 o tema tinha dois nomes: "dark" (preto) e "escuro" (grafite).
    let name = text("aparencia", "tema");
    let black = kf.boolean("aparencia", "preto_absoluto").unwrap_or(name.as_deref() != Some("escuro"));
    Look {
        theme: if name.as_deref() == Some("claro") { Theme::Light } else { Theme::Dark { black } },
        accent: Accent::find(&text("aparencia", "destaque").unwrap_or_default()),
        scale: kf.double("aparencia", "escala").ok().filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0),
        // O nome vai para o estilo e para o compositor: sinais que fechariam o texto antes da hora ficam de fora.
        font: text("aparencia", "fonte").filter(|f| !f.contains(['"', '\\', '<', '>', '&', '\n', '\''])).unwrap_or_default(),
        text: pick(&TEXT, text("aparencia", "texto")),
        contrast: kf.boolean("acessibilidade", "contraste").unwrap_or(false),
        still: kf.boolean("acessibilidade", "sem_animacoes").unwrap_or(false),
        shadows: kf.boolean("janelas", "sombra").unwrap_or(true),
        wallpaper: text("fundo", "imagem").map(PathBuf::from).unwrap_or_else(default_wallpaper),
        lock_wallpaper: text("fundo", "bloqueio").map(PathBuf::from),
    }
}

/// O valor escrito no arquivo, ou o primeiro da lista, que é o padrão.
pub fn pick<T: Copy>(all: &[(T, &str, &str)], text: Option<String>) -> T {
    all.iter().find(|(_, id, _)| Some(*id) == text.as_deref()).unwrap_or(&all[0]).0
}

/// Os botões das janelas ficam do lado esquerdo?
pub fn left_buttons() -> bool {
    text("janelas", "botoes_a_esquerda").as_deref() == Some("true")
}

/// Lê uma preferência avulsa, como as de cada monitor.
pub fn text(group: &str, key: &str) -> Option<String> {
    read().string(group, key).ok().map(|s| s.to_string()).filter(|s| !s.is_empty())
}

/// Grava uma preferência. O arquivo é lido de novo antes, para não perder o que outro processo da Wind gravou.
pub fn save(group: &str, key: &str, value: &str) {
    let file = path();
    let kf = read();
    kf.set_string(group, key, value);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = kf.save_to_file(&file) {
        eprintln!("wind-shell: não consegui salvar {}: {e}", file.display());
    }
}

/// Tira uma preferência, que volta ao padrão, ou o grupo inteiro.
pub fn forget(group: &str, key: Option<&str>) {
    let kf = read();
    let gone = match key {
        Some(k) => kf.remove_key(group, k),
        None => kf.remove_group(group),
    };
    if gone.is_ok()
        && let Err(e) = kf.save_to_file(path())
    {
        eprintln!("wind-shell: não consegui gravar a preferência: {e}");
    }
}


#[cfg(test)]
mod lock_wallpaper_tests {
    use super::*;

    #[test]
    fn separate_wallpaper_is_optional_and_falls_back() {
        let kf = glib::KeyFile::new();
        kf.set_string("fundo", "imagem", "/unavailable/desktop.png");
        let l = look(Some(&kf));
        assert!(l.lock_wallpaper.is_none());
        assert_eq!(l.lock_wallpaper(), l.wallpaper);
        kf.set_string("fundo", "bloqueio", "/unavailable/lock.png");
        let l = look(Some(&kf));
        assert_eq!(l.lock_wallpaper.as_deref(), Some(std::path::Path::new("/unavailable/lock.png")));
        assert_eq!(l.lock_wallpaper(), l.wallpaper);
        kf.set_string("fundo", "bloqueio", "");
        assert!(look(Some(&kf)).lock_wallpaper.is_none());
    }
}
