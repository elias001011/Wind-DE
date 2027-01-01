//! Preferências portáteis e transações de uso local. O arquivo portado não é wind.conf:
//! só contém as chaves conhecidas deste formato, sem estado privado ou do computador.

use crate::config;
use crate::i18n::tr;
use crate::keys::{self, Keys, NONE, User};
use gtk::{gdk, glib};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const FORMAT: &str = "wind-preferences";
const VERSION: u32 = 1;
const MAX_FILE: usize = 512 * 1024;
const MAX_ENTRIES: usize = 1024;
const OWN_KEYS: &[&str] = &["teclas", "aplicativo", "comando", "nome", "icone", "no_botao"];
const PORTABLE: &[(&str, &str)] = &[
    ("aparencia", "tema"),
    ("aparencia", "preto_absoluto"),
    ("aparencia", "destaque"),
    ("aparencia", "fonte"),
    ("aparencia", "texto"),
    ("acessibilidade", "contraste"),
    ("acessibilidade", "sem_animacoes"),
    ("janelas", "sombra"),
    ("janelas", "botoes_a_esquerda"),
    ("dock", "estilo"),
    ("dock", "posicao"),
    ("dock", "tamanho"),
    ("dock", "transparencia"),
    ("dock", "ocultar"),
    ("dock", "botao_wind"),
    ("dock", "botao_areas"),
    ("dock", "abrir_sempre"),
    ("dock", "fixados"),
    ("dock", "atalhos"),
    ("painel", "botoes"),
    ("energia", "porcentagem_ilha"),
];
/// Quantos botões o painel pode guardar, contando os atalhos da própria pessoa.
const MOST_TILES: usize = 64;

type Address = (String, String);
type Values = BTreeMap<Address, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    address: Address,
    before: Option<String>,
    after: Option<String>,
}

/// Agrupa o que mudou nesta página, preservando a primeira versão de cada chave.
#[derive(Default, Clone)]
pub struct Journal(BTreeMap<Address, Change>);

impl Journal {
    pub fn record(&mut self, changes: Vec<Change>) {
        for change in changes {
            let entry = self.0.entry(change.address.clone()).or_insert_with(|| change.clone());
            // Outra página pode ter tocado a mesma chave. A nova ação da pessoa parte
            // daquele valor, não de um estado anterior ao trabalho da outra página.
            if entry.after != change.before {
                entry.before = change.before;
            }
            entry.after = change.after;
            if entry.before == entry.after {
                self.0.remove(&change.address);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn reverse(&self, file: &glib::KeyFile) -> Result<(), String> {
        // Confere todas antes de restaurar qualquer uma: um atalho composto, por
        // exemplo, não pode voltar pela metade.
        for change in self.0.values() {
            if raw(file, &change.address) != change.after {
                return Err(tr("As preferências mudaram em outro lugar. Nada foi desfeito.").into());
            }
        }
        for change in self.0.values() {
            put_raw(file, &change.address, change.before.as_deref());
        }
        Ok(())
    }

    pub fn undo(&self, path: &Path) -> Result<(), String> {
        edit(path, |file| self.reverse(file)).map(|_| ())
    }
}

fn raw(file: &glib::KeyFile, (group, key): &Address) -> Option<String> {
    file.value(group, key).ok().map(|s| s.to_string())
}

fn put_raw(file: &glib::KeyFile, (group, key): &Address, value: Option<&str>) {
    if let Some(value) = value {
        file.set_value(group, key, value);
    } else {
        let _ = file.remove_key(group, key);
    }
}

fn snapshot(file: &glib::KeyFile) -> Values {
    let mut all = Values::new();
    for group in file.groups().iter() {
        for key in file.keys(group).iter().flat_map(|k| k.iter()) {
            if let Ok(value) = file.value(group, key) {
                all.insert((group.to_string(), key.to_string()), value.to_string());
            }
        }
    }
    all
}

fn difference(before: &Values, after: &Values) -> Vec<Change> {
    let addresses: BTreeSet<_> = before.keys().chain(after.keys()).collect();
    addresses
        .into_iter()
        .filter_map(|a| {
            let (old, new) = (before.get(a), after.get(a));
            (old != new).then(|| Change { address: a.clone(), before: old.cloned(), after: new.cloned() })
        })
        .collect()
}

fn io_error(e: impl std::fmt::Display) -> String {
    tf!("Não consegui gravar ou ler as preferências: {}", e)
}

fn invalid() -> String {
    tr("O arquivo de preferências é inválido ou contém uma opção não suportada.").into()
}

fn conflict() -> String {
    tr("Existem atalhos em conflito. Revise as combinações antes de importar.").into()
}

fn read(path: &Path) -> Result<(glib::KeyFile, Option<Vec<u8>>), String> {
    let file = glib::KeyFile::new();
    match fs::read(path) {
        Ok(bytes) => {
            let text = std::str::from_utf8(&bytes).map_err(io_error)?;
            // Não substituir um wind.conf corrompido por um arquivo novo e vazio.
            file.load_from_data(text, glib::KeyFileFlags::KEEP_COMMENTS).map_err(io_error)?;
            Ok((file, Some(bytes)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((file, None)),
        Err(e) => Err(io_error(e)),
    }
}

/// Escreve no mesmo sistema de arquivos e só depois substitui o destino. O arquivo
/// parcial nunca se torna wind.conf. Confere se outro programa gravou nesse intervalo.
fn atomic(path: &Path, bytes: &[u8], expected: Option<Option<&[u8]>>) -> Result<(), String> {
    let dir = path.parent().ok_or_else(invalid)?;
    fs::create_dir_all(dir).map_err(io_error)?;
    let temp = dir.join(format!(".wind-{}.tmp", glib::uuid_string_random()));
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temp).map_err(io_error)?;
    let done = (|| {
        file.write_all(bytes).map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        drop(file);
        if let Some(expected) = expected {
            let current = match fs::read(path) {
                Ok(b) => Some(b),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(io_error(e)),
            };
            if current.as_deref() != expected {
                return Err(tr("As preferências mudaram em outro lugar. Nada foi gravado.").into());
            }
        }
        fs::rename(&temp, path).map_err(io_error)?;
        // O diretório pode não permitir fsync (alguns sistemas de arquivos); o
        // rename já foi concluído, então não diga que falhou depois de gravar.
        if let Ok(dir) = File::open(dir) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    if done.is_err() {
        let _ = fs::remove_file(&temp);
    }
    done
}

/// Lê de novo antes de aplicar a operação e devolve só o que ela mudou.
pub fn edit(path: &Path, f: impl FnOnce(&glib::KeyFile) -> Result<(), String>) -> Result<Vec<Change>, String> {
    let (file, bytes) = read(path)?;
    let before = snapshot(&file);
    f(&file)?;
    let changes = difference(&before, &snapshot(&file));
    if !changes.is_empty() {
        atomic(path, file.to_data().as_bytes(), Some(bytes.as_deref()))?;
    }
    Ok(changes)
}

fn own_group(group: &str) -> bool {
    group.strip_prefix(keys::OWN).is_some_and(|n| n.parse::<u32>().is_ok_and(|v| v > 0 && v.to_string() == n))
}

fn known_key(group: &str, key: &str) -> bool {
    (group == keys::GROUP && keys::all().any(|k| k.id == key)) || (own_group(group) && OWN_KEYS.contains(&key))
}

/// Apenas preferências locais que as Configurações podem desfazer. A lista
/// exclui senhas, pacotes, serviços, contas, dispositivos, discos e dados.
pub fn page_of(group: &str, key: &str) -> Option<&'static str> {
    if known_key(group, key) {
        return Some("teclado");
    }
    Some(match group {
        "aparencia" | "fundo" => "aparencia",
        "dock" if key == "atalhos" => "teclado",
        "dock" if PORTABLE.contains(&(group, key)) => "dock",
        "menu" => "menu",
        "busca" if matches!(key, "aplicativos" | "configuracoes" | "arquivos" | "internet") => "menu",
        "clima" if matches!(key, "estilo" | "fonte" | "cidade" | "latitude" | "longitude" | "mostrar_cidade" | "mostrar_maxima_minima") => {
            "menu"
        }
        "janelas" | "areas" | "area_de_trabalho" => "janelas",
        "teclado e mouse" => "teclado",
        "acessibilidade" if matches!(key, "contraste" | "sem_animacoes" | "lupa" | "mouse_pelo_teclado") => "acessibilidade",
        "captura" => "tela",
        "luz_noturna" if key != "ligada" => "tela",
        "tela" if key.starts_with("apagar_minutos") => "energia",
        "energia" if matches!(key, "suspender_minutos" | "suspender_minutos_bateria" | "tampa" | "botao_ligar" | "porcentagem_ilha") => {
            "energia"
        }
        "sistema" if key == "idioma" => "hora",
        group if group == crate::games::HUD => "jogos",
        _ => return None,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    group: String,
    key: String,
    value: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Portable {
    format: String,
    version: u32,
    include_commands: bool,
    entries: Vec<Entry>,
}

fn safe_text(value: &str, max: usize) -> bool {
    value.len() <= max && !value.chars().any(char::is_control)
}

fn desktop(value: &str) -> bool {
    value.len() <= 255
        && value.len() > ".desktop".len()
        && value.ends_with(".desktop")
        // A Steam cria "Counter-Strike 2.desktop". Só não vale o que separaria a lista ou viraria um caminho.
        && !value.starts_with('.')
        && value.chars().all(|c| !c.is_control() && !"/;\\".contains(c))
}

fn list(value: &str, maximum: usize, valid: impl Fn(&str) -> bool) -> bool {
    let list = value.strip_suffix(';').unwrap_or(value);
    if list.is_empty() {
        return value.is_empty();
    }
    let mut seen = BTreeSet::new();
    list.split(';').all(|v| valid(v) && seen.insert(v)) && seen.len() <= maximum
}

fn combo(value: &str) -> bool {
    if value == NONE {
        return true;
    }
    if value.len() > 80 || !keys::valid(value) {
        return false;
    }
    let mut parts = value.split('-').collect::<Vec<_>>();
    let Some(name) = parts.pop() else { return false };
    let mut modifiers = gdk::ModifierType::empty();
    for part in parts {
        let m = match part {
            "W" => gdk::ModifierType::SUPER_MASK,
            "C" => gdk::ModifierType::CONTROL_MASK,
            "A" => gdk::ModifierType::ALT_MASK,
            "S" => gdk::ModifierType::SHIFT_MASK,
            _ => return false,
        };
        if modifiers.contains(m) {
            return false;
        }
        modifiers |= m;
    }
    gdk::Key::from_name(name).is_some() && matches!(keys::pressed(name, modifiers), keys::Pressed::Combo(_))
}

fn valid_entry(e: &Entry) -> bool {
    let group = e.group.as_str();
    let key = e.key.as_str();
    let value = e.value.as_str();
    if !safe_text(value, 32 * 1024) {
        return false;
    }
    if group == keys::GROUP {
        return known_key(group, key) && combo(value);
    }
    if own_group(group) {
        return match key {
            "teclas" => combo(value),
            "aplicativo" => desktop(value),
            "comando" => !value.trim().is_empty() && safe_text(value, 2048),
            "nome" => safe_text(value, 100),
            "icone" => keys::ICONS.contains(&value),
            "no_botao" => matches!(value, "true" | "false"),
            _ => false,
        };
    }
    if !PORTABLE.contains(&(group, key)) {
        return false;
    }
    match (group, key) {
        ("aparencia", "tema") => matches!(value, "claro" | "escuro" | "dark"),
        ("aparencia", "destaque") => crate::colors::ACCENTS.iter().any(|a| a.id == value),
        ("aparencia", "fonte") => safe_text(value, 128) && !value.contains(['"', '\\', '<', '>', '&', '\'']),
        ("aparencia", "texto") => config::TEXT.iter().any(|(_, id, _)| id == &value),
        ("dock", "estilo") => matches!(value, "flutuante" | "largura" | "largura_flutuante"),
        ("dock", "posicao") => config::Side::ALL.iter().any(|(_, id, _)| id == &value),
        ("dock", "tamanho") => value.parse::<i32>().is_ok_and(|v| config::Bar::SIZES.contains(&v)),
        ("dock", "transparencia") => value.parse::<i32>().is_ok_and(|v| config::Bar::CLEAR.contains(&v)),
        ("dock", "atalhos") => config::Quick::ALL.iter().any(|(_, id, _)| id == &value),
        ("dock", "fixados") => list(value, 128, desktop),
        ("painel", "botoes") => list(value, MOST_TILES, |k| crate::island::PANEL_TILES.contains(&k) || own_group(k)),
        _ => matches!(value, "true" | "false"),
    }
}

fn validate_bindings(file: &glib::KeyFile) -> Result<(), String> {
    let own = Keys::read(file);
    let combos = own.changed.iter().map(|(_, c)| c.as_str()).chain(own.own.iter().map(|o| o.keys.as_str()));
    let mut seen: Vec<&str> = Vec::new();
    let stock = include_str!("../data/labwc/rc.xml");
    let mut fixed: Vec<&str> = Vec::new();
    if file.boolean("acessibilidade", "lupa") == Ok(true) {
        fixed.extend(keys::ZOOM.iter().map(|z| z.0));
    }
    if file.string("teclado e mouse", "segundo_teclado").is_ok_and(|s| !s.is_empty())
        && file.string("teclado e mouse", "trocar_teclado").map_or(true, |s| s == "super_espaco")
    {
        fixed.push("W-space");
    }
    for c in combos.filter(|c| *c != NONE) {
        if seen.iter().any(|s| keys::same(s, c)) || matches!(Keys::default().user(c, stock, &fixed), Some(User::Fixed)) {
            return Err(conflict());
        }
        seen.push(c);
    }
    Ok(())
}

impl Portable {
    fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT || self.version != VERSION || self.entries.len() > MAX_ENTRIES {
            return Err(invalid());
        }
        let mut seen = BTreeSet::new();
        let file = glib::KeyFile::new();
        for e in &self.entries {
            if !valid_entry(e) || !seen.insert((&e.group, &e.key)) || (e.key == "comando" && !self.include_commands) {
                return Err(invalid());
            }
            file.set_string(&e.group, &e.key, &e.value);
        }
        for group in file.groups().iter().filter(|g| own_group(g)) {
            if file.has_key(group, "aplicativo").unwrap_or(false) == file.has_key(group, "comando").unwrap_or(false) {
                return Err(invalid());
            }
        }
        validate_bindings(&file)
    }

    fn from_file(file: &glib::KeyFile, commands: bool, pins: &[String]) -> Result<Self, String> {
        let mut entries = Vec::new();
        for (group, key) in PORTABLE.iter().copied().chain(keys::all().map(|k| (keys::GROUP, k.id))) {
            let value = match (group, key) {
                ("dock", "fixados") => Some(
                    file.string_list(group, key)
                        .ok()
                        .map(|v| config::join(&v.iter().map(ToString::to_string).collect::<Vec<_>>()))
                        .unwrap_or_else(|| config::join(pins)),
                ),
                ("painel", "botoes") => {
                    file.string_list(group, key).ok().map(|v| config::join(&v.iter().map(ToString::to_string).collect::<Vec<_>>()))
                }
                _ => file.string(group, key).ok().map(|v| v.to_string()),
            };
            if let Some(value) = value {
                entries.push(Entry { group: group.into(), key: key.into(), value });
            }
        }
        for group in file.groups().iter().filter(|g| own_group(g)) {
            if !commands && file.has_key(group, "comando").unwrap_or(false) {
                continue;
            }
            for key in OWN_KEYS {
                if let Ok(value) = file.string(group, key) {
                    entries.push(Entry { group: group.to_string(), key: key.to_string(), value: value.to_string() });
                }
            }
        }
        let this = Self { format: FORMAT.into(), version: VERSION, include_commands: commands, entries };
        this.validate()?;
        Ok(this)
    }

    /// Não inclui arquivos de imagens, configuração de serviços ou dados de contas.
    pub fn export(path: &Path, commands: bool, pins: &[String]) -> Result<(), String> {
        let conf = config::path();
        if path == conf || (path.exists() && conf.exists() && path.canonicalize().ok() == conf.canonicalize().ok()) {
            return Err(invalid());
        }
        let (file, _) = read(&conf)?;
        let this = Self::from_file(&file, commands, pins)?;
        let data = serde_json::to_vec_pretty(&this).map_err(io_error)?;
        if data.len() > MAX_FILE {
            return Err(invalid());
        }
        atomic(path, &data, None)
    }

    /// A entrada vem de arquivo selecionado pela pessoa, nunca de uma URL.
    pub fn load(path: &Path) -> Result<Self, String> {
        let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).map_err(io_error)?;
        if !file.metadata().map_err(io_error)?.is_file() {
            return Err(invalid());
        }
        let mut data = Vec::new();
        file.take(MAX_FILE as u64 + 1).read_to_end(&mut data).map_err(io_error)?;
        if data.len() > MAX_FILE {
            return Err(invalid());
        }
        let out: Self = serde_json::from_slice(&data).map_err(|_| invalid())?;
        out.validate()?;
        Ok(out)
    }

    /// Os comandos são texto; apenas a pessoa que aciona um atalho pode executá-los.
    pub fn commands(&self) -> Vec<String> {
        self.entries.iter().filter(|e| e.key == "comando").map(|e| e.value.clone()).collect()
    }

    fn apply_to(&self, file: &glib::KeyFile) -> Result<(), String> {
        self.validate()?;
        // Estas chaves formam uma cópia das escolhas na outra máquina. Ausência
        // representa a preferência padrão, não altera chaves que não conhecemos.
        for (group, key) in PORTABLE.iter().copied().chain(keys::all().map(|k| (keys::GROUP, k.id))) {
            let _ = file.remove_key(group, key);
        }
        let own: Vec<String> = file.groups().iter().filter(|g| own_group(g)).map(ToString::to_string).collect();
        for group in own {
            let command = file.has_key(&group, "comando").unwrap_or(false);
            let ours = file.keys(&group).is_ok_and(|list| list.iter().all(|k| OWN_KEYS.contains(&k.as_str())));
            // Uma cópia sem comandos não apaga comandos que já existem na
            // máquina de destino. Grupos de outra versão também ficam.
            if ours && (!command || self.include_commands) {
                let _ = file.remove_group(&group);
            }
        }
        let mut mapping = BTreeMap::new();
        for e in &self.entries {
            let group = if own_group(&e.group) {
                mapping.entry(e.group.clone()).or_insert_with(|| {
                    if !file.has_group(&e.group) {
                        return e.group.clone();
                    }
                    (1..).map(|n| format!("{}{n}", keys::OWN)).find(|g| !file.has_group(g)).unwrap_or_default()
                })
            } else {
                &e.group
            };
            file.set_string(group, &e.key, &e.value);
        }
        // Também considera teclas do computador de destino e comandos preservados.
        validate_bindings(file)
    }

    pub fn import(&self, path: &Path) -> Result<Vec<Change>, String> {
        edit(path, |file| self.apply_to(file))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> glib::KeyFile {
        let f = glib::KeyFile::new();
        f.load_from_data(text, glib::KeyFileFlags::NONE).unwrap();
        f
    }

    #[test]
    fn the_battery_percentage_is_portable_and_undoable_without_hardware_state() {
        let p = Portable::from_file(&file("[energia]\nporcentagem_ilha=true\nsuspender_minutos=25\n"), false, &[]).unwrap();
        assert!(p.entries.iter().any(|e| e.group == "energia" && e.key == "porcentagem_ilha"));
        assert!(!p.entries.iter().any(|e| e.key == "suspender_minutos"));
        assert_eq!(page_of("energia", "porcentagem_ilha"), Some("energia"));
    }

    #[test]
    fn pinned_apps_may_have_spaces_and_accents_but_not_paths() {
        for id in ["Counter-Strike 2.desktop", "Café.desktop", "steam.desktop"] {
            assert!(Portable::from_file(&file(""), false, &[id.to_string()]).is_ok(), "{id}");
        }
        for id in ["../x.desktop", "a;b.desktop", ".desktop", "a\nb.desktop"] {
            assert!(!desktop(id), "{id}");
        }
    }

    #[test]
    fn portable_only_replaces_known_keys_and_preserves_command_if_excluded() {
        let source = file(
            "[aparencia]\ntema=claro\n[dock]\nfixados=app.desktop;\n[painel]\nbotoes=energia;internet;\n[atalho 1]\nteclas=W-j\naplicativo=app.desktop\n[atalho 2]\nteclas=W-k\ncomando=echo private\n[conta]\nsenha=secret\n[monitor x]\nescala=2\n",
        );
        let portable = Portable::from_file(&source, false, &["app.desktop".into()]).unwrap();
        assert!(portable.commands().is_empty());
        assert!(!serde_json::to_string(&portable).unwrap().contains("private"));
        let target = file(
            "[aparencia]\ntema=escuro\nfonte=Inter\n[dock]\ntransparencia=20\n[atalho 1]\nteclas=W-k\ncomando=echo local\n[conta]\nsenha=local\n[monitor x]\nescala=1\n",
        );
        portable.apply_to(&target).unwrap();
        assert_eq!(target.string("aparencia", "tema").unwrap(), "claro");
        assert!(!target.has_key("dock", "transparencia").unwrap_or(false));
        assert_eq!(target.string("conta", "senha").unwrap(), "local");
        assert_eq!(target.string("monitor x", "escala").unwrap(), "1");
        let shortcuts = Keys::read(&target).own;
        assert_eq!(shortcuts.len(), 2);
        assert!(shortcuts.iter().any(|o| matches!(&o.run, keys::Run::Command(s) if s == "echo local")));
        assert!(shortcuts.iter().any(|o| matches!(&o.run, keys::Run::App(s) if s == "app.desktop")));
    }

    #[test]
    fn rejects_injection_unknown_fields_and_fixed_shortcuts() {
        let source = file("[atalho 1]\nteclas=W-1\ncomando=echo x\n");
        assert!(Portable::from_file(&source, true, &[]).is_err());
        let mut p = Portable::from_file(&file("[dock]\ntamanho=68\n"), false, &[]).unwrap();
        p.entries.push(Entry { group: "inicio".into(), key: "ligados".into(), value: "script.desktop;".into() });
        assert!(p.validate().is_err());
        p.entries.pop();
        p.entries.push(Entry { group: "atalho 1".into(), key: "comando".into(), value: "echo x\n[teclado]".into() });
        assert!(p.validate().is_err());
    }

    #[test]
    fn commands_are_opt_in_and_conflicting_import_does_not_write() {
        let source = file("[atalho 1]\nteclas=W-j\ncomando=echo example\n");
        let with_commands = Portable::from_file(&source, true, &[]).unwrap();
        assert_eq!(with_commands.commands(), ["echo example"]);
        let target = file("[atalho 8]\nteclas=W-k\ncomando=echo local\n");
        with_commands.apply_to(&target).unwrap();
        assert_eq!(Keys::read(&target).own.len(), 1);
        assert_eq!(target.string("atalho 1", "comando").unwrap(), "echo example");

        let source = file("[atalho 1]\nteclas=W-j\naplicativo=app.desktop\n");
        let copy = Portable::from_file(&source, false, &[]).unwrap();
        let path = std::env::temp_dir().join(format!("wind-pref-conflict-{}", glib::uuid_string_random()));
        let original = "[atalho 8]\nteclas=W-j\ncomando=echo local\n";
        fs::write(&path, original).unwrap();
        assert!(copy.import(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn undo_keeps_other_keys_and_refuses_conflicts() {
        let f = file("[dock]\ntamanho=68\n");
        let before = snapshot(&f);
        f.set_string("dock", "tamanho", "72");
        let mut journal = Journal::default();
        journal.record(difference(&before, &snapshot(&f)));
        f.set_string("aparencia", "tema", "claro");
        journal.reverse(&f).unwrap();
        assert_eq!(f.string("dock", "tamanho").unwrap(), "68");
        assert_eq!(f.string("aparencia", "tema").unwrap(), "claro");
        f.set_string("dock", "tamanho", "76");
        assert!(journal.reverse(&f).is_err());
        assert_eq!(f.string("dock", "tamanho").unwrap(), "76");
    }

    #[test]
    fn atomic_import_and_undo_preserve_unrelated_settings() {
        let dir = std::env::temp_dir().join(format!("wind-preference-test-{}", glib::uuid_string_random()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("wind.conf");
        fs::write(&path, "[dock]\ntamanho=68\n[monitor 1]\nescala=2\n").unwrap();
        let source = file("[dock]\ntamanho=72\n");
        let copy = Portable::from_file(&source, false, &[]).unwrap();
        let mut journal = Journal::default();
        journal.record(copy.import(&path).unwrap());
        edit(&path, |file| {
            file.set_string("monitor 1", "escala", "3");
            Ok(())
        })
        .unwrap();
        journal.undo(&path).unwrap();
        let (read_back, _) = read(&path).unwrap();
        assert_eq!(read_back.string("dock", "tamanho").unwrap(), "68");
        assert_eq!(read_back.string("monitor 1", "escala").unwrap(), "3");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::write(&path, "not a key file").unwrap();
        assert!(copy.import(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "not a key file");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn local_undo_scope_never_includes_services_or_devices() {
        assert_eq!(page_of("dock", "tamanho"), Some("dock"));
        assert_eq!(page_of("atalho 4", "no_botao"), Some("teclado"));
        for (g, k) in [
            ("inicio", "ligados"),
            ("monitores", "principal"),
            ("acessibilidade", "leitor"),
            ("luz_noturna", "ligada"),
            ("atualizacoes", "procurar"),
        ] {
            assert!(page_of(g, k).is_none());
        }
    }
}
