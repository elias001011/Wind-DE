//! Atalhos do teclado: os da Wind, que a pessoa pode trocar, e os que ela cria.
//!
//! O que cada atalho faz continua escrito só em `data/labwc/rc.xml`. Aqui fica o nome de cada um e o que a pessoa
//! mudou, e a troca é feita na cópia do arquivo que vai para o compositor.

use crate::i18n::tr;
use gtk::{gdk, glib};

/// Um atalho da Wind que pode ser trocado. As combinações são as do `rc.xml`, no formato do labwc.
#[derive(Debug)]
pub struct Key {
    pub id: &'static str,
    pub title: &'static str,
    pub normal: &'static [&'static str],
}

const fn key(id: &'static str, title: &'static str, normal: &'static [&'static str]) -> Key {
    Key { id, title, normal }
}

pub const GROUPS: [(&str, &[Key]); 4] = [
    (
        "Sistema",
        &[
            key("painel", "Painel do sistema", &["W-a"]),
            key("notificacoes", "Notificações", &["W-n"]),
            key("configuracoes", "Configurações", &["W-i"]),
            key("arquivos", "Arquivos", &["W-e"]),
            key("bloquear", "Bloquear a tela", &["W-l"]),
            key("terminal", "Terminal", &["C-A-t"]),
            key("monitor", "Monitor do sistema", &["C-S-Escape"]),
            key("copiar", "Histórico do copiar e colar", &["W-v"]),
            key("dock", "Dock pelo teclado", &["W-t"]),
            key("ilha", "Ilha e bandeja pelo teclado", &["W-b"]),
            key("rapidos", "Botão de atalhos", &["W-s"]),
            key("mouse", "Mouse pelo teclado", &["W-m"]),
            key("leitor", "Leitor de tela", &["W-A-s"]),
        ],
    ),
    (
        "Capturar",
        &[
            key("tela", "Foto ou vídeo da tela", &["Print"]),
            key("area", "Foto ou vídeo de uma área", &["W-S-s", "S-Print"]),
            key("agora", "Foto da tela inteira, na hora", &["C-Print"]),
        ],
    ),
    (
        "Janelas",
        &[
            key("fechar", "Fechar a janela", &["W-q", "A-F4"]),
            key("cheia", "Tela cheia", &["W-f"]),
            key("maximizar", "Maximizar", &["W-Up"]),
            key("restaurar", "Restaurar o tamanho", &["W-Down"]),
            key("esquerda", "Encaixar à esquerda", &["W-Left"]),
            key("direita", "Encaixar à direita", &["W-Right"]),
            key("layouts", "Layouts de janela", &["W-z"]),
            key("mostrar", "Mostrar a área de trabalho", &["W-d"]),
        ],
    ),
    (
        "Áreas de trabalho",
        &[
            key("areas", "Ver todas as áreas", &["W-Tab"]),
            key("anterior", "Área anterior", &["W-C-Left"]),
            key("proxima", "Próxima área", &["W-C-Right"]),
            key("levar-anterior", "Levar a janela para a área anterior", &["W-S-Left"]),
            key("levar-proxima", "Levar a janela para a próxima área", &["W-S-Right"]),
        ],
    ),
];

const PRINT: &str = "Print";
const CTRL_PRINT: &str = "C-Print";
/// Sem atalho.
pub const NONE: &str = "nenhum";
/// Grupo do `wind.conf` com o que mudou nos da Wind.
pub const GROUP: &str = "atalhos";
/// Começo do nome do grupo de cada atalho criado pela pessoa: "atalho 1", "atalho 2"…
pub const OWN: &str = "atalho ";

#[derive(Clone, PartialEq, Debug)]
pub enum Run {
    /// Nome do arquivo `.desktop`.
    App(String),
    Command(String),
}

/// Um atalho criado pela pessoa.
#[derive(Clone, PartialEq, Debug)]
pub struct Own {
    /// Grupo dele no `wind.conf`.
    pub group: String,
    pub keys: String,
    pub run: Run,
    /// Nome e ícone que a pessoa deu a um comando. Um aplicativo usa os dele.
    pub name: Option<String>,
    pub icon: Option<String>,
    /// Aparece no botão de atalhos.
    pub quick: bool,
}

/// Ícones para um comando. O primeiro é o de quem não escolheu nenhum.
pub const ICONS: [&str; 16] = [
    "terminal", "star", "gamepad", "video", "camera", "music", "folder", "globe", "mail", "monitor", "sun", "moon", "download", "restart",
    "lock", "power",
];

impl Own {
    /// O ícone de um comando. O nome vem de um arquivo: só vale um dos nossos.
    pub fn icon(&self) -> &'static str {
        ICONS.iter().find(|i| Some(**i) == self.icon.as_deref()).unwrap_or(&ICONS[0])
    }
}

/// O que a pessoa mudou e criou.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Keys {
    pub changed: Vec<(String, String)>,
    pub own: Vec<Own>,
}

/// Quem já usa uma combinação.
#[derive(Clone, PartialEq, Debug)]
pub enum User {
    Wind(&'static str),
    Own(usize),
    /// Existe, mas não dá para trocar.
    Fixed,
}

pub fn all() -> impl Iterator<Item = &'static Key> {
    GROUPS.iter().flat_map(|(_, keys)| keys.iter())
}

fn known(id: &str) -> Option<&'static Key> {
    all().find(|k| k.id == id)
}

/// Só o que pode aparecer em uma combinação: o valor vai para a configuração do compositor.
pub fn valid(combo: &str) -> bool {
    !combo.is_empty() && combo.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

impl Keys {
    pub fn read(file: &glib::KeyFile) -> Self {
        let text = |g: &str, k: &str| file.string(g, k).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let combo = |g: &str, k: &str| text(g, k).filter(|c| valid(c));
        let changed = all().filter_map(|k| Some((k.id.to_string(), combo(GROUP, k.id)?))).collect();
        let mut own: Vec<Own> = Vec::new();
        for group in file.groups().iter().filter(|g| g.starts_with(OWN)) {
            let run = text(group, "aplicativo").map(Run::App).or_else(|| text(group, "comando").map(Run::Command));
            if let Some(run) = run {
                own.push(Own {
                    group: group.to_string(),
                    keys: combo(group, "teclas").unwrap_or(NONE.into()),
                    run,
                    name: text(group, "nome"),
                    icon: text(group, "icone"),
                    quick: text(group, "no_botao").as_deref() == Some("true"),
                });
            }
        }
        Keys { changed, own }
    }

    pub fn is_changed(&self, id: &str) -> bool {
        self.changed.iter().any(|(i, _)| i == id)
    }

    /// As combinações de um atalho da Wind agora. O que a pessoa escolheu passa na frente de um padrão igual.
    pub fn of(&self, id: &str) -> Vec<&str> {
        if let Some((_, c)) = self.changed.iter().find(|(i, _)| i == id) {
            return if c == NONE { vec![] } else { vec![c] };
        }
        let chosen = |c: &str| self.changed.iter().map(|(_, k)| k).chain(self.own.iter().map(|o| &o.keys)).any(|k| same(k, c));
        known(id).map_or(vec![], |k| k.normal.iter().copied().filter(|c| !chosen(c)).collect())
    }

    /// A primeira combinação, como a pessoa lê, para as frases que falam dela.
    pub fn shown(&self, id: &str) -> Option<String> {
        self.of(id).first().map(|c| label(c))
    }

    /// Todas as combinações de um atalho, para a lista.
    pub fn text(&self, id: &str) -> String {
        let all: Vec<String> = self.of(id).iter().map(|c| label(c)).collect();
        if all.is_empty() { tr("Nenhum").into() } else { all.join(&format!(" {} ", tr("ou"))) }
    }

    /// Quem usa `combo`. `rc` é o arquivo da Wind, de onde saem os atalhos que não mudam; `taken` são os de outras funções.
    pub fn user(&self, combo: &str, rc: &str, taken: &[&str]) -> Option<User> {
        if let Some(k) = all().find(|k| self.of(k.id).iter().any(|c| same(c, combo))) {
            return Some(User::Wind(k.id));
        }
        if let Some(i) = self.own.iter().position(|o| same(&o.keys, combo)) {
            return Some(User::Own(i));
        }
        let default = |c: &str| all().any(|k| k.normal.iter().any(|n| same(n, c)));
        let fixed = rc.lines().filter_map(combo_of).any(|c| same(c, combo) && !default(c));
        (fixed || taken.iter().any(|c| same(c, combo))).then_some(User::Fixed)
    }

    /// O arquivo da Wind com as trocas, e as linhas novas que entram no começo dele.
    pub fn apply(&self, rc: &str) -> (String, String) {
        let mut out = String::with_capacity(rc.len());
        let mut new = String::new();
        for line in rc.split_inclusive('\n') {
            let Some(combo) = combo_of(line) else {
                out += line;
                continue;
            };
            let Some(k) = all().find(|k| k.normal.contains(&combo)) else {
                out += line;
                continue;
            };
            let now = self.of(k.id);
            if now.contains(&combo) {
                out += line;
            } else if k.normal[0] == combo
                && let (true, Some(c)) = (self.is_changed(k.id), now.first())
                && !k.normal.contains(c)
            {
                new += &line.replacen(&format!("key=\"{combo}\""), &format!("key=\"{c}\""), 1);
            }
        }
        (out, new)
    }

    /// A tecla Print tira a foto na hora, ou abre a barra de captura? `None` se ela ficou com outra coisa.
    pub fn print_shoots(&self) -> Option<bool> {
        let has = |id: &str| self.of(id).iter().any(|c| same(c, PRINT));
        if has("agora") { Some(true) } else { has("tela").then_some(false) }
    }

    /// O que gravar para a tecla Print tirar a foto na hora, ou voltar a abrir a barra: grupo, chave e valor. Sem
    /// valor, volta ao de fábrica. A outra opção fica em Ctrl + Print, se ninguém usa essa.
    pub fn print_plan(&self, shoots: bool) -> Vec<(String, &'static str, Option<&'static str>)> {
        const PAIR: [&str; 2] = ["tela", "agora"];
        let mut out = Vec::new();
        for k in all().filter(|k| !PAIR.contains(&k.id) && self.of(k.id).iter().any(|c| same(c, PRINT))) {
            out.push((GROUP.to_string(), k.id, Some(NONE)));
        }
        for o in self.own.iter().filter(|o| same(&o.keys, PRINT)) {
            out.push((o.group.clone(), "teclas", Some(NONE)));
        }
        let others = all().filter(|k| !PAIR.contains(&k.id)).flat_map(|k| self.of(k.id));
        let taken = others.chain(self.own.iter().map(|o| &o.keys[..])).any(|c| same(c, CTRL_PRINT));
        let second = if taken { NONE } else { CTRL_PRINT };
        let (tela, agora) = if shoots { (Some(second), Some(PRINT)) } else { (None, taken.then_some(NONE)) };
        out.extend([(GROUP.to_string(), PAIR[0], tela), (GROUP.to_string(), PAIR[1], agora)]);
        out
    }

    /// As linhas dos atalhos criados pela pessoa.
    pub fn own_lines(&self) -> String {
        let line = |o: &Own| {
            let command = match &o.run {
                Run::App(id) => format!("wind-shell abrir {}", quote(id)),
                // O compositor não usa um interpretador; com ele valem "&&", "|" e "~".
                Run::Command(c) => format!("sh -c {}", quote(c)),
            };
            let command = glib::markup_escape_text(&command);
            format!("    <keybind key=\"{}\"><action name=\"Execute\" command=\"{command}\" /></keybind>\n", o.keys)
        };
        self.own.iter().filter(|o| o.keys != NONE).map(line).collect()
    }

    /// Um nome de grupo livre para um atalho novo.
    pub fn free_group(&self) -> String {
        (1..).map(|n| format!("{OWN}{n}")).find(|g| self.own.iter().all(|o| o.group != *g)).unwrap_or_default()
    }
}

fn quote(text: &str) -> String {
    glib::shell_quote(text).to_string_lossy().into_owned()
}

/// Os da lupa só existem com ela ligada.
pub const ZOOM: [(&str, &str); 6] = [
    ("W-equal", "ZoomIn"),
    ("W-plus", "ZoomIn"),
    ("W-KP_Add", "ZoomIn"),
    ("W-minus", "ZoomOut"),
    ("W-KP_Subtract", "ZoomOut"),
    ("W-0", "ToggleMagnify"),
];

/// A combinação de uma linha `<keybind key="…">`.
fn combo_of(line: &str) -> Option<&str> {
    let line = line.trim_start().strip_prefix("<keybind ")?;
    let (_, rest) = line.split_once("key=\"")?;
    Some(rest.split_once('"')?.0)
}

/// Sem nenhum atalho, menos as teclas de volume e brilho: enquanto a pessoa aperta a combinação nova, ela precisa
/// chegar à janela. Um arquivo sem atalho nenhum faria o compositor usar os dele.
pub fn paused(rc: &str) -> String {
    rc.split_inclusive('\n').filter(|l| combo_of(l).is_none_or(|c| c.starts_with("XF86"))).collect()
}

/// "W-S-s" em partes: os modificadores e a tecla.
fn parts(combo: &str) -> (Vec<char>, &str) {
    let (mut mods, mut rest) = (Vec::new(), combo);
    while let Some((m, r)) = rest.split_once('-').filter(|(m, r)| m.len() == 1 && "WCAS".contains(m) && !r.is_empty()) {
        mods.extend(m.chars());
        rest = r;
    }
    mods.sort_unstable();
    (mods, rest)
}

/// A mesma combinação, em qualquer ordem e sem contar maiúsculas.
pub fn same(a: &str, b: &str) -> bool {
    let ((am, ak), (bm, bk)) = (parts(a), parts(b));
    am == bm && ak.eq_ignore_ascii_case(bk)
}

/// Como a pessoa lê: "Super + Shift + S".
pub fn label(combo: &str) -> String {
    if combo == NONE {
        return tr("Nenhum").into();
    }
    let (mods, key) = parts(combo);
    let named = [('W', "Super"), ('C', "Ctrl"), ('A', "Alt"), ('S', "Shift")];
    let mut out: Vec<String> = named.iter().filter(|(m, _)| mods.contains(m)).map(|(_, n)| n.to_string()).collect();
    out.push(match key {
        "Left" => "←".into(),
        "Right" => "→".into(),
        "Up" => "↑".into(),
        "Down" => "↓".into(),
        "Escape" => "Esc".into(),
        "Return" => "Enter".into(),
        "space" => tr("Espaço").into(),
        "Delete" => "Del".into(),
        "Page_Up" => "Page Up".into(),
        "Page_Down" => "Page Down".into(),
        _ => {
            let char = gdk::Key::from_name(key).and_then(|k| k.to_unicode()).filter(|c| !c.is_control() && !c.is_whitespace());
            match char {
                Some(c) if key.starts_with("KP_") => tf!("{} do teclado numérico", c),
                Some(c) => c.to_uppercase().collect(),
                None => key.replace('_', " "),
            }
        }
    });
    out.join(" + ")
}

/// O que veio do teclado enquanto a pessoa escolhe.
#[derive(PartialEq, Debug)]
pub enum Pressed {
    /// Só um modificador, até agora.
    Waiting,
    /// Uma tecla que, sozinha, os aplicativos precisam receber.
    Alone,
    Combo(String),
}

/// Monta a combinação. `name` é a tecla sem Shift.
pub fn pressed(name: &str, mods: gdk::ModifierType) -> Pressed {
    use gdk::ModifierType as M;
    let modifier =
        ["Shift", "Control", "Alt", "Meta", "Super", "Hyper"].iter().any(|m| name == format!("{m}_L") || name == format!("{m}_R"));
    if modifier || name.starts_with("ISO_") || ["Caps_Lock", "Num_Lock", "Multi_key"].contains(&name) {
        return Pressed::Waiting;
    }
    let mut out = String::new();
    for (m, letter) in [(M::SUPER_MASK, "W-"), (M::CONTROL_MASK, "C-"), (M::ALT_MASK, "A-"), (M::SHIFT_MASK, "S-")] {
        if mods.contains(m) {
            out += letter;
        }
    }
    let function = name.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok());
    let special = function || name.starts_with("XF86") || ["Print", "Pause", "Scroll_Lock"].contains(&name);
    if !special && !mods.intersects(M::SUPER_MASK | M::CONTROL_MASK | M::ALT_MASK) {
        return Pressed::Alone;
    }
    out += name;
    Pressed::Combo(out)
}

/// Combinações que os aplicativos costumam usar por conta própria: Ctrl + C, Alt + F, F5.
pub fn common(combo: &str) -> bool {
    let (mods, key) = parts(combo);
    !mods.contains(&'W') && mods.len() < 2 && !key.starts_with("XF86") && !["Print", "Pause", "Scroll_Lock"].contains(&key)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RC: &str = include_str!("../data/labwc/rc.xml");

    fn changed(list: &[(&str, &str)]) -> Keys {
        Keys { changed: list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), own: vec![] }
    }

    #[test]
    fn todo_atalho_da_lista_esta_no_arquivo_do_compositor() {
        let real: Vec<&str> = RC.lines().filter_map(combo_of).collect();
        for k in all() {
            for c in k.normal {
                assert_eq!(real.iter().filter(|r| *r == c).count(), 1, "{c}");
            }
        }
    }

    #[test]
    fn sem_mudanca_o_arquivo_fica_igual() {
        assert_eq!(Keys::default().apply(RC), (RC.to_string(), String::new()));
    }

    #[test]
    fn troca_leva_a_acao_junto() {
        let (rc, new) = changed(&[("bloquear", "W-C-l"), ("fechar", "W-w"), ("dock", NONE)]).apply(RC);
        for gone in ["\"W-l\"", "\"W-q\"", "\"A-F4\"", "\"W-t\""] {
            assert!(!rc.contains(gone), "{gone}");
        }
        assert_eq!(new.lines().count(), 2);
        assert!(new.contains("key=\"W-C-l\" allowWhenLocked=\"yes\"><action name=\"Execute\" command=\"wind-shell bloquear\""));
        assert!(new.contains("key=\"W-w\"><action name=\"Close\""));
    }

    #[test]
    fn escolhido_tira_de_quem_tinha_por_padrao() {
        let k = changed(&[("arquivos", "W-a")]);
        assert_eq!((k.of("arquivos"), k.of("painel")), (vec!["W-a"], vec![]));
        let (rc, new) = k.apply(RC);
        assert!(
            !rc.contains("wind-shell painel")
                && !rc.contains("wind-shell arquivos")
                && new.contains("key=\"W-a\"")
                && new.contains("wind-shell arquivos")
        );
        // Um dos dois continua.
        let k = changed(&[("arquivos", "W-q")]);
        assert_eq!(k.of("fechar"), ["A-F4"]);
        let (rc, new) = k.apply(RC);
        assert!(rc.contains("\"A-F4\"") && !rc.contains("\"W-q\"") && new.lines().count() == 1);
    }

    #[test]
    fn sabe_quem_ja_usa() {
        let mut k = changed(&[("dock", "W-j")]);
        k.own.push(Own {
            group: "atalho 1".into(),
            keys: "W-Return".into(),
            run: Run::App("foot.desktop".into()),
            name: None,
            icon: None,
            quick: false,
        });
        let who = |c: &str, zoom: bool| k.user(c, RC, if zoom { &["W-0"] } else { &[] });
        assert_eq!(who("W-a", false), Some(User::Wind("painel")));
        assert_eq!(who("S-W-S", false), Some(User::Wind("area")));
        assert_eq!(who("W-j", false), Some(User::Wind("dock")));
        assert_eq!(who("W-t", false), None);
        assert_eq!(who("W-return", false), Some(User::Own(0)));
        assert_eq!(who("W-3", false), Some(User::Fixed));
        assert_eq!(who("A-Tab", false), Some(User::Fixed));
        assert_eq!((who("W-0", false), who("W-0", true)), (None, Some(User::Fixed)));
        assert_eq!(k.free_group(), "atalho 2");
    }

    #[test]
    fn comando_da_pessoa_nao_quebra_o_arquivo() {
        let own = |run| Own { group: "atalho 1".into(), keys: "W-x".into(), run, name: None, icon: None, quick: false };
        let k =
            Keys { changed: vec![], own: vec![own(Run::Command("echo \"a\" > ~/x && b='1'".into())), own(Run::App("a b.desktop".into()))] };
        let lines = k.own_lines();
        assert!(lines.contains("command=\"sh -c ") && lines.contains("&quot;a&quot; &gt; ~/x &amp;&amp; b="));
        assert!(lines.contains("wind-shell abrir &apos;a b.desktop&apos;") || lines.contains("wind-shell abrir &#39;a b.desktop&#39;"));
        assert_eq!(lines.matches('<').count(), 6);
    }

    #[test]
    fn le_do_arquivo_e_ignora_o_que_nao_serve() {
        let kf = glib::KeyFile::new();
        let text = "[atalhos]\npainel=W-p\nilha=\"><x\ninventado=W-y\n[atalho 1]\nteclas=W-Return\naplicativo=foot.desktop\n[atalho 2]\nteclas=W-k\n[atalho 3]\ncomando=x\nnome=Teste\nicone=\"><x\nno_botao=true\n";
        kf.load_from_data(text, glib::KeyFileFlags::NONE).unwrap();
        let k = Keys::read(&kf);
        assert_eq!(k.changed, [("painel".to_string(), "W-p".to_string())]);
        assert_eq!(k.own.len(), 2);
        assert_eq!((k.own[1].keys.as_str(), &k.own[1].run), (NONE, &Run::Command("x".into())));
        assert_eq!((k.own[1].name.as_deref(), k.own[1].icon(), k.own[1].quick, k.own[0].quick), (Some("Teste"), "terminal", true, false));
    }

    #[test]
    fn combinacao_como_a_pessoa_le() {
        for (c, l) in [
            ("W-S-s", "Super + Shift + S"),
            ("C-S-Escape", "Ctrl + Shift + Esc"),
            ("W-C-Left", "Super + Ctrl + ←"),
            ("W-comma", "Super + ,"),
        ] {
            assert_eq!(label(c), l);
        }
        assert_eq!(label("W-minus"), "Super + -");
        assert_eq!(label("Print"), "Print");
    }

    #[test]
    fn teclas_que_valem_como_atalho() {
        use gdk::ModifierType as M;
        assert_eq!(pressed("Super_L", M::empty()), Pressed::Waiting);
        assert_eq!(pressed("a", M::SHIFT_MASK), Pressed::Alone);
        assert_eq!(pressed("a", M::SHIFT_MASK | M::SUPER_MASK), Pressed::Combo("W-S-a".into()));
        assert_eq!(pressed("F9", M::empty()), Pressed::Combo("F9".into()));
        assert!(common("C-c") && common("F5") && !common("W-c") && !common("C-A-t") && !common("Print"));
    }

    #[test]
    fn pausa_tira_os_atalhos_e_deixa_o_volume() {
        let p = paused(RC);
        assert!(!p.contains("\"W-a\"") && !p.contains("Super_L") && p.contains("XF86AudioMute") && p.contains("<mousebind"));
    }

    #[test]
    fn print_can_shoot_right_away() {
        // Aplica o plano como as Configurações fazem.
        let apply = |k: &Keys, shoots: bool| {
            let mut k = k.clone();
            for (group, key, value) in k.print_plan(shoots) {
                if group == GROUP {
                    k.changed.retain(|(id, _)| id != key);
                    k.changed.extend(value.map(|v| (key.to_string(), v.to_string())));
                } else if let Some(o) = k.own.iter_mut().find(|o| o.group == group) {
                    o.keys = value.unwrap_or(NONE).into();
                }
            }
            k
        };
        let normal = Keys::default();
        assert_eq!(normal.print_shoots(), Some(false));
        let direct = apply(&normal, true);
        assert_eq!((direct.print_shoots(), direct.of("agora"), direct.of("tela")), (Some(true), vec!["Print"], vec!["C-Print"]));
        let (rc, new) = direct.apply(RC);
        assert!(!rc.contains("key=\"Print\"") && !rc.contains("key=\"C-Print\""));
        assert!(new.contains("key=\"Print\"><action name=\"Execute\" command=\"wind-shell captura-agora\""));
        assert!(new.contains("key=\"C-Print\"><action name=\"Execute\" command=\"wind-shell captura\""));
        assert_eq!(apply(&direct, false), normal);
        // As duas teclas já eram de outros: Print passa para cá, e Ctrl + Print continua de quem está.
        let own = |n: u8, keys: &str| Own {
            group: format!("{OWN}{n}"),
            keys: keys.into(),
            run: Run::Command("true".into()),
            name: None,
            icon: None,
            quick: false,
        };
        let busy = Keys { changed: vec![], own: vec![own(1, "Print"), own(2, "C-Print")] };
        assert_eq!(busy.print_shoots(), None);
        for shoots in [true, false] {
            let k = apply(&busy, shoots);
            assert_eq!((k.print_shoots(), &k.own[0].keys[..], &k.own[1].keys[..]), (Some(shoots), NONE, "C-Print"));
        }
    }
}
