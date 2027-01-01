//! Preferências em ~/.config/wind/wind.conf. Sem o arquivo, valem os padrões.

use crate::i18n::tr;
use crate::keys::Keys;
use crate::weather::{Place, Source, Style};
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

pub use wind_ui::config::*;

pub struct Data {
    pub look: Look,
    pub pinned: Vec<String>,
    pub favorites: Vec<String>,
    pub by_category: bool,
    pub menu: Menu,
    pub web_search: String,
    pub energy: Energy,
    /// Programas que abrem com a sessão: ligados e desligados pela pessoa.
    pub startup_on: Vec<String>,
    pub startup_off: Vec<String>,
    pub input: Input,
    pub keys: Keys,
    /// Procura atualizações uma vez por dia e avisa. Desligado, nada roda.
    pub check_updates: bool,
    pub quiet: bool,
    /// A barra se abre do centro em toda entrada, e não só na primeira.
    pub open_always: bool,
    pub bar: Bar,
    /// Botão de atalhos, do outro lado da ilha.
    pub quick: Quick,
    pub language: Language,
    pub windows: Windows,
    pub night: Night,
    /// Conector do monitor onde ficam a dock e a ilha. Vazio é o primeiro.
    pub main_monitor: String,
    pub shots: Shots,
    /// Histórico do copiar e colar.
    pub clips: bool,
    /// Atalhos da lupa do compositor.
    pub magnifier: bool,
    /// Teclado na tela.
    pub touch_keys: bool,
    /// Leitor de tela.
    pub reader: bool,
    /// Mover o mouse pelo teclado.
    pub mouse_keys: bool,
}

/// O que acontece com uma foto da tela.
#[derive(Clone, PartialEq, Debug)]
pub struct Shots {
    /// Vira arquivo. Desligado, ela só fica copiada.
    pub save: bool,
    /// Outra pasta, no lugar da de sempre.
    pub folder: Option<PathBuf>,
}

/// Luz noturna.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Night {
    pub on: bool,
    /// Cor à noite, em kelvin. Menor é mais quente.
    pub warmth: i32,
    /// Começo e fim, em minutos do dia.
    pub from: i32,
    pub to: i32,
}

impl Night {
    pub const WARMTH: std::ops::RangeInclusive<i32> = 2500..=5500;
}

/// Como as janelas se organizam, quantas áreas de trabalho existem e se há ícones no fundo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Windows {
    /// Arrastar até a borda encaixa em metade ou em um quarto da tela.
    pub snap: bool,
    /// Arrastar até o alto maximiza.
    pub maximize: bool,
    /// Depois disso, uma lingueta no alto oferece os layouts.
    pub offer: bool,
    pub gap: i32,
    pub use_areas: bool,
    pub icons: bool,
    pub icon_size: IconSize,
    /// Botões de fechar, minimizar e maximizar do lado esquerdo.
    pub left_buttons: bool,
    /// A janela embaixo do ponteiro recebe o teclado, sem clicar.
    pub follow: bool,
}

impl Windows {
    pub const GAP: std::ops::RangeInclusive<i32> = 0..=32;
    /// O máximo de áreas. A pessoa só vê as que estão em uso.
    pub const AREAS: i32 = 9;

    /// Quantas áreas o compositor deve ter.
    pub fn count(&self) -> i32 {
        if self.use_areas { Self::AREAS } else { 1 }
    }
}

/// Tamanho dos ícones na área de trabalho.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum IconSize {
    Medium,
    Small,
    Large,
}

impl IconSize {
    pub const ALL: [(IconSize, &str, &str); 3] =
        [(IconSize::Medium, "medio", "Médio"), (IconSize::Small, "pequeno", "Pequeno"), (IconSize::Large, "grande", "Grande")];

    pub fn px(self) -> i32 {
        match self {
            IconSize::Small => 48,
            IconSize::Medium => 60,
            IconSize::Large => 80,
        }
    }
}

/// O que o botão da Wind e a tecla Super abrem.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Opens {
    Menu,
    Areas,
    Nothing,
}

impl Opens {
    pub const ALL: [(Opens, &str, &str); 3] =
        [(Opens::Menu, "menu", "Menu iniciar"), (Opens::Areas, "areas", "Áreas de trabalho"), (Opens::Nothing, "nada", "Nada")];
}

/// O que o menu iniciar mostra e onde a busca procura.
#[derive(Clone, PartialEq, Debug)]
pub struct Menu {
    /// Mostrar os favoritos. Escondidos, eles continuam guardados.
    pub show_favorites: bool,
    pub clock: bool,
    pub sky: Style,
    pub place: Option<Place>,
    pub source: Source,
    /// O que o resumo do clima mostra além da temperatura.
    pub sky_city: bool,
    pub sky_range: bool,
    pub find_apps: bool,
    pub find_settings: bool,
    pub find_files: bool,
    pub find_web: bool,
    /// Procurar nas contas do Nextcloud.
    pub find_cloud: bool,
    pub button: Opens,
    pub super_key: Opens,
}

/// Lado da tela onde a dock fica.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Bottom,
    Top,
    Left,
    Right,
}

impl Side {
    pub const ALL: [(Side, &str, &str); 4] = [
        (Side::Bottom, "embaixo", "Embaixo"),
        (Side::Top, "em-cima", "Em cima"),
        (Side::Left, "esquerda", "Esquerda"),
        (Side::Right, "direita", "Direita"),
    ];

    pub fn vertical(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

/// Como a dock e a ilha aparecem.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bar {
    /// Uma barra só, de ponta a ponta, em vez de duas peças flutuantes.
    pub full: bool,
    /// Barra inteira com margem e cantos arredondados.
    pub floating_full: bool,
    pub side: Side,
    /// Altura no desenho de 1080 linhas.
    pub size: i32,
    /// Transparência, de 0 a 70%.
    pub clear: i32,
    pub hide: bool,
    /// Mostra o botão da Wind.
    pub start: bool,
    /// Mostra o botão das áreas de trabalho.
    pub areas: bool,
}

impl Bar {
    pub const SIZES: std::ops::RangeInclusive<i32> = 44..=100;
    pub const CLEAR: std::ops::RangeInclusive<i32> = 0..=70;
}

impl Default for Bar {
    fn default() -> Self {
        Bar { full: false, floating_full: false, side: Side::Bottom, size: 68, clear: 0, hide: false, start: true, areas: false }
    }
}

/// Como o botão de atalhos mostra os que a pessoa marcou.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Quick {
    Off,
    /// Um botão só, que abre a lista com os nomes.
    Window,
    /// Um ícone para cada atalho.
    Row,
}

impl Quick {
    pub const ALL: [(Quick, &str, &str); 3] =
        [(Quick::Off, "nao", "Desligado"), (Quick::Window, "janela", "Numa janela"), (Quick::Row, "fila", "Em fila")];
}

/// Idioma da sessão. Cada um aparece escrito nele mesmo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Language {
    /// O escolhido na instalação.
    System,
    Portuguese,
    English,
}

impl Language {
    pub const ALL: [(Language, &str, &str); 3] = [
        (Language::System, "sistema", "O do sistema"),
        (Language::Portuguese, "pt", "Português (Brasil)"),
        (Language::English, "en", "English (United States)"),
    ];
}

/// Um valor para quando está na tomada e outro para a bateria.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct ByPower {
    pub plugged: u32,
    pub battery: u32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Energy {
    /// Minutos parado até a tela apagar e até o computador suspender. 0 é nunca.
    pub blank: ByPower,
    pub suspend: ByPower,
    pub lid: Lid,
    pub button: PowerButton,
}

/// O que fazer ao fechar a tampa do notebook.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lid {
    Suspend,
    Blank,
    Lock,
    Nothing,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PowerButton {
    Ask,
    PowerOff,
    Suspend,
    Nothing,
}

impl Lid {
    pub const ALL: [(Lid, &str, &str); 4] = [
        (Lid::Suspend, "suspender", "Suspender"),
        (Lid::Blank, "apagar", "Só apagar a tela"),
        (Lid::Lock, "bloquear", "Bloquear"),
        (Lid::Nothing, "nada", "Não fazer nada"),
    ];
}

impl PowerButton {
    pub const ALL: [(PowerButton, &str, &str); 4] = [
        (PowerButton::Ask, "perguntar", "Perguntar"),
        (PowerButton::PowerOff, "desligar", "Desligar"),
        (PowerButton::Suspend, "suspender", "Suspender"),
        (PowerButton::Nothing, "nada", "Não fazer nada"),
    ];
}

/// Como se troca entre os dois teclados.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Swap {
    #[default]
    SuperSpace,
    AltShift,
    CapsLock,
}

impl Swap {
    pub const ALL: [(Swap, &str, &str); 3] = [
        (Swap::SuperSpace, "super_espaco", "Super + Espaço"),
        (Swap::AltShift, "alt_shift", "Alt + Shift"),
        (Swap::CapsLock, "caps_lock", "Caps Lock"),
    ];

    /// Nome da opção no XKB.
    pub fn xkb(self) -> &'static str {
        match self {
            Swap::SuperSpace => "grp:win_space_toggle",
            Swap::AltShift => "grp:alt_shift_toggle",
            Swap::CapsLock => "grp:caps_toggle",
        }
    }
}

/// Tamanhos do ponteiro. O primeiro é o de sempre.
pub const POINTER: [(i32, &str, &str); 4] = [(24, "24", "Normal"), (32, "32", "Grande"), (48, "48", "Maior"), (64, "64", "O maior")];

/// Teclado, mouse e touchpad. `None` segue o sistema.
#[derive(Clone, PartialEq, Debug)]
pub struct Input {
    /// Nome do teclado no XKB: "br" ou "us(intl)".
    pub layout: Option<String>,
    /// Um segundo teclado, para trocar com um atalho.
    pub second: Option<String>,
    pub swap: Swap,
    /// Letras por segundo com a tecla presa, e quanto esperar até começar, em milésimos.
    pub repeat_rate: i32,
    pub repeat_delay: i32,
    /// Tempo entre os dois cliques, em milésimos.
    pub double_click: i32,
    pub pointer: i32,
    /// O botão do meio cola o último texto selecionado.
    pub middle_paste: bool,
    /// O touchpad para enquanto a pessoa digita.
    pub typing_guard: bool,
    /// O touchpad para enquanto houver um mouse ligado.
    pub mouse_guard: bool,
    /// Apertar com dois dedos vale como o botão direito, em qualquer lugar.
    pub two_fingers: bool,
    /// Velocidade da rolagem no touchpad, em porcentagem.
    pub scroll: i32,
    /// De -1 (lento) a 1 (rápido).
    pub mouse_speed: f64,
    pub touchpad_speed: f64,
    /// O ponteiro anda mais quando a mão anda depressa.
    pub mouse_acceleration: bool,
    pub left_handed: bool,
    pub natural_mouse: bool,
    pub natural_touchpad: bool,
    pub tap: bool,
}

impl Input {
    pub const RATE: std::ops::RangeInclusive<i32> = 10..=60;
    pub const DELAY: std::ops::RangeInclusive<i32> = 200..=1000;
    pub const DOUBLE: std::ops::RangeInclusive<i32> = 200..=1000;
    pub const SCROLL: std::ops::RangeInclusive<i32> = 25..=300;
}

impl Default for Input {
    fn default() -> Self {
        Input {
            layout: None,
            second: None,
            swap: Swap::SuperSpace,
            repeat_rate: 25,
            repeat_delay: 600,
            double_click: 500,
            pointer: 24,
            middle_paste: true,
            typing_guard: true,
            mouse_guard: false,
            two_fingers: false,
            scroll: 100,
            mouse_speed: 0.0,
            touchpad_speed: 0.0,
            mouse_acceleration: true,
            left_handed: false,
            natural_mouse: false,
            natural_touchpad: true,
            tap: true,
        }
    }
}

#[derive(Clone)]
pub struct Config(Rc<RefCell<Data>>);

/// Terminal, navegador e arquivos que já estão instalados, nessa ordem.
fn default_apps() -> Vec<String> {
    let terminal = crate::apps::terminal().and_then(|a| a.id()).map(|s| s.to_string());
    let browser = gio::AppInfo::default_for_uri_scheme("https").and_then(|a| a.id()).map(|s| s.to_string());
    let files = gio::AppInfo::default_for_type("inode/directory", false).and_then(|a| a.id()).map(|s| s.to_string());
    [terminal, browser, files].into_iter().flatten().collect()
}

/// Os da dock, alguns básicos e, se sobrar espaço, os outros aplicativos instalados.
fn default_favorites(pinned: &[String]) -> Vec<String> {
    const BASICS: [&str; 13] = [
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
        "org.gnome.SystemMonitor",
        "org.gnome.Resources",
    ];
    let mut out = pinned.to_vec();
    let basics = BASICS.iter().map(|b| format!("{b}.desktop")).filter(|id| crate::apps::find(id).is_some());
    let rest = crate::apps::all().into_iter().filter(|a| a.category != tr("Sistema")).map(|a| a.id);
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

fn parse() -> Data {
    let kf = read();
    if upgrade(&kf)
        && let Err(e) = kf.save_to_file(path())
    {
        eprintln!("wind-shell: não consegui atualizar as preferências: {e}");
    }
    let list = |g: &str, k: &str| -> Option<Vec<String>> { kf.string_list(g, k).ok().map(|l| l.iter().map(|s| s.to_string()).collect()) };
    let text = |g: &str, k: &str| kf.string(g, k).ok().map(|s| s.to_string()).filter(|s| !s.is_empty());
    let flag = |g: &str, k: &str, normal: bool| kf.boolean(g, k).unwrap_or(normal);
    let minutes =
        |g: &str, k: &str, normal: u32| kf.integer(g, k).ok().and_then(|m| u32::try_from(m).ok()).map_or(normal, |m| m.min(24 * 60));
    let number = |g: &str, k: &str, normal: i32, range: std::ops::RangeInclusive<i32>| {
        kf.integer(g, k).unwrap_or(normal).clamp(*range.start(), *range.end())
    };
    let speed = |k: &str| kf.double("teclado e mouse", k).ok().filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-1.0, 1.0);
    // Só letras, números e os sinais que os nomes de teclado usam: o valor vai para a configuração do compositor.
    let xkb = |k: &str| text("teclado e mouse", k).filter(|l| l.chars().all(|c| c.is_ascii_alphanumeric() || "()_-,".contains(c)));
    let pinned = list("dock", "fixados").unwrap_or_else(default_apps);
    let favorites = list("menu", "favoritos").unwrap_or_else(|| default_favorites(&pinned));
    const INPUT: &str = "teclado e mouse";
    Data {
        look: look(Some(&kf)),
        pinned,
        favorites,
        by_category: text("menu", "ordem").as_deref() == Some("categoria"),
        menu: Menu {
            show_favorites: flag("menu", "mostrar_favoritos", true),
            clock: flag("menu", "relogio", true),
            sky: weather_style(&kf),
            place: text("clima", "cidade").and_then(|name| {
                Some(Place { name, lat: kf.double("clima", "latitude").ok()?, lon: kf.double("clima", "longitude").ok()? })
            }),
            source: pick(&Source::ALL, text("clima", "fonte")),
            sky_city: flag("clima", "mostrar_cidade", true),
            sky_range: flag("clima", "mostrar_maxima_minima", true),
            find_apps: flag("busca", "aplicativos", true),
            find_settings: flag("busca", "configuracoes", true),
            find_files: flag("busca", "arquivos", true),
            find_web: flag("busca", "internet", true),
            find_cloud: flag("busca", "nuvem", false),
            button: pick(&Opens::ALL, text("menu", "botao")),
            super_key: pick(&Opens::ALL, text("menu", "tecla_super")),
        },
        web_search: text("busca", "web").unwrap_or("https://www.google.com/search?q=%s".into()),
        energy: Energy {
            blank: ByPower {
                plugged: minutes("tela", "apagar_minutos", 10),
                // Quem já tinha escolhido um tempo só continua com ele nos dois casos.
                battery: minutes("tela", "apagar_minutos_bateria", minutes("tela", "apagar_minutos", 5)),
            },
            suspend: ByPower {
                plugged: minutes("energia", "suspender_minutos", 0),
                battery: minutes("energia", "suspender_minutos_bateria", 0),
            },
            lid: pick(&Lid::ALL, text("energia", "tampa")),
            button: pick(&PowerButton::ALL, text("energia", "botao_ligar")),
        },
        startup_on: list("inicio", "ligados").unwrap_or_default(),
        startup_off: list("inicio", "desligados").unwrap_or_default(),
        input: Input {
            layout: xkb("teclado"),
            // Um só, sem vírgula: ele entra depois do primeiro.
            second: xkb("segundo_teclado").filter(|l| !l.contains(',')),
            swap: pick(&Swap::ALL, text(INPUT, "trocar_teclado")),
            repeat_rate: number(INPUT, "repeticao_velocidade", 25, Input::RATE),
            repeat_delay: number(INPUT, "repeticao_espera", 600, Input::DELAY),
            double_click: number(INPUT, "clique_duplo", 500, Input::DOUBLE),
            pointer: pick(&POINTER, text(INPUT, "ponteiro_tamanho")),
            middle_paste: flag(INPUT, "colar_botao_do_meio", true),
            typing_guard: flag(INPUT, "touchpad_para_ao_digitar", true),
            mouse_guard: flag(INPUT, "touchpad_para_com_mouse", false),
            two_fingers: flag(INPUT, "touchpad_dois_dedos", false),
            scroll: number(INPUT, "touchpad_rolagem_velocidade", 100, Input::SCROLL),
            mouse_speed: speed("mouse_velocidade"),
            touchpad_speed: speed("touchpad_velocidade"),
            mouse_acceleration: flag(INPUT, "mouse_aceleracao", true),
            left_handed: flag(INPUT, "canhoto", false),
            natural_mouse: flag(INPUT, "mouse_rolagem_natural", false),
            natural_touchpad: flag(INPUT, "touchpad_rolagem_natural", true),
            tap: flag(INPUT, "touchpad_toque", true),
        },
        keys: Keys::read(&kf),
        check_updates: flag("atualizacoes", "procurar", false),
        quiet: flag("notificacoes", "nao_perturbe", false),
        open_always: flag("dock", "abrir_sempre", true),
        bar: Bar {
            full: matches!(text("dock", "estilo").as_deref(), Some("largura" | "largura_flutuante")),
            floating_full: text("dock", "estilo").as_deref() == Some("largura_flutuante"),
            side: pick(&Side::ALL, text("dock", "posicao")),
            size: number("dock", "tamanho", 68, Bar::SIZES),
            clear: number("dock", "transparencia", 0, Bar::CLEAR),
            hide: flag("dock", "ocultar", false),
            start: flag("dock", "botao_wind", true),
            // Sem áreas de trabalho o botão não teria o que mostrar.
            areas: flag("dock", "botao_areas", false) && flag("areas", "usar", true),
        },
        language: pick(&Language::ALL, text("sistema", "idioma")),
        quick: pick(&Quick::ALL, text("dock", "atalhos")),
        windows: Windows {
            snap: flag("janelas", "encaixar", true),
            maximize: flag("janelas", "maximizar", true),
            offer: flag("janelas", "oferecer_layouts", true),
            gap: number("janelas", "espaco", 0, Windows::GAP),
            use_areas: flag("areas", "usar", true),
            icons: flag("area_de_trabalho", "icones", false),
            icon_size: pick(&IconSize::ALL, text("area_de_trabalho", "tamanho")),
            left_buttons: flag("janelas", "botoes_a_esquerda", false),
            follow: flag("janelas", "foco_segue_o_mouse", false),
        },
        night: Night {
            on: flag("luz_noturna", "ligada", false),
            warmth: number("luz_noturna", "cor", 4000, Night::WARMTH),
            from: number("luz_noturna", "comeco", 19 * 60, 0..=1439),
            to: number("luz_noturna", "fim", 7 * 60, 0..=1439),
        },
        main_monitor: text("monitores", "principal").unwrap_or_default(),
        shots: Shots {
            save: flag("captura", "salvar", true),
            folder: text("captura", "pasta").map(PathBuf::from).filter(|p| p.is_absolute()),
        },
        clips: flag("copiar", "historico", false),
        magnifier: flag("acessibilidade", "lupa", false),
        touch_keys: flag("acessibilidade", "teclado_na_tela", false),
        reader: flag("acessibilidade", "leitor", false),
        mouse_keys: flag("acessibilidade", "mouse_pelo_teclado", false),
    }
}

/// Clima compacto quando ainda não há preferência. Sem cidade, a previsão continua sem acesso à internet.
fn weather_style(kf: &glib::KeyFile) -> Style {
    match kf.string("clima", "estilo") {
        Ok(value) => pick(&Style::ALL, Some(value.to_string())),
        Err(_) => Style::Pill,
    }
}

/// Troca as chaves de versões antigas pelas de agora, sem mudar o que a pessoa vê. Diz se mexeu em algo.
fn upgrade(kf: &glib::KeyFile) -> bool {
    // Até a 0.5, "só a lista" escondia também o relógio e o clima.
    let only_list = kf.boolean("menu", "painel_favoritos") == Ok(false);
    if only_list {
        kf.set_string("menu", "mostrar_favoritos", "false");
        kf.set_string("menu", "relogio", "false");
    }
    if !kf.has_key("clima", "estilo").unwrap_or(false) {
        if only_list {
            kf.set_string("clima", "estilo", "nao");
        } else if let Ok(on) = kf.boolean("clima", "mostrar") {
            kf.set_string("clima", "estilo", if on { "quadro" } else { "nao" });
        }
    }
    // As duas saem, uma sem depender da outra.
    let gone = [kf.remove_key("menu", "painel_favoritos").is_ok(), kf.remove_key("clima", "mostrar").is_ok()];
    gone.contains(&true)
}

/// O que não é gosto, e por isso não volta ao padrão: monitores, teclado, aplicativos fixados e os que abrem junto.
fn kept(group: &str, key: &str) -> bool {
    group.starts_with("monitor")
        || group == "inicio"
        || (group == "teclado e mouse" && ["teclado", "segundo_teclado"].contains(&key))
        // Os atalhos que a pessoa criou são dela, como os favoritos.
        || group.starts_with(crate::keys::OWN)
        // A lista de jogos também.
        || group.starts_with(crate::games::GROUP)
        || ["fixados", "favoritos"].contains(&key)
}

fn backup() -> PathBuf {
    path().with_extension("antes")
}

/// Volta as preferências ao padrão. As de agora ficam em uma cópia, para `undo_reset`.
pub fn reset() -> std::io::Result<()> {
    if path().exists() {
        std::fs::copy(path(), backup())?;
    }
    let old = read();
    let new = glib::KeyFile::new();
    for group in old.groups().iter() {
        for key in old.keys(group).iter().flat_map(|k| k.iter()) {
            if let (true, Ok(value)) = (kept(group, key), old.value(group, key)) {
                new.set_value(group, key, &value);
            }
        }
    }
    new.save_to_file(path()).map_err(std::io::Error::other)
}

pub fn undo_reset() -> std::io::Result<()> {
    std::fs::rename(backup(), path())
}

impl Config {
    pub fn load() -> Self {
        Config(Rc::new(RefCell::new(parse())))
    }

    /// Lê o arquivo de novo, depois de uma mudança feita pelas configurações.
    pub fn reload(&self) {
        *self.0.borrow_mut() = parse();
    }

    pub fn get(&self) -> std::cell::Ref<'_, Data> {
        self.0.borrow()
    }

    pub fn toggle_pinned(&self, id: &str) {
        let list = {
            let mut d = self.0.borrow_mut();
            toggle(&mut d.pinned, id);
            d.pinned.clone()
        };
        save("dock", "fixados", &join(&list));
    }

    /// Move um aplicativo já fixado, sem alterar os demais favoritos.
    pub fn move_pinned(&self, id: &str, anchor: &str, after: bool) -> bool {
        let list = {
            let mut data = self.0.borrow_mut();
            if !move_entry(&mut data.pinned, id, anchor, after) { return false; }
            data.pinned.clone()
        };
        save("dock", "fixados", &join(&list));
        true
    }

    pub fn toggle_favorite(&self, id: &str) {
        let list = {
            let mut d = self.0.borrow_mut();
            toggle(&mut d.favorites, id);
            d.favorites.clone()
        };
        save("menu", "favoritos", &join(&list));
    }

    pub fn set_quiet(&self, on: bool) {
        self.0.borrow_mut().quiet = on;
        save("notificacoes", "nao_perturbe", if on { "true" } else { "false" });
    }

    pub fn set_by_category(&self, on: bool) {
        self.0.borrow_mut().by_category = on;
        save("menu", "ordem", if on { "categoria" } else { "alfabetica" });
    }
}

pub fn join(list: &[String]) -> String {
    list.iter().map(|s| format!("{s};")).collect()
}

fn move_entry(list: &mut Vec<String>, id: &str, anchor: &str, after: bool) -> bool {
    let (Some(from), Some(to)) = (list.iter().position(|i| i == id), list.iter().position(|i| i == anchor)) else { return false; };
    if from == to { return false; }
    let entry = list.remove(from);
    let to = if from < to { to - 1 } else { to };
    list.insert(to + usize::from(after), entry);
    true
}

fn toggle(list: &mut Vec<String>, id: &str) {
    match list.iter().position(|x| x == id) {
        Some(i) => {
            list.remove(i);
        }
        None => list.push(id.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_defaults_to_compact_but_keeps_explicit_choices() {
        let style = |text: &str| {
            let kf = glib::KeyFile::new();
            kf.load_from_data(text, glib::KeyFileFlags::NONE).unwrap();
            upgrade(&kf);
            weather_style(&kf)
        };
        assert_eq!(style("[clima]\n"), Style::Pill);
        assert_eq!(style("[clima]\nestilo=nao\n"), Style::Off);
        assert_eq!(style("[clima]\nestilo=quadro\n"), Style::Card);
        assert_eq!(style("[clima]\nestilo=compacto\n"), Style::Pill);
        assert_eq!(style("[clima]\nmostrar=false\n"), Style::Off);
        assert_eq!(style("[clima]\nmostrar=true\n"), Style::Card);
    }

    #[test]
    fn reorder_pinned_without_duplicates() {
        let mut ids = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert!(move_entry(&mut ids, "a", "c", true));
        assert_eq!(ids, ["b", "c", "a", "d"]);
        assert!(move_entry(&mut ids, "d", "b", false));
        assert_eq!(ids, ["d", "b", "c", "a"]);
        assert!(!move_entry(&mut ids, "unknown", "b", false));
        assert!(!move_entry(&mut ids, "b", "b", true));
    }

    #[test]
    fn old_menu_keys_keep_the_same_look() {
        let after = |text: &str| {
            let kf = glib::KeyFile::new();
            kf.load_from_data(text, glib::KeyFileFlags::NONE).unwrap();
            let changed = upgrade(&kf);
            // Na segunda vez não há mais nada a trocar.
            assert!(!upgrade(&kf));
            let get = |g: &str, k: &str| kf.string(g, k).map(|s| s.to_string()).unwrap_or_default();
            let gone = !kf.has_key("menu", "painel_favoritos").unwrap_or(false) && !kf.has_key("clima", "mostrar").unwrap_or(false);
            assert!(gone);
            (changed, get("menu", "mostrar_favoritos"), get("menu", "relogio"), get("clima", "estilo"))
        };
        let is = |c, f: &str, r: &str, e: &str| (c, f.to_string(), r.to_string(), e.to_string());
        assert_eq!(after("[menu]\nrelogio=true\n"), is(false, "", "true", ""));
        assert_eq!(after("[menu]\npainel_favoritos=false\nrelogio=true\n[clima]\nmostrar=true\n"), is(true, "false", "false", "nao"));
        assert_eq!(after("[menu]\npainel_favoritos=true\nrelogio=false\n[clima]\nmostrar=true\n"), is(true, "", "false", "quadro"));
        assert_eq!(after("[clima]\nmostrar=false\nestilo=compacto\n"), is(true, "", "", "compacto"));
    }
}
