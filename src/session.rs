//! Arquivos da sessão que dependem das preferências: configuração do compositor e do tema dos aplicativos.
//!
//! Ficam em `$XDG_RUNTIME_DIR/wind` e somem ao sair. Nada é escrito nas preferências do GNOME.

use crate::colors::{self, Accent, Theme};
use crate::config::{self, Config, Input, Look, Windows};
use crate::i18n::tr;
use gtk::glib;
use std::io;
use std::path::{Path, PathBuf};

const SCHEMES: [&str; 2] = ["claro", "escuro"];

/// Pasta da sessão. Dentro de uma janela é outra, para não mexer na sessão de verdade.
fn dir() -> PathBuf {
    let name = if std::env::var_os("WIND_NESTED").is_some() { "wind-janela" } else { "wind" };
    glib::user_runtime_dir().join(name)
}

/// Verdadeiro só na primeira vez em cada sessão.
pub fn first_time() -> bool {
    std::fs::File::options().write(true).create_new(true).open(dir().join("iniciada")).is_ok()
}

/// Escreve a configuração antes de o compositor abrir (`wind-session`).
pub fn prepare() -> glib::ExitCode {
    let _ = std::fs::remove_file(dir().join("iniciada"));
    match write(&Config::load()) {
        Ok(_) => {
            println!("{}", dir().display());
            glib::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("wind-shell: não consegui preparar a sessão: {e}");
            glib::ExitCode::FAILURE
        }
    }
}

/// Atualiza os arquivos com a sessão aberta. O compositor só é avisado se algo dele mudou.
pub fn update(config: &Config) {
    match write(config) {
        Ok(true) => {
            if let Some(pid) = std::env::var("LABWC_PID").ok().and_then(|p| p.parse::<i32>().ok()).filter(|p| *p > 1) {
                unsafe { libc::kill(pid, libc::SIGHUP) };
            }
        }
        Ok(false) => {}
        Err(e) => eprintln!("wind-shell: não consegui atualizar a sessão: {e}"),
    }
}

/// Diz se algum arquivo do compositor mudou.
fn write(config: &Config) -> io::Result<bool> {
    use std::os::unix::fs::DirBuilderExt;
    let d = config.get();
    let (root, labwc) = (dir(), dir().join("labwc"));
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&labwc)?;

    // A configuração da pessoa, se ela tiver uma, ou a da Wind.
    let own = glib::user_config_dir().join("wind/labwc");
    let base = if own.join("rc.xml").is_file() { own } else { config::data_file("labwc") };
    let read = |name: &str| std::fs::read_to_string(base.join(name)).unwrap_or_default();

    let frame = match d.look.theme {
        Theme::Light => "molduras/claro",
        Theme::Dark { black: false } => "molduras/escuro",
        Theme::Dark { black: true } => "",
    };
    let frame = if frame.is_empty() { String::new() } else { std::fs::read_to_string(config::data_file(frame))? };
    let accent = colors::hex(d.look.accent.rgb(d.look.theme.is_dark()));
    let frame = format!(
        "{frame}\nosd.window-switcher.style-thumbnail.item.active.border.color: {accent}\n\
         snapping.overlay.edge.bg.color: {accent}40\nsnapping.overlay.region.bg.color: {accent}40\n{}",
        read("themerc-override")
    );
    // Os botões das janelas são figuras prontas, uma para cada fundo.
    let rc = read("rc.xml");
    let rc = if d.look.theme.is_dark() { rc } else { rc.replace("<name>Wind</name>", "<name>Wind-claro</name>") };
    let keyboard = keyboard(&d.input, &std::fs::read_to_string("/etc/default/keyboard").unwrap_or_default());
    let mut changed = false;
    for (name, text) in [
        ("rc.xml", insert(&rc, &(windows(&d.windows) + &font(&d.look) + &magnifier(d.magnifier) + &libinput(&d.input)))),
        ("themerc-override", frame),
        ("environment", format!("{keyboard}{}", read("environment"))),
        ("menu.xml", menu(read("menu.xml"))),
        ("autostart", read("autostart")),
        ("shutdown", read("shutdown")),
    ] {
        changed |= put(&labwc.join(name), &text)?;
    }
    // Vale para os aplicativos abertos daqui em diante. Os que ouvem o portal mudam na hora.
    let own = letters(&root, &d.look);
    let base = dconf(d.look.theme, d.look.accent, |f| config::data_file(f).to_string_lossy().into_owned());
    put(&root.join("dconf-profile"), &base.replacen("user-db:user\n", &format!("user-db:user\n{own}"), 1))?;
    Ok(changed)
}

/// Grava só se for diferente, e de uma vez: ninguém lê um arquivo pela metade.
fn put(path: &Path, text: &str) -> io::Result<bool> {
    if std::fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(false);
    }
    let new = path.with_extension("novo");
    std::fs::write(&new, text)?;
    std::fs::rename(new, path)?;
    Ok(true)
}

/// Põe `block` logo no começo da configuração, para o que vier depois no arquivo valer mais.
fn insert(xml: &str, block: &str) -> String {
    let at = xml.find("<labwc_config").and_then(|i| xml[i..].find('>').map(|j| i + j + 1));
    match at {
        Some(at) => format!("{}\n{block}{}", &xml[..at], &xml[at..]),
        None => xml.into(),
    }
}

/// Os menus de botão direito da Wind no idioma da pessoa. Os que ela mesma escreveu ficam como estão.
fn menu(xml: String) -> String {
    const LABELS: [&str; 9] = [
        "Minimizar",
        "Maximizar",
        "Tela cheia",
        "Sempre no topo",
        "Fechar",
        "Menu iniciar",
        "Painel do sistema",
        "Configurações",
        "Capturar tela",
    ];
    LABELS.iter().fold(xml, |x, l| x.replace(&format!("label=\"{l}\""), &format!("label=\"{}\"", tr(l))))
}

/// Encaixe, espaço entre janelas e quantidade de áreas de trabalho.
fn windows(w: &Windows) -> String {
    let yes = |b: bool| if b { "yes" } else { "no" };
    // Distância da borda que já vale como encaixe. Com 0 o compositor desliga o encaixe.
    let range = if w.snap { 10 } else { 0 };
    format!(
        "  <core><gap>{}</gap></core>\n  <snapping><range inner=\"{range}\" outer=\"{range}\" /><topMaximize>{}</topMaximize></snapping>\n  \
         <desktops number=\"{}\" prefix=\"{}\" popupTime=\"700\" />\n",
        w.gap,
        yes(w.maximize),
        w.count(),
        tr("Área")
    )
}

/// Letra dos títulos das janelas e dos menus do compositor.
fn font(look: &Look) -> String {
    let name = if look.font.is_empty() { config::FONT } else { &look.font };
    let size = (11.0 * look.text as f64 / 100.0).round();
    format!("  <theme><font><name>{name}</name><size>{size}</size><weight>medium</weight></font></theme>\n")
}

/// A lupa é do próprio compositor. Desligada, os atalhos nem existem.
fn magnifier(on: bool) -> String {
    if !on {
        return String::new();
    }
    let key = |keys: &str, action: &str| format!("    <keybind key=\"{keys}\"><action name=\"{action}\" /></keybind>\n");
    let zoom = [("W-equal", "ZoomIn"), ("W-plus", "ZoomIn"), ("W-KP_Add", "ZoomIn"), ("W-minus", "ZoomOut"), ("W-KP_Subtract", "ZoomOut")];
    let keys: String = zoom.iter().map(|(k, a)| key(k, a)).collect();
    format!(
        "  <magnifier><width>-1</width><height>-1</height><initScale>1.5</initScale><increment>0.5</increment><useFilter>yes</useFilter></magnifier>\n  \
         <keyboard>\n{keys}{}  </keyboard>\n",
        key("W-0", "ToggleMagnify")
    )
}

fn libinput(i: &Input) -> String {
    let yes = |b: bool| if b { "yes" } else { "no" };
    let device = |kind: &str, speed: f64, natural: bool, more: &str| {
        // Valores padrão ficam com o próprio aparelho.
        let speed = if speed == 0.0 { String::new() } else { format!("<pointerSpeed>{speed:.2}</pointerSpeed>") };
        format!(
            "    <device category=\"{kind}\"><naturalScroll>{}</naturalScroll><leftHanded>{}</leftHanded>{speed}{more}</device>\n",
            yes(natural),
            yes(i.left_handed)
        )
    };
    let profile = if i.mouse_acceleration { "" } else { "<accelProfile>flat</accelProfile>" };
    format!(
        "  <libinput>\n{}{}  </libinput>\n",
        device("default", i.mouse_speed, i.natural_mouse, profile),
        device("touchpad", i.touchpad_speed, i.natural_touchpad, &format!("<tap>{}</tap>", yes(i.tap))),
    )
}

/// O teclado escolhido ou, sem escolha, o do sistema.
fn keyboard(i: &Input, system: &str) -> String {
    let of = |key: &str| {
        let line = system.lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='));
        line.unwrap_or_default().trim_matches(['"', '\'', ' ']).to_string()
    };
    let (mut layout, mut variant) = (of("XKBLAYOUT"), of("XKBVARIANT"));
    if let Some(own) = &i.layout {
        (layout, variant) = split_layout(own);
    }
    if layout.is_empty() {
        return String::new();
    }
    format!(
        "XKB_DEFAULT_LAYOUT={layout}\nXKB_DEFAULT_VARIANT={variant}\nXKB_DEFAULT_MODEL={}\nXKB_DEFAULT_OPTIONS={}\n",
        of("XKBMODEL"),
        of("XKBOPTIONS")
    )
}

/// "us(intl)" vira ("us", "intl").
fn split_layout(name: &str) -> (String, String) {
    match name.split_once('(') {
        Some((l, v)) => (l.into(), v.trim_end_matches(')').into()),
        None => (name.into(), String::new()),
    }
}

/// Teclado do sistema no mesmo formato, para as configurações.
pub fn system_layout() -> Option<String> {
    let text = keyboard(&Input::default(), &std::fs::read_to_string("/etc/default/keyboard").ok()?);
    let of = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)).unwrap_or_default();
    let (layout, variant) = (of("XKB_DEFAULT_LAYOUT="), of("XKB_DEFAULT_VARIANT="));
    match (layout, variant) {
        ("", _) => None,
        (l, "") => Some(l.into()),
        (l, v) => Some(format!("{l}({v})")),
    }
}

/// Letra, tamanho do texto e acessibilidade para os aplicativos, quando a pessoa mudou algo. Devolve a linha do perfil.
fn letters(root: &Path, look: &Look) -> String {
    let dir = root.join("texto");
    let file = root.join("dconf-texto");
    let _ = std::fs::remove_dir_all(&dir);
    const INTERFACE: &str = "org/gnome/desktop/interface";
    let mut keys = Vec::new();
    if look.text != 100 {
        keys.push((INTERFACE, "text-scaling-factor", format!("{:.2}", look.text as f64 / 100.0)));
    }
    if !look.font.is_empty() {
        keys.push((INTERFACE, "font-name", format!("'{} 11'", look.font)));
    }
    if look.still {
        keys.push((INTERFACE, "enable-animations", "false".into()));
    }
    if look.contrast {
        // Os aplicativos GTK 3 só têm contraste em um tema à parte, que já vem com o GTK.
        keys.push((INTERFACE, "gtk-theme", format!("'HighContrast{}'", if look.theme.is_dark() { "Inverse" } else { "" })));
        keys.push(("org/gnome/desktop/a11y/interface", "high-contrast", "true".into()));
    }
    if keys.is_empty() {
        let _ = std::fs::remove_file(file);
        return String::new();
    }
    let mut values = String::new();
    for (i, (group, k, v)) in keys.iter().enumerate() {
        if i == 0 || keys[i - 1].0 != *group {
            values += &format!("[{group}]\n");
        }
        values += &format!("{k}={v}\n");
    }
    let locks: String = keys.iter().map(|(group, k, _)| format!("/{group}/{k}\n")).collect();
    let made = (|| {
        std::fs::create_dir_all(dir.join("locks"))?;
        std::fs::write(dir.join("wind"), values)?;
        std::fs::write(dir.join("locks/wind"), locks)?;
        std::process::Command::new("dconf").arg("compile").arg(&file).arg(&dir).status()
    })();
    let _ = std::fs::remove_dir_all(&dir);
    match made {
        Ok(s) if s.success() => format!("file-db:{}\n", file.display()),
        r => {
            eprintln!("wind-shell: não consegui passar a letra para os aplicativos: {r:?}");
            String::new()
        }
    }
}

/// O que é da pessoa vem primeiro. Tema e cor da Wind são travados: valem só aqui, sem mudar o GNOME dela.
fn dconf(theme: Theme, accent: Accent, file: impl Fn(&str) -> String) -> String {
    let scheme = SCHEMES[theme.is_dark() as usize];
    let mut out = format!("user-db:user\nfile-db:{}\n", file(&format!("dconf/{scheme}-{}", accent.gnome)));
    // Aplicativos GTK 3 só entendem o nome de um tema instalado.
    if let Some(t) = accent.gtk3(theme.is_dark()).iter().find(|t| Path::new("/usr/share/themes").join(t).join("gtk-3.0").is_dir()) {
        out += &format!("file-db:{}\n", file(&format!("dconf/gtk-{t}")));
    }
    out + &format!("file-db:{}\nfile-db:{}\n", file(&format!("dconf/icones-{}", accent.icons())), file("dconf/padroes"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bloco_entra_no_comeco() {
        assert_eq!(insert("<?xml?>\n<labwc_config>\n<x/></labwc_config>", "B\n"), "<?xml?>\n<labwc_config>\nB\n\n<x/></labwc_config>");
        assert_eq!(insert("quebrado", "B"), "quebrado");
    }

    #[test]
    fn teclado_da_pessoa_vale_mais() {
        let system = "XKBMODEL=\"pc105\"\nXKBLAYOUT=\"br\"\nXKBVARIANT=\"\"\n";
        assert!(keyboard(&Input::default(), system).starts_with("XKB_DEFAULT_LAYOUT=br\nXKB_DEFAULT_VARIANT=\n"));
        let mine = Input { layout: Some("us(intl)".into()), ..Default::default() };
        assert!(keyboard(&mine, system).starts_with("XKB_DEFAULT_LAYOUT=us\nXKB_DEFAULT_VARIANT=intl\nXKB_DEFAULT_MODEL=pc105\n"));
        assert_eq!(keyboard(&Input::default(), ""), "");
    }

    #[test]
    fn mouse_so_muda_o_que_foi_pedido() {
        let i = Input { mouse_acceleration: true, ..Default::default() };
        assert!(!libinput(&i).contains("pointerSpeed") && !libinput(&i).contains("accelProfile"));
        let i = Input { mouse_speed: -0.5, ..Default::default() };
        assert!(libinput(&i).contains("<pointerSpeed>-0.50</pointerSpeed><accelProfile>flat</accelProfile>"));
    }
}
