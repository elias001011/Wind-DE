//! Atualizações de apt e Flatpak numa lista só. Snap fica de fora.
//!
//! Procurar não pede senha: o apt usa listas próprias, guardadas no cache da pessoa. Nada roda sozinho com a
//! chave desligada. Instalar só acontece quando a pessoa manda, num processo à parte que termina mesmo se a
//! janela for fechada no meio.

use crate::config::Config;
use crate::i18n::tr;
use crate::notices::Notices;
use crate::{dock, lock};
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::io::BufRead;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::rc::Rc;
use std::time::Duration;

/// Processos à parte: procurar e instalar.
pub const CHECK: &str = "--procurar-atualizacoes";
pub const INSTALL: &str = "--instalar-atualizacoes";
/// O administrador só recebe uma palavra desta lista: "tudo" ou a chave de um grupo.
const HELPER: &str = "/usr/lib/wind/wind-atualizar";
/// Escrito pelo ajudante, que roda como administrador.
const HELPER_PROGRESS: &str = "/run/wind/atualizacao";
const HELPER_LOG: &str = "/var/log/wind-atualizacao.log";

/// De quem é cada atualização. Dá para atualizar um grupo só. A ordem é a da página.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Group {
    /// O ambiente gráfico, que vem das releases dele.
    Wind,
    /// O sistema Wind OS. Só existe em quem o usa.
    WindOs,
    /// A distribuição por baixo.
    #[default]
    System,
    /// Flatpaks e o que vem de outras fontes do apt.
    Apps,
    /// O que roda jogos e programas de Windows. Quem procura e troca é o programa `windos-windows`, se estiver instalado.
    Proton,
    /// O programa gravado nas peças do computador, pelo fwupd. Vai sempre à parte, com pergunta própria.
    Firmware,
}

const WINDOWS_APPS: &str = "windos-windows";

impl Group {
    pub const ALL: [Group; 6] = [Group::Wind, Group::WindOs, Group::System, Group::Apps, Group::Proton, Group::Firmware];

    pub fn key(self) -> &'static str {
        match self {
            Group::Wind => "wind",
            Group::WindOs => "windos",
            Group::System => "sistema",
            Group::Apps => "aplicativos",
            Group::Proton => "proton",
            Group::Firmware => "firmware",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Group::ALL.into_iter().find(|g| g.key() == key)
    }

    pub fn title(self) -> &'static str {
        match self {
            Group::Wind => "Wind DE",
            Group::WindOs => "Wind OS",
            Group::System if distro().contains(&"ubuntu".to_string()) => "Ubuntu",
            Group::System => "Debian",
            Group::Apps => tr("Aplicativos"),
            Group::Proton => "Proton",
            Group::Firmware => "Firmware",
        }
    }

    /// Pelo rótulo (Label) que cada repositório assina; as distribuições sempre têm um. O mesmo teste está em `data/atualizar/wind-atualizar`.
    fn of(package: &str, origin: &str, distro: &[String]) -> Self {
        let origin = origin.to_lowercase();
        match origin.as_str() {
            "wind" => Group::Wind,
            "windos" => Group::WindOs,
            _ if package == "wind" => Group::Wind,
            o if distro.iter().any(|d| o.starts_with(d)) => Group::System,
            _ => Group::Apps,
        }
    }
}

/// A distribuição e as que ela usa de base: "debian", "ubuntu".
fn distro() -> Vec<String> {
    let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let values = text.lines().filter_map(|l| l.strip_prefix("ID=").or(l.strip_prefix("ID_LIKE=")));
    let mut all: Vec<String> = values.flat_map(|v| v.trim_matches('"').split_whitespace()).map(str::to_lowercase).collect();
    all.push("debian".into());
    all
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Item {
    pub group: Group,
    pub name: String,
    /// Versões: "26.3.1 → 26.3.2".
    pub detail: String,
    pub bytes: u64,
    pub icon: String,
    /// Peça do sistema sem nome conhecido; vai para o "Mais N do sistema".
    pub part: bool,
    pub restart: bool,
    pub flatpak: bool,
    /// Qual peça do computador, para o fwupd. Vazio nos outros grupos.
    pub device: String,
}

impl Item {
    /// A própria Wind: a sessão aberta continua com a versão antiga até sair.
    pub fn is_wind(&self) -> bool {
        self.group == Group::Wind
    }

    /// Vem do apt, que precisa da senha e calcula o que vai junto.
    pub fn is_apt(&self) -> bool {
        !self.flatpak && !matches!(self.group, Group::Proton | Group::Firmware)
    }
}

/// O que a última verificação encontrou.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Known {
    /// Quando foi, em segundos desde 1970.
    pub at: Option<i64>,
    pub items: Vec<Item>,
    /// Esperam porque o apt teria que remover outros pacotes.
    pub held: u32,
    /// A Wind nova é um dos que esperam.
    pub wind_held: bool,
    /// Pacotes de outros grupos que vêm junto quando se atualiza só este. Fora daqui, o grupo não vai sozinho.
    pub along: BTreeMap<Group, u32>,
    pub warning: String,
    /// Algum programa foi instalado ou removido depois da verificação.
    pub stale: bool,
}

impl Known {
    pub fn count(&self) -> usize {
        if self.stale { 0 } else { self.items.len() }
    }

    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes).sum()
    }

    /// Os grupos que têm algo para atualizar.
    pub fn groups(&self) -> Vec<Group> {
        Group::ALL.into_iter().filter(|g| self.items.iter().any(|i| i.group == *g)).collect()
    }
}

fn cache() -> PathBuf {
    glib::user_cache_dir().join("wind")
}

fn dpkg_time() -> i64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/var/lib/dpkg/status").map_or(0, |m| m.mtime())
}

/// Lê o que já se sabe, sem procurar nada.
pub fn known() -> Known {
    let kf = glib::KeyFile::new();
    if kf.load_from_file(cache().join("atualizacoes"), glib::KeyFileFlags::NONE).is_err() {
        return Known::default();
    }
    let text = |g: &str, k: &str| kf.string(g, k).map(|s| s.to_string()).unwrap_or_default();
    let flag = |g: &str, k: &str| kf.boolean(g, k).unwrap_or(false);
    let items = kf
        .groups()
        .iter()
        .filter(|g| g.as_str() != "geral")
        .map(|g| Item {
            group: Group::from_key(&text(g, "grupo")).unwrap_or_default(),
            name: text(g, "nome"),
            detail: text(g, "detalhe"),
            bytes: kf.uint64(g, "bytes").unwrap_or(0),
            icon: text(g, "icone"),
            part: flag(g, "peca"),
            restart: flag(g, "reiniciar"),
            flatpak: flag(g, "flatpak"),
            device: text(g, "peca_do_computador"),
        })
        .collect();
    Known {
        at: kf.int64("geral", "quando").ok(),
        items,
        held: kf.integer("geral", "esperam").unwrap_or(0).max(0) as u32,
        wind_held: flag("geral", "wind_espera"),
        along: Group::ALL
            .into_iter()
            .filter_map(|g| Some((g, kf.integer("geral", &format!("junto_{}", g.key())).ok()?.max(0) as u32)))
            .collect(),
        warning: text("geral", "aviso"),
        stale: kf.int64("geral", "dpkg").is_ok_and(|t| t != dpkg_time()),
    }
}

fn store(k: &Known) {
    let kf = glib::KeyFile::new();
    kf.set_int64("geral", "quando", k.at.unwrap_or(0));
    kf.set_int64("geral", "dpkg", dpkg_time());
    kf.set_integer("geral", "esperam", k.held as i32);
    kf.set_boolean("geral", "wind_espera", k.wind_held);
    for (g, n) in &k.along {
        kf.set_integer("geral", &format!("junto_{}", g.key()), *n as i32);
    }
    kf.set_string("geral", "aviso", &k.warning);
    for (n, i) in k.items.iter().enumerate() {
        let g = format!("{n:04}");
        kf.set_string(&g, "grupo", i.group.key());
        kf.set_string(&g, "nome", &i.name);
        kf.set_string(&g, "detalhe", &i.detail);
        kf.set_uint64(&g, "bytes", i.bytes);
        kf.set_string(&g, "icone", &i.icon);
        kf.set_boolean(&g, "peca", i.part);
        kf.set_boolean(&g, "reiniciar", i.restart);
        kf.set_boolean(&g, "flatpak", i.flatpak);
        if !i.device.is_empty() {
            kf.set_string(&g, "peca_do_computador", &i.device);
        }
    }
    let _ = std::fs::create_dir_all(cache());
    if let Err(e) = kf.save_to_file(cache().join("atualizacoes")) {
        eprintln!("wind-shell: atualizações: {e}");
    }
}

fn now() -> i64 {
    glib::DateTime::now_utc().map_or(0, |d| d.to_unix())
}

fn installed(program: &str) -> bool {
    glib::find_program_in_path(program).is_some()
}

fn output(c: &mut Command) -> Option<Output> {
    c.env("LC_ALL", "C.UTF-8").env_remove("GSK_RENDERER").stdin(Stdio::null()).output().ok()
}

// Procurar.

/// Procura nos dois lados e guarda o resultado. Demora: chame fora da interface.
pub fn check() -> Result<Known, String> {
    let mut k = Known::default();
    let mut problems = Vec::new();
    // As buscas só esperam a rede, então vão juntas.
    let (apt, flatpak, proton, firmware) = std::thread::scope(|s| {
        let a = s.spawn(|| installed("apt-get").then(check_apt));
        let f = s.spawn(|| installed("flatpak").then(check_flatpak));
        let p = s.spawn(|| installed(WINDOWS_APPS).then(check_proton));
        let w = s.spawn(|| installed("fwupdmgr").then(check_firmware));
        (a.join().ok().flatten(), f.join().ok().flatten(), p.join().ok().flatten(), w.join().ok().flatten())
    });
    let mut worked = apt.is_none() && flatpak.is_none();
    match apt {
        Some(Ok((plan, warning))) => {
            worked = true;
            plan.put(&mut k);
            problems.extend(warning);
        }
        Some(Err(e)) => problems.push(e),
        None => {}
    }
    for other in [flatpak, proton, firmware].into_iter().flatten() {
        match other {
            Ok(items) => {
                worked = true;
                k.items.extend(items);
            }
            Err(e) => problems.push(e),
        }
    }
    k.warning = problems.join("\n");
    if !worked {
        return Err(k.warning);
    }
    sort(&mut k.items);
    k.at = Some(now());
    store(&k);
    Ok(k)
}

fn sort(items: &mut [Item]) {
    items.sort_by_key(|i| (i.group, i.part, !i.restart, crate::apps::fold(&i.name)));
}

/// Prepara uma configuração do apt que lê as fontes do sistema, mas guarda as listas no cache da pessoa.
fn private_apt() -> std::io::Result<PathBuf> {
    let root = cache().join("apt");
    let parts = root.join("conf.d");
    let _ = std::fs::remove_dir_all(&parts);
    for d in ["conf.d", "lists/partial", "archives/partial"] {
        std::fs::create_dir_all(root.join(d))?;
    }
    // As preferências do sistema (proxy, versão preferida) continuam valendo.
    for f in std::fs::read_dir("/etc/apt/apt.conf.d").into_iter().flatten().flatten() {
        let _ = std::os::unix::fs::symlink(f.path(), parts.join(f.file_name()));
    }
    let r = root.display();
    // O que outros pacotes penduram no "apt update" precisa de administrador e não serve aqui.
    let own = format!(
        "#clear APT::Update::Pre-Invoke;\n#clear APT::Update::Post-Invoke;\n#clear APT::Update::Post-Invoke-Success;\n\
         #clear Acquire::IndexTargets::deb::DEP-11;\n#clear Acquire::IndexTargets::deb::DEP-11-icons-small;\n\
         #clear Acquire::IndexTargets::deb::DEP-11-icons;\n#clear Acquire::IndexTargets::deb::DEP-11-icons-hidpi;\n\
         #clear Acquire::IndexTargets::deb::DEP-11-icons-large;\n#clear Acquire::IndexTargets::deb::Contents-deb;\n\
         Acquire::Languages \"none\";\nAcquire::GzipIndexes \"true\";\nDebug::NoLocking \"true\";\n\
         Dir::State::Lists \"{r}/lists\";\nDir::Cache::Archives \"{r}/archives\";\n\
         Dir::Cache::pkgcache \"\";\nDir::Cache::srcpkgcache \"\";\n"
    );
    std::fs::write(parts.join("zz-wind"), own)?;
    let main = root.join("apt.conf");
    std::fs::write(&main, format!("Dir::Etc::Parts \"{}\";\n", parts.display()))?;
    Ok(main)
}

/// O que o apt faria agora.
#[derive(Default)]
struct Plan {
    items: Vec<Item>,
    held: u32,
    wind_held: bool,
    along: BTreeMap<Group, u32>,
}

impl Plan {
    fn put(self, k: &mut Known) {
        k.items.extend(self.items);
        (k.held, k.wind_held, k.along) = (self.held, self.wind_held, self.along);
    }
}

fn apt(conf: &Path, args: &[&str]) -> Result<Output, String> {
    output(Command::new("apt-get").args(args).env("APT_CONFIG", conf)).ok_or(tr("O apt não abriu.").to_string())
}

/// Calcula com as listas que já estão no cache, sem usar a rede.
fn plan(conf: &Path) -> Result<Plan, String> {
    let run = apt(conf, &["-s", "--with-new-pkgs", "upgrade"])?;
    if !run.status.success() {
        return Err(tf!("O apt encontrou um problema: {}", first_error(&String::from_utf8_lossy(&run.stderr))));
    }
    let text = String::from_utf8_lossy(&run.stdout).into_owned();
    let uris = apt(conf, &["--print-uris", "-y", "--with-new-pkgs", "upgrade"])?;
    let sizes = sizes(&String::from_utf8_lossy(&uris.stdout));
    let distro = distro();
    let of = |p: &Package| Group::of(&p.name, &p.origin, &distro);
    let packages: Vec<Package> = text.lines().filter_map(package).collect();
    let mut along = BTreeMap::new();
    for g in Group::ALL {
        // O mesmo pedido que o ajudante faz para um grupo só.
        let names: Vec<&str> = packages.iter().filter(|p| p.old.is_some() && of(p) == g).map(|p| p.name.as_str()).collect();
        if names.is_empty() {
            continue;
        }
        if names.len() == packages.len() {
            // Do apt só há este grupo: ele vai inteiro.
            along.insert(g, 0);
            continue;
        }
        let alone = apt(conf, &[&["-s", "--no-remove", "--only-upgrade", "install"], names.as_slice()].concat())?;
        if alone.status.success() {
            let text = String::from_utf8_lossy(&alone.stdout).into_owned();
            along.insert(g, text.lines().filter_map(package).filter(|p| of(p) != g).count() as u32);
        }
    }
    Ok(Plan { items: group(&packages, &sizes, app_name, of), held: held(&text), wind_held: waits(&text, "wind"), along })
}

fn check_apt() -> Result<(Plan, Option<String>), String> {
    let conf = private_apt().map_err(|e| tf!("Não consegui preparar o apt: {}", e))?;
    let up = apt(&conf, &["update", "-q", "--error-on=any"])?;
    let mut warning = None;
    if !up.status.success() {
        let text = String::from_utf8_lossy(&up.stderr).into_owned();
        let hosts = failed_hosts(&text);
        let have = std::fs::read_dir(conf.with_file_name("lists"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|f| f.file_name().to_string_lossy().contains("Packages"));
        if !have || !gio::NetworkMonitor::default().is_network_available() {
            return Err(tr("Não consegui falar com os servidores. Confira a internet.").into());
        }
        warning =
            Some(if hosts.is_empty() { tr("Uma das fontes do apt falhou.").into() } else { tf!("Sem resposta de {}.", hosts.join(", ")) });
    }
    Ok((plan(&conf)?, warning))
}

fn failed_hosts(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .lines()
        .filter(|l| l.contains("Failed to fetch"))
        .filter_map(|l| l.split("://").nth(1)?.split('/').next().map(String::from))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn first_error(text: &str) -> String {
    let line = text.lines().find_map(|l| l.strip_prefix("E: ").or(l.strip_prefix("dpkg: error: "))).unwrap_or(tr("sem detalhes"));
    line.chars().take(160).collect()
}

#[derive(Debug, PartialEq, Clone)]
struct Package {
    name: String,
    old: Option<String>,
    new: String,
    /// Rótulo do repositório de onde ele vem: "Debian", "Wind". Vazio se não houver.
    origin: String,
}

/// "Inst libc6 [2.41-1] (2.41-2 Debian:testing [amd64])".
fn package(line: &str) -> Option<Package> {
    let rest = line.strip_prefix("Inst ")?;
    let (name, rest) = rest.split_once(' ')?;
    let (old, rest) = match rest.strip_prefix('[') {
        Some(r) => r.split_once("] ").map(|(o, r)| (Some(o.to_string()), r))?,
        None => (None, rest),
    };
    let rest = rest.strip_prefix('(')?;
    let new = rest.split([' ', ')']).next()?;
    // O nome pode ter espaços: "Google LLC:1.0/stable".
    let origin = rest[new.len()..].split(':').next().filter(|o| !o.contains(['[', ')'])).unwrap_or_default().trim();
    Some(Package { name: name.into(), old, new: new.into(), origin: origin.into() })
}

/// O pacote está na lista dos que o apt deixou para trás?
fn waits(plan: &str, name: &str) -> bool {
    let mut lines = plan.lines().skip_while(|l| !l.contains("kept back"));
    lines.next();
    lines.take_while(|l| l.starts_with(' ')).any(|l| l.split_whitespace().any(|w| w == name))
}

/// "3 upgraded, 0 newly installed, 0 to remove and 2 not upgraded."
fn held(plan: &str) -> u32 {
    let line = plan.lines().find(|l| l.ends_with(" not upgraded."));
    line.and_then(|l| l.trim_end_matches(" not upgraded.").rsplit(' ').next()?.parse().ok()).unwrap_or(0)
}

/// Tamanho de cada pacote: "'http://…/foo_1.0_amd64.deb' foo_1.0_amd64.deb 12345 SHA256:…".
fn sizes(text: &str) -> HashMap<String, u64> {
    let of = |l: &str| {
        let mut w = l.strip_prefix('\'')?.split_whitespace().skip(1);
        Some((w.next()?.split('_').next()?.to_string(), w.next()?.parse().ok()?))
    };
    text.lines().filter_map(of).collect()
}

/// Só a versão do programa, sem os números do empacotador: "1:26.3.2-1+b1" vira "26.3.2".
fn short(version: &str) -> &str {
    let v = version.split_once(':').map_or(version, |(_, v)| v);
    let v = v.rsplit_once('-').map_or(v, |(v, _)| v);
    v.split(['+', '~']).next().filter(|s| !s.is_empty()).unwrap_or(v)
}

fn versions(old: Option<&str>, new: &str) -> String {
    match old {
        None => tf!("Novo, {}", short(new)),
        Some(old) if short(old) == short(new) => tf!("{}, correção", short(new)),
        Some(old) => format!("{} → {}", short(old), short(new)),
    }
}

/// Junta os pacotes que são partes da mesma coisa e dá nome aos que a pessoa conhece.
fn group(all: &[Package], sizes: &HashMap<String, u64>, app: impl Fn(&str) -> Option<String>, of: impl Fn(&Package) -> Group) -> Vec<Item> {
    const KERNEL: [&str; 6] = ["linux-image", "linux-headers", "linux-modules", "linux-base", "linux-kbuild", "linux-generic"];
    const MESA: [&str; 7] = ["mesa-", "libgl1-mesa", "libglx-mesa", "libegl-mesa", "libgbm", "libglapi-mesa", "libxatracker"];
    let mut groups: BTreeMap<(Group, &str), Vec<&Package>> = BTreeMap::new();
    let mut out = Vec::new();
    for p in all {
        let own = of(p);
        let is = |list: &[&str]| own != Group::Apps && list.iter().any(|k| p.name.starts_with(k));
        if is(&KERNEL) {
            groups.entry((own, tr("Kernel do Linux"))).or_default().push(p);
        } else if is(&MESA) {
            groups.entry((own, tr("Mesa (placa de vídeo)"))).or_default().push(p);
        } else {
            let name = if p.name == "wind" { Some("Wind".into()) } else { app(&p.name) };
            out.push(Item {
                group: own,
                // As peças do Wind OS são poucas e têm nome próprio.
                part: name.is_none() && own != Group::WindOs,
                icon: if name.is_some() { "app" } else { "package" }.into(),
                name: name.unwrap_or_else(|| p.name.clone()),
                detail: versions(p.old.as_deref(), &p.new),
                bytes: sizes.get(&p.name).copied().unwrap_or(0),
                ..Default::default()
            });
        }
    }
    for ((own, name), list) in groups {
        let kernel = name == tr("Kernel do Linux");
        // O kernel novo chega como outro pacote: o antigo não aparece no plano.
        let main = list.iter().find(|p| p.old.is_some()).unwrap_or(&list[0]);
        out.push(Item {
            group: own,
            name: name.into(),
            detail: versions(main.old.as_deref(), &main.new) + if kernel { tr(", pede para reiniciar") } else { "" },
            bytes: list.iter().filter_map(|p| sizes.get(&p.name)).sum(),
            icon: if kernel { "chip" } else { "package" }.into(),
            restart: kernel,
            ..Default::default()
        });
    }
    out
}

/// Nome do aplicativo que o pacote instala, como aparece no menu.
fn app_name(package: &str) -> Option<String> {
    let base = Path::new("/var/lib/dpkg/info");
    let list = ["", ":amd64"].iter().find_map(|a| std::fs::read_to_string(base.join(format!("{package}{a}.list"))).ok())?;
    let files = list.lines().filter(|l| l.starts_with("/usr/share/applications/") && l.ends_with(".desktop"));
    files
        .filter_map(|f| {
            let kf = glib::KeyFile::new();
            kf.load_from_file(f, glib::KeyFileFlags::KEEP_TRANSLATIONS).ok()?;
            if kf.boolean("Desktop Entry", "NoDisplay").unwrap_or(false) {
                return None;
            }
            kf.locale_string("Desktop Entry", "Name", None).ok().map(|s| s.to_string())
        })
        .next()
}

fn check_flatpak() -> Result<Vec<Item>, String> {
    let run = |args: &[&str]| output(Command::new("flatpak").args(args)).ok_or(tr("O Flatpak não abriu.").to_string());
    let text = |o: &Output| String::from_utf8_lossy(&o.stdout).into_owned();
    if text(&run(&["remotes", "--columns=name"])?).trim().is_empty() {
        return Ok(Vec::new());
    }
    let new = run(&["remote-ls", "--updates", "--columns=ref,name,version,download-size"])?;
    if !new.status.success() {
        return Err(tr("O Flatpak não conseguiu falar com o servidor.").into());
    }
    let old = text(&run(&["list", "--columns=ref,version"])?);
    Ok(flatpaks(&text(&new), &old))
}

fn flatpaks(new: &str, old: &str) -> Vec<Item> {
    // As colunas vêm separadas por tabulação. Aplicativos aparecem como "app/…" ou só pelo nome.
    let have: HashMap<&str, &str> = old.lines().filter_map(|l| l.split_once('\t')).map(|(r, v)| (bare(r), v.trim())).collect();
    new.lines()
        .filter_map(|l| {
            let mut c = l.split('\t').map(str::trim);
            let (r, name, version) = (c.next()?, c.next()?, c.next().unwrap_or_default());
            let bytes = c.next().map_or(0, human);
            let id = bare(r).split('/').next()?;
            // Bibliotecas e traduções que os aplicativos usam.
            let part = r.starts_with("runtime/")
                || [".Platform", ".Sdk", ".Locale", ".GL.", ".Extension", ".codecs", ".openh264"].iter().any(|k| id.contains(k));
            let old = have.get(bare(r)).copied().unwrap_or_default();
            let detail = match (old, version) {
                (_, "") | ("", _) => "Flatpak".into(),
                (o, n) if o == n => tf!("{}, correção", n),
                (o, n) => format!("{o} → {n}"),
            };
            let name = if name.is_empty() { id } else { name };
            Some(Item {
                group: Group::Apps,
                name: name.into(),
                detail,
                bytes,
                icon: if part { "package" } else { "app" }.into(),
                part,
                flatpak: true,
                ..Default::default()
            })
        })
        .collect()
}

fn bare(r: &str) -> &str {
    r.strip_prefix("app/").or(r.strip_prefix("runtime/")).unwrap_or(r)
}

fn check_proton() -> Result<Vec<Item>, String> {
    let sorry = || tr("Não consegui procurar o Proton novo.").to_string();
    let o = output(Command::new(WINDOWS_APPS).args(["atualizacoes", "--procurar"])).filter(|o| o.status.success()).ok_or_else(sorry)?;
    protons(&o.stdout).ok_or_else(sorry)
}

fn protons(json: &[u8]) -> Option<Vec<Item>> {
    #[derive(serde::Deserialize)]
    struct New {
        nome: String,
        de: Option<String>,
        para: String,
        #[serde(default)]
        bytes: u64,
    }
    let all: Vec<New> = serde_json::from_slice(json).ok()?;
    let item = |n: New| Item {
        group: Group::Proton,
        name: n.nome,
        detail: n.de.map_or(n.para.clone(), |d| format!("{d} → {}", n.para)),
        bytes: n.bytes,
        icon: "package".into(),
        ..Default::default()
    };
    Some(all.into_iter().map(item).collect())
}

/// O fwupd só mostra o que serve para as peças deste computador: sem nada compatível, o grupo não aparece.
fn check_firmware() -> Result<Vec<Item>, String> {
    let run = |args: &[&str]| output(Command::new("fwupdmgr").args(args));
    // Diz que falhou também quando a lista já é de hoje: o que vale é a pergunta seguinte.
    run(&["refresh", "--no-metadata-check"]);
    let o = run(&["get-updates", "--json", "--no-metadata-check"]);
    // Computador sem nada que o fwupd conheça responde 2 ou 3, e isso não é um problema para mostrar.
    Ok(o.and_then(|o| firmwares(&o.stdout)).unwrap_or_default())
}

fn firmwares(json: &[u8]) -> Option<Vec<Item>> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase", default)]
    #[derive(Default)]
    struct Device {
        name: String,
        device_id: String,
        version: String,
        flags: Vec<String>,
        releases: Vec<Release>,
    }
    #[derive(serde::Deserialize, Default)]
    #[serde(rename_all = "PascalCase", default)]
    struct Release {
        version: String,
        size: u64,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct All {
        devices: Vec<Device>,
    }
    let all: All = serde_json::from_slice(json).ok()?;
    let item = |d: Device| {
        // A primeira é a mais nova.
        let new = d.releases.first()?;
        is_device(&d.device_id).then(|| Item {
            group: Group::Firmware,
            name: crate::markup::cut(&d.name, 80),
            detail: format!("{} → {}", d.version, new.version),
            bytes: new.size,
            icon: "chip".into(),
            restart: d.flags.iter().any(|f| f == "needs-reboot"),
            device: d.device_id,
            ..Default::default()
        })
    };
    Some(all.devices.into_iter().filter_map(item).collect())
}

/// Como o fwupd nomeia cada peça. O ajudante confere de novo.
fn is_device(id: &str) -> bool {
    id.len() == 40 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

use crate::space::parse as human;
pub use crate::space::size;

// Instalar.

/// Como vai a instalação, para a janela mostrar.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Progress {
    pub percent: f64,
    pub text: String,
    /// `Some("")` terminou bem; outro texto é o que deu errado.
    pub end: Option<String>,
}

fn run_dir() -> PathBuf {
    glib::user_runtime_dir()
}

fn progress_file() -> PathBuf {
    run_dir().join("wind-atualizacao")
}

fn say(p: &Progress) {
    let end = p.end.as_deref().map(|e| format!("fim={}\n", e.replace('\n', " "))).unwrap_or_default();
    let new = run_dir().join("wind-atualizacao.novo");
    if std::fs::write(&new, format!("{:.0}\n{}\n{end}", p.percent, p.text.replace('\n', " "))).is_ok() {
        let _ = std::fs::rename(new, progress_file());
    }
}

/// Uma instalação por vez. O arquivo fica trancado enquanto ela durar.
fn only_one() -> Option<std::fs::File> {
    let f = std::fs::File::options().create(true).append(true).open(run_dir().join("wind-atualizacao.trava")).ok()?;
    (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(f)
}

pub fn installing() -> bool {
    only_one().is_none()
}

pub fn progress() -> Option<Progress> {
    let text = std::fs::read_to_string(progress_file()).ok()?;
    let mut l = text.lines();
    let (percent, text) = (l.next()?.parse().ok()?, l.next()?.to_string());
    Some(Progress { percent, text, end: l.next().and_then(|e| e.strip_prefix("fim=")).map(String::from) })
}

/// Começa a instalação num processo solto da janela: de um grupo ou, sem ele, de tudo.
pub fn install(only: Option<Group>) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let _ = std::fs::remove_file(progress_file());
    let mut c = Command::new(lock::own_program());
    c.arg(INSTALL).args(only.map(Group::key)).stdin(Stdio::null());
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        })
    };
    c.spawn().map(|_| ())
}

/// O processo que instala. Só ele escreve o andamento.
pub fn install_now(only: Option<Group>) -> glib::ExitCode {
    let Some(_one) = only_one() else { return glib::ExitCode::SUCCESS };
    let mut k = known();
    // O que fica para depois.
    // "Tudo" não inclui o firmware.
    let stays = |i: &Item| only.map_or(i.group == Group::Firmware, |g| i.group != g);
    let later: Vec<Item> = k.items.extract_if(.., |i| stays(i)).collect();
    let devices: Vec<String> = k.items.iter().filter(|i| i.group == Group::Firmware).map(|i| i.device.clone()).collect();
    let has = |f: fn(&Item) -> bool| k.items.iter().any(f);
    let (apt, flatpak, proton) = (has(Item::is_apt), has(|i| i.flatpak), has(|i| i.group == Group::Proton));
    // Quanto da barra é de cada um. O apt fica com a maior parte.
    let weight = |on: bool, w: f64| if on { w } else { 0.0 };
    let (a, f, p) = (weight(apt, 4.0), weight(flatpak, 1.0), weight(proton, 2.0));
    let share = |w: f64| 100.0 * w / (a + f + p).max(1.0);
    let mut trouble = Vec::new();
    if apt {
        say(&Progress { text: tr("Esperando a senha de administrador").into(), ..Default::default() });
        match install_apt(only, share(a)) {
            Ok(()) => {}
            Err(e) if e.is_empty() => {
                // A pessoa cancelou a senha: não faz mais nada.
                say(&Progress { end: Some(tr("Nada foi instalado.").into()), ..Default::default() });
                return glib::ExitCode::SUCCESS;
            }
            Err(e) => trouble.push(e),
        }
    }
    if flatpak {
        say(&Progress { percent: share(a).max(5.0), text: tr("Atualizando os Flatpaks").into(), end: None });
        // O próprio Flatpak pede autorização se o sistema exigir.
        match output(Command::new("flatpak").args(["update", "-y", "--noninteractive"])) {
            Some(o) if o.status.success() => {}
            _ => trouble.push(tr("O Flatpak não conseguiu atualizar tudo.").into()),
        }
    }
    if proton && !install_proton(share(a + f), share(p)) {
        trouble.push(tr("O Proton novo não foi instalado. O que você tem continua funcionando.").into());
    }
    if !devices.is_empty() {
        match install_firmware(&devices) {
            Ok(()) => {}
            Err(e) if e.is_empty() => {
                say(&Progress { end: Some(tr("Nada foi instalado.").into()), ..Default::default() });
                return glib::ExitCode::SUCCESS;
            }
            Err(e) => trouble.push(e),
        }
    }
    let mut rest = Known { at: k.at, warning: k.warning.clone(), ..Default::default() };
    if !trouble.is_empty() {
        rest.items = k.items.clone();
        rest.items.extend(later);
        (rest.held, rest.wind_held, rest.along) = (k.held, k.wind_held, k.along.clone());
    } else if only == Some(Group::Firmware) {
        // Nada mudou nos pacotes.
        rest.items.extend(later);
        (rest.held, rest.wind_held, rest.along) = (k.held, k.wind_held, k.along.clone());
    } else if only.is_some() {
        // O grupo pode ter trazido pacotes de outros: calcula de novo o que falta, sem usar a rede.
        rest.items.extend(later.into_iter().filter(|i| !i.is_apt()));
        match private_apt().map_err(|e| e.to_string()).and_then(|c| plan(&c)) {
            Ok(p) => p.put(&mut rest),
            Err(e) => {
                eprintln!("wind-shell: atualizações: {e}");
                if !rest.warning.is_empty() { rest.warning.push('\n'); }
                rest.warning.push_str(tr("Verifique de novo para saber o que falta."));
            }
        }
        sort(&mut rest.items);
    } else {
        rest.items.extend(later);
        (rest.held, rest.wind_held) = (k.held, k.wind_held);
    }
    store(&rest);
    say(&Progress { percent: 100.0, text: tr("Pronto").into(), end: Some(trouble.join(" ")) });
    let body = if !trouble.is_empty() {
        tr("Nem tudo foi instalado. Veja em Configurações.")
    } else if only == Some(Group::Firmware) {
        tr("Reinicie para o firmware novo entrar.")
    } else if k.items.iter().any(|i| i.restart) {
        tr("Reinicie quando puder para usar o kernel novo.")
    } else if k.items.iter().any(Item::is_wind) {
        tr("Saia e entre de novo para usar a Wind nova.")
    } else {
        if !rest.warning.is_empty() {
            tr("Verifique de novo para saber o que falta.")
        } else if rest.held > 0 {
            tr("Há pacotes aguardando.")
        } else if rest.count() == 0 {
            tr("Tudo em dia.")
        } else {
            tr("O resto continua na lista.")
        }
    };
    notify(if trouble.is_empty() { tr("Atualizações instaladas") } else { tr("Atualização incompleta") }, body);
    if trouble.is_empty() { glib::ExitCode::SUCCESS } else { glib::ExitCode::FAILURE }
}

/// Está na tomada, ou não tem bateria?
pub fn plugged() -> bool {
    power_ok(Path::new("/sys/class/power_supply"))
}

fn power_ok(dir: &Path) -> bool {
    let read = |p: &Path, n: &str| std::fs::read_to_string(p.join(n)).unwrap_or_default().trim().to_string();
    let all: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()).collect();
    // A bateria de um mouse ou de um controle não conta.
    let battery = all.iter().any(|p| read(p, "type") == "Battery" && read(p, "scope") != "Device");
    !battery || all.iter().any(|p| read(p, "type") != "Battery" && read(p, "online") == "1")
}

/// Grava o firmware, com a senha. O ajudante confere a tomada e as peças de novo.
fn install_firmware(devices: &[String]) -> Result<(), String> {
    say(&Progress { percent: 5.0, text: tr("Gravando o firmware. Não desligue o computador.").into(), end: None });
    let o = output(Command::new("pkexec").args(["/usr/lib/wind/wind-sistema", "firmware"]).args(devices));
    match o.and_then(|o| o.status.code()) {
        Some(0) => Ok(()),
        Some(126) => Err(String::new()),
        Some(127) => Err(tr("A senha de administrador não foi confirmada.").into()),
        _ => {
            let log = std::fs::read_to_string("/var/log/wind-sistema.log").unwrap_or_default();
            let why = log.lines().rev().find_map(|l| l.strip_prefix("E: ")).unwrap_or(tr("o fwupd não disse por quê"));
            Err(tf!("O firmware não foi trocado: {}.", why.trim_end_matches('.')))
        }
    }
}

/// Baixa e troca o Proton, na pasta da pessoa e sem senha. Ele escreve linhas como "45 Baixando".
fn install_proton(from: f64, share: f64) -> bool {
    say(&Progress { percent: from, text: tr("Atualizando o Proton").into(), end: None });
    let child = Command::new(WINDOWS_APPS).arg("atualizar").stdin(Stdio::null()).stdout(Stdio::piped()).spawn();
    let Ok(mut child) = child else { return false };
    for line in std::io::BufReader::new(child.stdout.take().expect("saída ligada acima")).lines().map_while(Result::ok) {
        if let Some((n, text)) = line.split_once(' ')
            && let Ok(n) = n.parse::<f64>()
        {
            say(&Progress { percent: from + share * (n / 100.0).clamp(0.0, 1.0), text: format!("Proton: {text}"), end: None });
        }
    }
    child.wait().is_ok_and(|s| s.success())
}

/// Erro vazio quer dizer que a pessoa cancelou.
fn install_apt(only: Option<Group>, share: f64) -> Result<(), String> {
    let begin = std::time::SystemTime::now();
    let mut child = Command::new("pkexec")
        .args([HELPER, only.map_or("tudo", Group::key)])
        .stdin(Stdio::null())
        .spawn()
        .map_err(|_| tr("Falta o programa pkexec para pedir a senha.").to_string())?;
    let status = loop {
        if let Ok(Some(s)) = child.try_wait() {
            break s;
        }
        let fresh = std::fs::metadata(HELPER_PROGRESS).and_then(|m| m.modified()).is_ok_and(|t| t >= begin);
        if fresh && let Some((percent, text)) = apt_status(&std::fs::read_to_string(HELPER_PROGRESS).unwrap_or_default()) {
            say(&Progress { percent: percent * share / 100.0, text, end: None });
        }
        std::thread::sleep(Duration::from_millis(400));
    };
    match status.code() {
        Some(0) => Ok(()),
        // 126 é cancelado e 127 é sem autorização (senha errada até o fim, por exemplo).
        Some(126) => Err(String::new()),
        Some(127) => Err(tr("A senha de administrador não foi confirmada.").into()),
        Some(75) => Err(tr("Outro programa está instalando pacotes. Tente de novo quando ele terminar.").into()),
        _ => {
            let log = std::fs::read_to_string(HELPER_LOG).unwrap_or_default();
            Err(match first_error(&log) {
                _ if log.lines().any(|l| l == "E: PONTO") => {
                    tr("Não consegui criar o ponto de restauração, então não atualizei nada. Veja a página Restauração.").into()
                }
                e if e.to_lowercase().contains("lock") => {
                    tr("Outro programa está instalando pacotes. Tente de novo quando ele terminar.").into()
                }
                // O ajudante usa "--no-remove" ao atualizar um grupo só.
                e if only.is_some()
                    && ["remove is disabled", "unable to correct", "unmet dep"].iter().any(|t| e.to_lowercase().contains(t)) =>
                {
                    tr("Esta parte não vai sozinha: precisaria remover outros pacotes. Nada mudou.").into()
                }
                e => tf!("O apt parou: {}.", e),
            })
        }
    }
}

/// Última linha do andamento do apt: "pmstatus:pacote:45.5:Unpacking pacote". Baixar é a primeira metade.
fn apt_status(text: &str) -> Option<(f64, String)> {
    let line = text.lines().rev().find(|l| l.starts_with("dlstatus:") || l.starts_with("pmstatus:") || l.starts_with("etapa:"))?;
    let mut p = line.splitn(4, ':');
    let (kind, what, percent) = (p.next()?, p.next()?, p.next().and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0));
    // A linha "etapa" separa ler as listas (5% da barra), baixar e instalar.
    let installing = text.lines().any(|l| l == "etapa:instalar");
    Some(match kind {
        "etapa" if what == "ponto" => (0.0, tr("Criando um ponto de restauração").into()),
        "etapa" if what == "esperar" => (0.0, tr("Esperando outro programa terminar de instalar").into()),
        "pmstatus" => (55.0 + percent * 0.45, tf!("Instalando {}", what.split(':').next().unwrap_or(what))),
        "dlstatus" if installing => (5.0 + percent * 0.5, tr("Baixando").into()),
        _ if installing => (5.0, tr("Baixando").into()),
        _ => (percent * 0.05, tr("Conferindo as versões").into()),
    })
}

fn notify(title: &str, body: &str) {
    let hints: HashMap<String, glib::Variant> =
        HashMap::from([("desktop-entry".into(), "io.github.elias001011.Wind.Configuracoes".to_variant())]);
    let args = ("Wind", 0u32, "wind-configuracoes", title, body, Vec::<String>::new(), hints, -1i32).to_variant();
    if let Ok(c) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        let _ = c.call_sync(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "Notify",
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            3000,
            gio::Cancellable::NONE,
        );
    }
}

// Procurar sozinho, só com a chave ligada.

const DAY: i64 = 24 * 60 * 60;
/// Espera depois de entrar na sessão, e entre tentativas quando a hora não é boa.
const SETTLE: i64 = 5 * 60;
const LATER: i64 = 30 * 60;

pub struct Schedule {
    config: Config,
    notices: Rc<Notices>,
    dock: Rc<dock::Dock>,
    /// Muda quando a chave é mexida: uma espera antiga não vale mais.
    round: Cell<u32>,
    on: Cell<bool>,
}

impl Schedule {
    pub fn new(config: Config, notices: Rc<Notices>, dock: Rc<dock::Dock>) -> Rc<Self> {
        let me = Rc::new(Schedule { config, notices, dock, round: Cell::new(0), on: Cell::new(false) });
        me.reload();
        me
    }

    pub fn reload(self: &Rc<Self>) {
        let on = self.config.get().check_updates && std::env::var_os("WIND_NESTED").is_none();
        if self.on.replace(on) == on {
            return;
        }
        self.round.set(self.round.get() + 1);
        if on {
            self.wait(due(known().at, now()));
        }
    }

    fn wait(self: &Rc<Self>, seconds: i64) {
        // WIND_PROCURAR_S existe para os testes não esperarem um dia.
        let seconds = std::env::var("WIND_PROCURAR_S").ok().and_then(|s| s.parse().ok()).unwrap_or(seconds);
        let (me, mine) = (Rc::downgrade(self), self.round.get());
        glib::timeout_add_seconds_local_once(seconds.max(1) as u32, move || {
            if let Some(me) = me.upgrade().filter(|m| m.round.get() == mine) {
                glib::spawn_future_local(async move { me.look(mine).await });
            }
        });
    }

    async fn look(self: Rc<Self>, mine: u32) {
        let net = gio::NetworkMonitor::default();
        // Não atrapalha um jogo nem gasta internet de celular.
        if self.dock.fullscreen() || !net.is_network_available() || net.is_network_metered() || installing() {
            return self.wait(LATER);
        }
        let before = known();
        let program = lock::own_program();
        let args = ["nice".as_ref(), "-n19".as_ref(), program.as_os_str(), CHECK.as_ref()];
        let done = match gio::Subprocess::newv(&args, gio::SubprocessFlags::NONE) {
            Ok(p) => p.wait_check_future().await.is_ok(),
            Err(_) => false,
        };
        // A pessoa desligou a chave no meio.
        if self.round.get() != mine {
            return;
        }
        let k = known();
        if done && k.count() > 0 && k.items != before.items {
            let n = k.count();
            let title = if n == 1 { tr("1 atualização").into() } else { tf!("{} atualizações", n) };
            let size = size(k.bytes());
            let body = if size.is_empty() { tr("Clique para ver.").into() } else { tf!("{} para baixar. Clique para ver.", size) };
            self.notices.say("restart", &title, &body, Some(Rc::new(|| crate::settings_page("atualizacoes"))));
        }
        self.wait(if done { DAY } else { LATER });
    }
}

/// Segundos até a próxima busca.
fn due(last: Option<i64>, now: i64) -> i64 {
    last.map_or(SETTLE, |l| (l + DAY - now).clamp(SETTLE, DAY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_o_plano_do_apt() {
        let p = package("Inst libc6 [2.41-1] (2.41-2 Debian:testing [amd64]) []").unwrap();
        assert_eq!(p, Package { name: "libc6".into(), old: Some("2.41-1".into()), new: "2.41-2".into(), origin: "Debian".into() });
        assert_eq!(package("Inst linux-image-7.3.9 (7.3.9-1 Debian:testing [amd64])").unwrap().old, None);
        assert_eq!(package("Conf libc6 (2.41-2 Debian:testing [amd64])"), None);
        assert_eq!(held("x\n3 upgraded, 0 newly installed, 0 to remove and 12 not upgraded.\nInst a"), 12);
    }

    #[test]
    fn tamanhos() {
        let s = sizes("Reading...\n'http://a/pool/foo_1.0_amd64.deb' foo_1.0_amd64.deb 12345 SHA256:aa\n");
        assert_eq!(s.get("foo"), Some(&12345));
        assert_eq!([0, 900, 412_300_000, 1_340_000_000].map(size), ["", "1 kB", "412 MB", "1,3 GB"]);
        assert_eq!(human("102.4\u{a0}MB"), 102_400_000);
    }

    #[test]
    fn versoes_curtas() {
        assert_eq!(versions(Some("1:26.3.1-1+b1"), "1:26.3.2-1"), "26.3.1 → 26.3.2");
        assert_eq!(versions(Some("2.41-1"), "2.41-2"), "2.41, correção");
        assert_eq!(versions(None, "7.3.9-1"), "Novo, 7.3.9");
    }

    #[test]
    fn junta_kernel_e_mesa() {
        let p =
            |n: &str, o: Option<&str>, v: &str| Package { name: n.into(), old: o.map(Into::into), new: v.into(), origin: "Debian".into() };
        let all = [
            p("linux-image-7.3.9-amd64", None, "7.3.9-1"),
            p("linux-image-amd64", Some("7.3.8-1"), "7.3.9-1"),
            p("libgbm1", Some("26.3.1-1"), "26.3.2-1"),
            p("mesa-vulkan-drivers", Some("26.3.1-1"), "26.3.2-1"),
            p("steam-launcher", Some("1:1.0.0.84"), "1:1.0.0.85"),
            p("libc6", Some("2.41-1"), "2.41-2"),
        ];
        let sizes = HashMap::from([("linux-image-7.3.9-amd64".into(), 96), ("libgbm1".into(), 1), ("mesa-vulkan-drivers".into(), 2)]);
        let g = group(&all, &sizes, |n| (n == "steam-launcher").then(|| "Steam".into()), |_| Group::System);
        let find = |n: &str| g.iter().find(|i| i.name == n).unwrap();
        assert_eq!(g.len(), 4);
        assert_eq!(find("Kernel do Linux").detail, "7.3.8 → 7.3.9, pede para reiniciar");
        assert!(find("Kernel do Linux").restart && find("Kernel do Linux").bytes == 96);
        assert_eq!(find("Mesa (placa de vídeo)").bytes, 3);
        assert_eq!(find("Steam").detail, "1.0.0.84 → 1.0.0.85");
        assert!(find("libc6").part && !find("Steam").part);
    }

    #[test]
    fn cada_pacote_no_seu_grupo() {
        let distro = ["debian".to_string()];
        let of = |l: &str| package(l).map(|p| Group::of(&p.name, &p.origin, &distro)).unwrap();
        assert_eq!(of("Inst wind [0.5.0] (0.6.0 Wind:stable [amd64])"), Group::Wind);
        assert_eq!(of("Inst wind [0.5.0] (0.6.0 [amd64])"), Group::Wind);
        assert_eq!(of("Inst windos-jogos [1] (2 WindOS:stable [all])"), Group::WindOs);
        assert_eq!(of("Inst libc6 [2.41-1] (2.41-2 Debian:testing, Debian:unstable [amd64]) []"), Group::System);
        assert_eq!(of("Inst firefox [1] (2 Debian Backports:stable-backports [amd64])"), Group::System);
        assert_eq!(of("Inst chrome [1] (2 Google LLC:1.0/stable [amd64])"), Group::Apps);
        assert_eq!(of("Inst brave-origin [1] (2 Brave Software:stable [amd64])"), Group::Apps);
        assert_eq!(of("Inst avulso [1] (2 stable [amd64])"), Group::Apps);
        assert_eq!(Group::ALL.map(|g| Group::from_key(g.key())), Group::ALL.map(Some));
        assert_eq!(Group::from_key("tudo; rm"), None);
    }

    #[test]
    fn a_wind_que_espera() {
        let plan = "Reading...\nThe following packages have been kept back:\n  libfoo1 wind\n  zlib1g\nThe following packages will be upgraded:\n  windos\n";
        assert!(waits(plan, "wind") && waits(plan, "zlib1g") && !waits(plan, "windos") && !waits("", "wind"));
    }

    #[test]
    fn reads_firmware_and_wants_the_plug() {
        let id = "4bde70ba4e39b28f9eab1628f9dd6e6244c03027";
        let json = format!(
            r#"{{"Devices":[{{"Name":"System Firmware","DeviceId":"{id}","Version":"1.2","Flags":["internal","needs-reboot"],"Releases":[{{"Version":"1.4","Size":900}},{{"Version":"1.3"}}]}},
            {{"Name":"x","DeviceId":"$(id)","Version":"1","Releases":[{{"Version":"2"}}]}},{{"Name":"y","DeviceId":"{id}","Releases":[]}}]}}"#
        );
        let all = firmwares(json.as_bytes()).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].detail.as_str(), all[0].bytes, all[0].restart, all[0].is_apt()), ("1.2 → 1.4", 900, true, false));
        assert_eq!(firmwares(b"No updates"), None);
        let dir = std::env::temp_dir().join(format!("wind-tomada-{}", std::process::id()));
        let put = |n: &str, files: &[(&str, &str)]| {
            std::fs::create_dir_all(dir.join(n)).unwrap();
            files.iter().for_each(|(f, t)| std::fs::write(dir.join(n).join(f), t).unwrap());
        };
        put("mouse", &[("type", "Battery\n"), ("scope", "Device\n")]);
        assert!(power_ok(&dir));
        put("BAT0", &[("type", "Battery\n")]);
        put("AC", &[("type", "Mains\n"), ("online", "0\n")]);
        assert!(!power_ok(&dir));
        put("AC", &[("online", "1\n")]);
        assert!(power_ok(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_new_protons() {
        let all = protons(br#"[{"codigo":"cachyos","nome":"Proton do CachyOS","de":"10.0-1","para":"10.0-2","bytes":5},{"codigo":"ge","nome":"GE","de":null,"para":"GE-10"}]"#).unwrap();
        assert_eq!((all[0].detail.as_str(), all[0].bytes, all[1].detail.as_str()), ("10.0-1 → 10.0-2", 5, "GE-10"));
        assert!(all.iter().all(|i| !i.is_apt()));
        assert_eq!(protons(b"[]"), Some(Vec::new()));
        assert_eq!(protons(b"erro"), None);
    }

    #[test]
    fn separa_aplicativo_de_biblioteca_no_flatpak() {
        let new =
            "com.discordapp.Discord/x86_64/stable\tDiscord\t0.0.119\t102.0 MB\norg.gnome.Platform/x86_64/49\tGNOME Platform\t\t300 MB\n";
        let f = flatpaks(new, "com.discordapp.Discord/x86_64/stable\t0.0.118\n");
        assert_eq!((f[0].name.as_str(), f[0].detail.as_str(), f[0].part), ("Discord", "0.0.118 → 0.0.119", false));
        assert!(f[1].part);
    }

    #[test]
    fn andamento() {
        assert_eq!(apt_status("etapa:listas\n"), Some((0.0, "Conferindo as versões".into())));
        let (p, t) = apt_status("etapa:listas\ndlstatus:1:50.0:x\netapa:instalar\ndlstatus:1:100:Retrieving\n").unwrap();
        assert_eq!((p, t.as_str()), (55.0, "Baixando"));
        let (p, t) = apt_status("etapa:instalar\npmstatus:libc6:100.0:Installed libc6 (amd64)\nlixo").unwrap();
        assert_eq!((p, t.as_str()), (100.0, "Instalando libc6"));
        assert_eq!(apt_status(""), None);
    }

    #[test]
    fn proxima_busca() {
        assert_eq!(due(None, 1000), SETTLE);
        assert_eq!(due(Some(1000), 1000 + DAY * 3), SETTLE);
        assert_eq!(due(Some(1000), 1000), DAY);
        // Relógio que andou para trás não adia para sempre.
        assert_eq!(due(Some(1_000_000_000), 0), DAY);
    }

    #[test]
    fn fontes_que_falharam() {
        let t = "W: Failed to fetch https://repo.steampowered.com/steam/dists/stable/InRelease  Could not resolve\nE: x";
        assert_eq!(failed_hosts(t), ["repo.steampowered.com"]);
        assert_eq!(first_error("W: a\nE: Unable to lock\n"), "Unable to lock");
    }
}
