//! Jogos: o que a pessoa escolheu para cada um e como isso chega neles.
//!
//! Nada fica rodando e nenhum arquivo do jogo muda. Quando a Wind abre um aplicativo que está na lista, ele já nasce com
//! a placa de vídeo e o MangoHud escolhidos, e o GameMode recebe o número do processo: quando o jogo fecha, ele mesmo
//! desfaz. Os jogos da Steam seguem as escolhas da Steam. Nos de Windows quem chama o GameMode é o programa que os abre.

use crate::i18n::tr;
use crate::{apps, bus, config, gpu, system};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// "[jogo steam.desktop]" no arquivo de preferências.
pub const GROUP: &str = "jogo ";
/// O que o MangoHud mostra e onde.
pub const HUD: &str = "mangohud";
const ENTRY: &str = "Desktop Entry";
/// Marca dos atalhos que a página Jogos criou para um arquivo solto.
const OWN: &str = "X-Wind-Jogo";

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Game {
    /// O nome do atalho, como "steam.desktop".
    pub id: String,
    /// Endereço da placa de vídeo. Vazio é a que o sistema escolher.
    pub card: String,
    pub hud: bool,
    pub boost: bool,
}

pub fn all() -> Vec<Game> {
    let kf = config::read();
    let groups = kf.groups();
    groups.iter().filter_map(|g| g.strip_prefix(GROUP).map(|id| read(&kf, id))).collect()
}

fn read(kf: &glib::KeyFile, id: &str) -> Game {
    let g = format!("{GROUP}{id}");
    let on = |k: &str| kf.boolean(&g, k).unwrap_or(false);
    Game {
        id: id.into(),
        card: kf.string(&g, "placa").map(|s| s.to_string()).unwrap_or_default(),
        hud: on("mangohud"),
        boost: on("gamemode"),
    }
}

fn find(id: &str) -> Option<Game> {
    let kf = config::read();
    kf.has_group(&format!("{GROUP}{id}")).then(|| read(&kf, id))
}

pub fn save(g: &Game) {
    let group = format!("{GROUP}{}", g.id);
    let word = |on: bool| if on { "true" } else { "false" };
    for (k, v) in [("placa", g.card.as_str()), ("mangohud", word(g.hud)), ("gamemode", word(g.boost))] {
        config::save(&group, k, v);
    }
}

/// Põe um aplicativo na lista, já com a placa mais forte e, se o computador tiver, o GameMode.
pub fn add(info: &gio::AppInfo) -> Result<Game, String> {
    let how = How::of(info).ok_or_else(|| tr("Não deu certo.").to_string())?;
    // Um jogo da Steam abre por ela: quem entra na lista é a própria Steam.
    let id = if how.steam && !STEAM.contains(&how.id.as_str()) {
        let found = STEAM.iter().find(|s| apps::find(s).is_some());
        found.ok_or_else(|| tr("Esse jogo abre pela Steam, e não achei a Steam.").to_string())?.to_string()
    } else {
        how.id
    };
    // O nome vira um grupo no arquivo de preferências.
    if id.contains(['[', ']', '\n']) {
        return Err(tr("Não deu certo.").into());
    }
    if let Some(g) = find(&id) {
        return Ok(g);
    }
    let card = gpu::strongest(&gpu::all()).filter(|_| !how.windows).map(|c| c.bus.clone()).unwrap_or_default();
    let g = Game { id, card, hud: false, boost: !how.windows && boost_ready() };
    save(&g);
    Ok(g)
}

/// Tira da lista. Se o atalho foi feito aqui, ele sai junto; o arquivo do jogo fica.
pub fn remove(g: &Game) {
    config::forget(&format!("{GROUP}{}", g.id), None);
    let file = shortcuts().join(&g.id);
    let kf = glib::KeyFile::new();
    if kf.load_from_file(&file, glib::KeyFileFlags::NONE).is_ok() && kf.boolean(ENTRY, OWN) == Ok(true) {
        let _ = std::fs::remove_file(file);
    }
}

fn shortcuts() -> PathBuf {
    glib::user_data_dir().join("applications")
}

/// Cria um atalho no menu para um jogo que é só um arquivo, como um AppImage. Ele já pode ser executado.
pub fn shortcut(file: &Path) -> Result<gio::AppInfo, String> {
    let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let kf = glib::KeyFile::new();
    kf.set_string(ENTRY, "Type", "Application");
    kf.set_string(ENTRY, "Name", name.replace(['_', '-'], " ").trim());
    kf.set_string(ENTRY, "Exec", &apps::quote(&file.to_string_lossy()));
    kf.set_string(ENTRY, "Path", &file.parent().unwrap_or(Path::new("/")).to_string_lossy());
    let picture = ["png", "svg"].iter().map(|e| file.with_extension(e)).find(|p| p.is_file());
    kf.set_string(ENTRY, "Icon", &picture.map_or("applications-games".into(), |p| p.to_string_lossy().into_owned()));
    kf.set_string(ENTRY, "Categories", "Game;");
    kf.set_boolean(ENTRY, OWN, true);
    let dir = shortcuts();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let free = (1..).map(|n| dir.join(format!("wind-jogo-{n}.desktop"))).find(|p| !p.exists()).unwrap_or_default();
    kf.save_to_file(&free).map_err(|e| e.to_string())?;
    gio_unix::DesktopAppInfo::from_filename(&free).map(|d| d.upcast()).ok_or_else(|| {
        let _ = std::fs::remove_file(&free);
        tr("Não deu certo.").into()
    })
}

// De que jeito cada um abre.

const STEAM: [&str; 2] = ["steam.desktop", "com.valvesoftware.Steam.desktop"];

/// Programas que abrem outros jogos. O MangoHud vai só pelo Vulkan: carregado dentro deles, atrapalharia as telas deles.
const LAUNCHERS: [&str; 7] = ["steam", "heroic", "lutris", "bottles", "prismlauncher", "itch", "minigalaxy"];

#[derive(Clone, PartialEq, Debug, Default)]
pub struct How {
    pub id: String,
    /// O nome no Flatpak, para quem vem por ele.
    pub flatpak: Option<String>,
    pub steam: bool,
    /// Aberto pelo "Aplicativos de Windows".
    pub windows: bool,
    launcher: bool,
    /// Instalado só para esta pessoa.
    user: bool,
}

impl How {
    pub fn of(info: &gio::AppInfo) -> Option<Self> {
        let file = apps::file(info)?;
        let id = info.id().map(|i| i.to_string()).unwrap_or_else(|| file.file_name().unwrap_or_default().to_string_lossy().into_owned());
        let kf = glib::KeyFile::new();
        kf.load_from_file(&file, glib::KeyFileFlags::NONE).ok()?;
        let get = |k: &str| kf.string(ENTRY, k).map(|s| s.to_string()).unwrap_or_default();
        Some(Self::read(&id, &get("Exec"), &get("X-Flatpak"), file.starts_with(glib::user_data_dir())))
    }

    fn read(id: &str, exec: &str, flatpak: &str, user: bool) -> Self {
        let low = id.to_lowercase();
        let steam = STEAM.contains(&id) || exec.contains("steam://");
        How {
            id: id.into(),
            flatpak: Some(flatpak.to_string()).filter(|f| !f.is_empty()),
            steam,
            windows: exec.starts_with("windos-windows "),
            launcher: steam || LAUNCHERS.iter().any(|l| low.contains(l)),
            user,
        }
    }

    /// O MangoHud que serve para este jogo já está no computador?
    pub fn hud_ready(&self) -> bool {
        match &self.flatpak {
            Some(app) => layer(app).is_some_and(|(_, there)| there),
            None => system::has("mangohud"),
        }
    }

    /// Baixa o MangoHud que serve para este jogo. O erro vazio quer dizer que a pessoa cancelou.
    pub async fn get_hud(&self) -> Result<(), String> {
        let Some(app) = self.flatpak.clone() else { return system::run(&["instalar", "mangohud"]).await };
        let place = if self.user { "--user" } else { "--system" };
        gio::spawn_blocking(move || {
            let (branch, _) = layer(&app).ok_or_else(|| tr("Não achei de que versão do MangoHud esse aplicativo precisa.").to_string())?;
            let out = Command::new("flatpak")
                .args(["install", place, "-y", "--noninteractive", "flathub", &format!("runtime/{LAYER}//{branch}")])
                .stdin(Stdio::null())
                .output();
            match out {
                Ok(o) if o.status.success() => Ok(()),
                Ok(o) if String::from_utf8_lossy(&o.stderr).contains("not allowed") => Err(String::new()),
                _ => Err(tr("Não consegui baixar. Confira a internet.").into()),
            }
        })
        .await
        .unwrap_or_else(|_| Err(tr("O pedido falhou.").into()))
    }
}

const LAYER: &str = "org.freedesktop.Platform.VulkanLayer.MangoHud";

/// No Flatpak o MangoHud é uma peça à parte, uma para cada base. Diz a versão que serve e se ela já está aqui.
fn layer(app: &str) -> Option<(String, bool)> {
    layer_in(&[glib::user_data_dir().join("flatpak"), "/var/lib/flatpak".into()], app)
}

fn layer_in(roots: &[PathBuf], app: &str) -> Option<(String, bool)> {
    let open = |p: PathBuf| {
        let kf = glib::KeyFile::new();
        kf.load_from_file(p, glib::KeyFileFlags::NONE).ok().map(|_| kf)
    };
    let kf = roots.iter().find_map(|r| open(r.join("app").join(app).join("current/active/metadata")))?;
    let base = kf.string("Application", "runtime").ok()?.to_string();
    let (_, own) = base.rsplit_once('/')?;
    // As bases do GNOME e do KDE dizem de que versão da base comum são feitas.
    let kf = roots.iter().find_map(|r| open(r.join("runtime").join(&base).join("active/metadata")));
    let said = kf.and_then(|k| k.string("Extension org.freedesktop.Platform.VulkanLayer", "version").ok());
    let branch = said.map_or(own.to_string(), |v| v.to_string());
    let arch = base.split('/').nth(1)?;
    let there = roots.iter().any(|r| r.join("runtime").join(LAYER).join(arch).join(&branch).join("active").exists());
    Some((branch, there))
}

// O MangoHud.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Show {
    Basic,
    Rate,
    Full,
    /// O arquivo que a pessoa já tem, feito à mão ou no GOverlay.
    File,
}

impl Show {
    pub const ALL: [(Show, &str, &str); 4] = [
        (Show::Basic, "essencial", "O essencial"),
        (Show::Rate, "quadros", "Só os quadros por segundo"),
        (Show::Full, "completo", "Completo"),
        (Show::File, "arquivo", "O meu arquivo do MangoHud"),
    ];
}

pub const PLACES: [(&str, &str, &str); 4] = [
    ("top-left", "cima-esquerda", "Em cima, à esquerda"),
    ("top-right", "cima-direita", "Em cima, à direita"),
    ("bottom-left", "baixo-esquerda", "Embaixo, à esquerda"),
    ("bottom-right", "baixo-direita", "Embaixo, à direita"),
];

pub const SIZES: [(i32, &str, &str); 3] = [(24, "normal", "Normal"), (18, "pequeno", "Pequeno"), (32, "grande", "Grande")];

pub const LIMITS: [(i32, &str, &str); 9] = [
    (0, "nao", "Sem limite"),
    (30, "30", "30"),
    (40, "40", "40"),
    (60, "60", "60"),
    (75, "75", "75"),
    (90, "90", "90"),
    (120, "120", "120"),
    (144, "144", "144"),
    (165, "165", "165"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hud {
    pub show: Show,
    pub place: &'static str,
    pub size: i32,
    pub limit: i32,
}

impl Hud {
    pub fn read() -> Self {
        let text = |k: &str| config::text(HUD, k);
        // Quem já tem um arquivo próprio continua com ele até escolher outra coisa aqui.
        let show = match text("mostra") {
            None if own_file().is_file() => Show::File,
            t => config::pick(&Show::ALL, t),
        };
        let show = if show == Show::File && !own_file().is_file() { Show::Basic } else { show };
        Hud {
            show,
            place: config::pick(&PLACES, text("lugar")),
            size: config::pick(&SIZES, text("tamanho")),
            limit: config::pick(&LIMITS, text("limite")),
        }
    }

    /// Tudo em uma linha só, que vai no ambiente do jogo: dentro do Flatpak o arquivo da pessoa não apareceria.
    fn line(&self) -> String {
        let what = match self.show {
            Show::File => return one_line(&std::fs::read_to_string(own_file()).unwrap_or_default()),
            Show::Rate => "fps_only",
            Show::Basic => "gpu_stats,gpu_temp,cpu_stats,cpu_temp,vram,ram,fps,frametime=0,frame_timing=0",
            Show::Full => {
                "gpu_stats,gpu_temp,gpu_core_clock,gpu_power,vram,cpu_stats,cpu_temp,cpu_mhz,cpu_power,ram,fps,frametime,frame_timing,gamemode"
            }
        };
        let limit = if self.limit > 0 { format!(",fps_limit={}", self.limit) } else { String::new() };
        format!("{what},position={},font_size={},round_corners=8,background_alpha=0.5{limit}", self.place, self.size)
    }
}

pub fn own_file() -> PathBuf {
    glib::user_config_dir().join("MangoHud/MangoHud.conf")
}

/// O arquivo do MangoHud no formato da variável dele: vírgulas entre as opções, e uma barra antes das que são do valor.
fn one_line(text: &str) -> String {
    let lines = text.lines().map(|l| l.split('#').next().unwrap_or_default().trim()).filter(|l| !l.is_empty());
    let clean = lines.map(|l| match l.split_once('=') {
        Some((k, v)) => format!("{}={}", k.trim(), v.trim().replace(',', "\\,")),
        None => l.to_string(),
    });
    clean.collect::<Vec<_>>().join(",")
}

// Abrir.

/// Um aplicativo da lista pronto para abrir com o que foi escolhido.
pub struct Dressed {
    pub info: gio_unix::DesktopAppInfo,
    pub env: Vec<(&'static str, String)>,
    /// Avisar o GameMode do processo que nascer.
    pub boost: bool,
}

/// `None` para o que não está na lista, que abre como sempre.
pub fn dress(info: &gio::AppInfo) -> Option<Dressed> {
    let file = apps::file(info)?;
    let kf = config::read();
    // A conta barata primeiro: quem não tem jogo nenhum não paga nada.
    if !kf.groups().iter().any(|g| g.starts_with(GROUP)) {
        return None;
    }
    let how = How::of(info)?;
    let known = |id: &str| kf.has_group(&format!("{GROUP}{id}")).then(|| read(&kf, id));
    let game = known(&how.id).or_else(|| how.steam.then(|| STEAM.iter().find_map(|s| known(s))).flatten())?;
    let mut env = Vec::new();
    if let Some(c) = gpu::all().iter().find(|c| !game.card.is_empty() && c.bus == game.card) {
        env = gpu::env(c);
    }
    let hud = game.hud && how.hud_ready();
    if hud {
        let set = Hud::read();
        env.push(("MANGOHUD", "1".into()));
        // Fora de caixas, o MangoHud acha o arquivo da pessoa sozinho e percebe quando ele muda.
        if set.show != Show::File || how.flatpak.is_some() || how.windows {
            env.push(("MANGOHUD_CONFIG", set.line()));
        }
    }
    let own = glib::KeyFile::new();
    own.load_from_file(&file, glib::KeyFileFlags::KEEP_TRANSLATIONS).ok()?;
    let _ = own.remove_key(ENTRY, "DBusActivatable");
    for g in own.groups().iter() {
        if let Ok(exec) = own.string(g, "Exec") {
            own.set_string(g, "Exec", &command(&exec, &how, &env, hud));
        }
    }
    let info = gio_unix::DesktopAppInfo::from_keyfile(&own)?;
    if how.flatpak.is_some() {
        env.clear();
    }
    Some(Dressed { info, env, boost: game.boost && !how.steam && !how.windows })
}

/// O comando do atalho, com o que precisa ir nele. Para o Flatpak vai tudo aqui; para os outros, só a parte do OpenGL.
fn command(exec: &str, how: &How, env: &[(&'static str, String)], hud: bool) -> String {
    if how.flatpak.is_none() {
        // Pelo OpenGL o MangoHud entra por este programa dele. No Vulkan basta o ambiente.
        return if hud && !how.launcher && !how.windows { format!("mangohud {exec}") } else { exec.into() };
    }
    let Some((before, after)) = exec.split_once(" run ") else { return exec.into() };
    let mut all: Vec<(&str, String)> = env.to_vec();
    if hud && !how.launcher {
        all.push(("LD_PRELOAD", "/usr/lib/extensions/vulkan/MangoHud/$LIB/libMangoHud_shim.so".into()));
    }
    let args: String = all.iter().map(|(k, v)| apps::quote(&format!("--env={k}={v}")) + " ").collect();
    format!("{before} run {args}{after}")
}

// O GameMode.

const GAMEMODE: &str = "com.feralinteractive.GameMode";

/// O GameMode está instalado, e a conta desta pessoa pode mudar o desempenho por ele?
pub fn boost_ready() -> bool {
    system::has("gamemoded") && {
        let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
        allowed(&groups, &glib::user_name().to_string_lossy())
    }
}

/// No Debian só quem está no grupo "gamemode" muda o desempenho do processador sem senha.
fn allowed(groups: &str, user: &str) -> bool {
    let line = groups.lines().find_map(|l| l.strip_prefix("gamemode:"));
    line.and_then(|l| l.rsplit(':').next()).is_some_and(|l| l.split(',').any(|u| u == user))
}

/// O GameMode ligado à mão no painel. Quem fica registrado é a própria interface, até a pessoa desligar ou a sessão acabar.
pub async fn hold(on: bool) -> bool {
    let Some(c) = bus::session().await else { return false };
    let (method, flags) = if on { ("RegisterGame", gio::DBusCallFlags::NONE) } else { ("UnregisterGame", gio::DBusCallFlags::NO_AUTO_START) };
    let args = (std::process::id() as i32,).to_variant();
    match c.call_future(Some(GAMEMODE), "/com/feralinteractive/GameMode", GAMEMODE, method, Some(&args), None, flags, 5000).await {
        // Zero é "feito"; negativo é recusa.
        Ok(r) => r.child_value(0).get() == Some(0i32),
        Err(_) => !on,
    }
}

/// O GameMode está ligado agora, por um jogo ou à mão? E é por nós? Só pergunta: se ele não estiver aberto, continua fechado.
pub async fn held() -> (bool, bool) {
    let Some(c) = bus::session().await else { return (false, false) };
    let args = (std::process::id() as i32,).to_variant();
    let flags = gio::DBusCallFlags::NO_AUTO_START;
    let r = c.call_future(Some(GAMEMODE), "/com/feralinteractive/GameMode", GAMEMODE, "QueryStatus", Some(&args), None, flags, 5000).await;
    let now: i32 = r.ok().and_then(|r| r.child_value(0).get()).unwrap_or(0);
    (now > 0, now == 2)
}

/// Pede o desempenho máximo enquanto o processo existir. O GameMode percebe sozinho quando ele fecha.
pub fn boost(pid: u32) {
    if !system::has("gamemoded") {
        return;
    }
    glib::spawn_future_local(async move {
        let Some(c) = bus::session().await else { return };
        let args = (std::process::id() as i32, pid as i32).to_variant();
        // Ele não fica aberto: é este pedido que o abre.
        let (at, flags) = ("/com/feralinteractive/GameMode", gio::DBusCallFlags::NONE);
        let done = c.call_future(Some(GAMEMODE), at, GAMEMODE, "RegisterGameByPID", Some(&args), None, flags, 5000);
        if let Err(e) = done.await {
            eprintln!("wind-shell: GameMode: {e}");
        }
    });
}

thread_local! {
    static WAITING: Cell<bool> = const { Cell::new(false) };
    static SEEN: RefCell<HashSet<u32>> = RefCell::default();
}

/// A Steam abre os jogos por conta própria. Quando surge uma janela, e só com o GameMode ligado nela, procura os jogos
/// que ela abriu e avisa o GameMode de cada um.
pub fn window_opened() {
    if WAITING.get() || !STEAM.iter().any(|s| config::text(&format!("{GROUP}{s}"), "gamemode").as_deref() == Some("true")) {
        return;
    }
    WAITING.set(true);
    glib::spawn_future_local(async {
        glib::timeout_future(std::time::Duration::from_millis(800)).await;
        WAITING.set(false);
        let now = gio::spawn_blocking(|| steam_games(Path::new("/proc"))).await.unwrap_or_default();
        let new: Vec<u32> = SEEN.with_borrow_mut(|seen| {
            seen.retain(|p| now.contains(p));
            now.into_iter().filter(|p| seen.insert(*p)).collect()
        });
        new.into_iter().for_each(boost);
    });
}

/// A Steam abre cada jogo dentro de um processo "reaper SteamLaunch AppId=620 -- …", que dura o mesmo que ele.
fn steam_games(proc: &Path) -> Vec<u32> {
    let all = std::fs::read_dir(proc).into_iter().flatten().flatten();
    all.filter_map(|d| {
        let pid = d.file_name().to_str()?.parse().ok()?;
        let line = std::fs::read(d.path().join("cmdline")).ok()?;
        let mut words = line.split(|b| *b == 0);
        (words.next()?.ends_with(b"/reaper") && words.next()? == b"SteamLaunch").then_some(pid)
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_how_each_one_opens() {
        let steam = How::read("steam.desktop", "/usr/games/steam %U", "", false);
        assert!(steam.steam && steam.launcher && !steam.windows);
        assert!(How::read("Portal 2.desktop", "steam steam://rungameid/620", "", true).steam);
        assert!(How::read("windos-x.desktop", "windos-windows executar abc 1", "", true).windows);
        let f = How::read("com.heroicgameslauncher.hgl.desktop", "/usr/bin/flatpak run x", "com.heroicgameslauncher.hgl", false);
        assert!(f.launcher && !f.steam && f.flatpak.is_some());
    }

    #[test]
    fn the_command_keeps_what_it_had() {
        let env = vec![("MANGOHUD", "1".to_string()), ("MANGOHUD_CONFIG", "time_format=%H:%M".to_string())];
        let game = How::read("x.desktop", "", "org.x.Jogo", false);
        let out = command("/usr/bin/flatpak run --branch=stable org.x.Jogo @@u %U @@", &game, &env, true);
        let args = glib::shell_parse_argv(&out).unwrap();
        let args: Vec<&str> = args.iter().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(args[..4], ["/usr/bin/flatpak", "run", "--env=MANGOHUD=1", "--env=MANGOHUD_CONFIG=time_format=%%H:%%M"]);
        assert_eq!(args[4], "--env=LD_PRELOAD=/usr/lib/extensions/vulkan/MangoHud/$LIB/libMangoHud_shim.so");
        assert_eq!(args[5..], ["--branch=stable", "org.x.Jogo", "@@u", "%U", "@@"]);
        // Fora do Flatpak, o ambiente vai por fora do comando.
        let (own, steam) = (How::read("x.desktop", "", "", false), How::read("steam.desktop", "", "", false));
        assert_eq!(command("0ad %u", &own, &env, true), "mangohud 0ad %u");
        assert_eq!(command("0ad %u", &own, &env, false), "0ad %u");
        assert_eq!(command("steam %U", &steam, &env, true), "steam %U");
    }

    #[test]
    fn the_file_of_the_person_fits_in_one_line() {
        assert_eq!(
            one_line("# meu\nfps\n\ngpu_load_value = 60,90 # cores\n  position=top-right\n"),
            "fps,gpu_load_value=60\\,90,position=top-right"
        );
        let hud = Hud { show: Show::Rate, place: "top-right", size: 18, limit: 60 };
        assert_eq!(hud.line(), "fps_only,position=top-right,font_size=18,round_corners=8,background_alpha=0.5,fps_limit=60");
    }

    #[test]
    fn finds_the_flatpak_piece() {
        let root = std::env::temp_dir().join(format!("wind-camada-{}", std::process::id()));
        let put = |p: &str, text: &str| {
            std::fs::create_dir_all(root.join(p).parent().unwrap()).unwrap();
            std::fs::write(root.join(p), text).unwrap();
        };
        put("app/org.x.A/current/active/metadata", "[Application]\nruntime=org.gnome.Platform/x86_64/50\n");
        put("runtime/org.gnome.Platform/x86_64/50/active/metadata", "[Extension org.freedesktop.Platform.VulkanLayer]\nversion=26.08\n");
        put("app/org.x.B/current/active/metadata", "[Application]\nruntime=org.freedesktop.Platform/x86_64/25.08\n");
        put(&format!("runtime/{LAYER}/x86_64/25.08/active/metadata"), "");
        let roots = [root.clone()];
        assert_eq!(layer_in(&roots, "org.x.A"), Some(("26.08".into(), false)));
        assert_eq!(layer_in(&roots, "org.x.B"), Some(("25.08".into(), true)));
        assert_eq!(layer_in(&roots, "org.x.C"), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn who_may_use_gamemode() {
        let groups = "root:x:0:\ngamemode:x:980:ana,bia\nvideo:x:44:caio\n";
        assert!(allowed(groups, "bia") && !allowed(groups, "caio") && !allowed("", "ana"));
    }

    #[test]
    fn finds_the_games_steam_opened() {
        let dir = std::env::temp_dir().join(format!("wind-proc-{}", std::process::id()));
        for (pid, line) in [
            ("10", "/home/x/.steam/ubuntu12_32/reaper\0SteamLaunch\0AppId=620\0--\0"),
            ("11", "/usr/bin/steam\0"),
            ("12", "grep\0SteamLaunch\0"),
            ("self", "/x/reaper\0SteamLaunch\0"),
        ] {
            std::fs::create_dir_all(dir.join(pid)).unwrap();
            std::fs::write(dir.join(pid).join("cmdline"), line).unwrap();
        }
        assert_eq!(steam_games(&dir), [10]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
