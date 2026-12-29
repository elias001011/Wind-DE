//! Aplicativos instalados: lista, categorias, busca e abertura.

use crate::games;
use crate::i18n::tr;
use crate::ui::Entry;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct App {
    pub id: String,
    pub name: String,
    pub category: &'static str,
    key: String,
    extra: String,
    pub info: gio::AppInfo,
}

/// Tira acentos e maiúsculas para "configuracoes" achar "Configurações".
pub fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

pub fn find(id: &str) -> Option<gio::AppInfo> {
    gio_unix::DesktopAppInfo::new(id).map(|d| d.upcast())
}

fn desktop(info: &gio::AppInfo) -> Option<&gio_unix::DesktopAppInfo> {
    info.downcast_ref()
}

fn category(info: &gio::AppInfo) -> &'static str {
    let cats = desktop(info).and_then(|d| d.categories()).unwrap_or_default();
    let has = |c: &str| cats.split(';').any(|x| x == c);
    for (key, label) in [
        ("Game", tr("Jogos")),
        ("Network", tr("Internet")),
        ("Development", tr("Programação")),
        ("Graphics", tr("Gráficos")),
        ("AudioVideo", tr("Áudio e vídeo")),
        ("Audio", tr("Áudio e vídeo")),
        ("Video", tr("Áudio e vídeo")),
        ("Office", tr("Escritório")),
        ("Education", tr("Educação")),
        ("Science", tr("Educação")),
        ("Settings", tr("Sistema")),
        ("System", tr("Sistema")),
        ("Utility", tr("Acessórios")),
    ] {
        if has(key) {
            return label;
        }
    }
    tr("Outros")
}

fn build(info: gio::AppInfo) -> Option<App> {
    let id = info.id()?.to_string();
    let name = info.display_name().to_string();
    let mut extra = String::new();
    if let Some(d) = desktop(&info) {
        for k in d.keywords() {
            extra.push_str(&k);
            extra.push(' ');
        }
        extra.push_str(&d.generic_name().unwrap_or_default());
    }
    if let Some(bin) = info.executable()
        && let Some(file) = bin.file_name()
    {
        extra.push(' ');
        extra.push_str(&file.to_string_lossy());
    }
    Some(App { key: fold(&name), extra: fold(&extra), category: category(&info), id, name, info })
}

/// Todos os aplicativos visíveis, em ordem alfabética.
pub fn all() -> Vec<App> {
    let phone = std::cell::OnceCell::new();
    // As peças do KDE Connect além da janela dele só aparecem com o celular ligado nas configurações.
    let useful =
        |a: &gio::AppInfo| !a.id().is_some_and(|i| crate::phone::EXTRAS.contains(&i.as_str())) || *phone.get_or_init(crate::phone::wanted);
    let mut v: Vec<App> = gio::AppInfo::all().into_iter().filter(|a| a.should_show() && useful(a)).filter_map(build).collect();
    v.sort_by(|a, b| a.key.cmp(&b.key));
    v.dedup_by(|a, b| a.id == b.id);
    v
}

/// Quanto menor a nota, melhor o resultado. `None` quando não combina.
fn score(app: &App, q: &str) -> Option<u8> {
    let word_start = |s: &str| s.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q));
    if app.key.starts_with(q) {
        Some(0)
    } else if word_start(&app.key) {
        Some(1)
    } else if q.chars().count() > 1 && app.key.contains(q) {
        Some(2)
    } else if q.chars().count() > 1 && word_start(&app.extra) {
        Some(3)
    } else {
        None
    }
}

pub fn search<'a>(apps: &'a [App], query: &str, limit: usize) -> Vec<&'a App> {
    let q = fold(query.trim());
    let mut hits: Vec<_> = apps.iter().filter_map(|a| score(a, &q).map(|s| (s, a))).collect();
    hits.sort_by_key(|(s, _)| *s);
    hits.into_iter().take(limit).map(|(_, a)| a).collect()
}

/// O terminal da dock, do botão direito e do atalho Ctrl + Alt + T. Primeiro os que vêm com a Wind e com o Debian.
pub fn terminal() -> Option<gio::AppInfo> {
    let known = [
        "org.gnome.Ptyxis",
        "org.gnome.Terminal",
        "org.gnome.Console",
        "com.mitchellh.ghostty",
        "org.kde.konsole",
        "kitty",
        "Alacritty",
        "foot",
    ];
    known.iter().find_map(|id| find(&format!("{id}.desktop"))).or_else(|| {
        gio::AppInfo::all().into_iter().find(|a| {
            let of = desktop(a).and_then(|d| d.categories()).unwrap_or_default();
            a.should_show() && of.split(';').any(|c| c == "TerminalEmulator")
        })
    })
}

/// O monitor do sistema instalado, para o atalho Ctrl + Shift + Esc.
pub fn monitor() -> Option<gio::AppInfo> {
    let known = [
        "org.gnome.Resources",
        "net.nokyan.Resources",
        "io.missioncenter.MissionCenter",
        "org.gnome.SystemMonitor",
        "org.kde.plasma-systemmonitor",
    ];
    known.iter().find_map(|id| find(&format!("{id}.desktop"))).or_else(|| {
        gio::AppInfo::all().into_iter().find(|a| {
            let of = desktop(a).and_then(|d| d.categories()).unwrap_or_default();
            a.should_show() && of.split(';').any(|c| c == "Monitor") && of.split(';').any(|c| c == "System")
        })
    })
}

/// Descobre o aplicativo dono de uma janela a partir do app_id dela.
pub fn for_window(app_id: &str) -> Option<gio::AppInfo> {
    if app_id.is_empty() {
        return None;
    }
    if let Some(i) = find(&format!("{app_id}.desktop")) {
        return Some(i);
    }
    let want = app_id.to_lowercase();
    gio::AppInfo::all().into_iter().find(|a| {
        let stem = a.id().map(|i| i.trim_end_matches(".desktop").to_lowercase()).unwrap_or_default();
        let class = desktop(a).and_then(|d| d.startup_wm_class()).map(|s| s.to_lowercase());
        stem == want || class.as_deref() == Some(&want) || stem.rsplit('.').next() == Some(want.as_str())
    })
}

/// Ícone para janelas sem arquivo .desktop. Jogos da Steam têm o ícone guardado como steam_icon_N.
pub fn icon_for_unknown(app_id: &str) -> gio::Icon {
    let steam = app_id.replace("steam_app_", "steam_icon_");
    gio::ThemedIcon::from_names(&[&steam, &app_id.to_lowercase(), "application-x-executable"]).upcast()
}

/// Contexto de abertura sem os ajustes da interface, para eles não vazarem para os programas.
fn context() -> Option<gdk::AppLaunchContext> {
    let ctx = gdk::Display::default()?.app_launch_context();
    for (key, _) in wind_ui::style::OWN_ENV {
        ctx.unsetenv(key);
    }
    Some(ctx)
}

/// Um jogo da página Jogos abre com o que foi escolhido para ele. O resto abre como sempre.
fn ready(info: &gio::AppInfo) -> (gio::AppInfo, Option<gdk::AppLaunchContext>) {
    let ctx = context();
    let (Some(d), Some(c)) = (games::dress(info), &ctx) else { return (info.clone(), ctx) };
    d.env.iter().for_each(|(k, v)| c.setenv(k, v));
    if d.boost {
        c.connect_launched(|_, _, data| {
            if let Ok(Some(pid)) = glib::VariantDict::new(Some(data)).lookup::<i32>("pid") {
                games::boost(pid as u32);
            }
        });
    }
    (d.info.upcast(), ctx)
}

pub fn launch(info: &gio::AppInfo) {
    let (info, ctx) = ready(info);
    if let Err(e) = info.launch(&[], ctx.as_ref()) {
        eprintln!("wind-shell: não consegui abrir {}: {e}", info.display_name());
    }
}

/// Entre aspas, como a especificação do campo Exec pede.
pub fn quote(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' | '`' | '$' | '\\' => out.extend(['\\', c]),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out + "\""
}

/// O que o próprio aplicativo oferece no menu dele, como "Nova janela anônima".
pub fn actions(info: &gio::AppInfo) -> Vec<Entry> {
    let Some(d) = desktop(info) else { return Vec::new() };
    let all = d.list_actions();
    all.iter()
        .map(|a| {
            let (d, a, name) = (d.clone(), a.to_string(), d.action_name(a).to_string());
            let open = move || {
                let (info, ctx) = ready(d.upcast_ref());
                desktop(&info).unwrap_or(&d).launch_action(&a, ctx.as_ref());
            };
            (name, Box::new(open) as Box<dyn Fn()>)
        })
        .filter(|(name, _)| !name.is_empty())
        .take(8)
        .collect()
}

pub fn file(info: &gio::AppInfo) -> Option<PathBuf> {
    desktop(info)?.filename()
}

/// Abre a pasta no aplicativo de arquivos, com o item já selecionado se ele souber fazer isso.
pub fn show_in_folder(path: &Path) {
    let (uri, folder) = (gio::File::for_path(path).uri(), path.parent().map(|p| gio::File::for_path(p).uri()));
    glib::spawn_future_local(async move {
        let asked = async {
            let bus = gio::bus_get_future(gio::BusType::Session).await?;
            let args = (vec![uri.as_str()], "").to_variant();
            let (name, at) = ("org.freedesktop.FileManager1", "/org/freedesktop/FileManager1");
            bus.call_future(Some(name), at, name, "ShowItems", Some(&args), None, gio::DBusCallFlags::NONE, 5000).await
        };
        if asked.await.is_err()
            && let Some(f) = folder
        {
            open_uri(&f);
        }
    });
}

pub fn open_uri(uri: &str) {
    let uri = uri.to_string();
    glib::spawn_future_local(async move {
        if let Err(e) = gio::AppInfo::launch_default_for_uri_future(&uri, context().as_ref()).await {
            eprintln!("wind-shell: não consegui abrir {uri}: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, extra: &str) -> App {
        let info = gio::AppInfo::create_from_commandline("true", Some(name), gio::AppInfoCreateFlags::NONE).unwrap();
        App { id: name.into(), name: name.into(), category: "Outros", key: fold(name), extra: fold(extra), info }
    }

    #[test]
    fn busca_ignora_acento_e_maiuscula() {
        let apps = [app("Configurações", ""), app("Calculadora", "")];
        assert_eq!(search(&apps, "CONFIGURACOES", 5)[0].name, "Configurações");
    }

    #[test]
    fn nome_vem_antes_de_palavra_chave() {
        let apps = [app("Foot", "terminal"), app("Meu Terminal", ""), app("Terminal", "")];
        let names: Vec<_> = search(&apps, "term", 5).iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Terminal", "Meu Terminal", "Foot"]);
    }

    #[test]
    fn busca_sem_resultado_fica_vazia() {
        assert!(search(&[app("Arquivos", "")], "xyz", 5).is_empty());
    }
}
