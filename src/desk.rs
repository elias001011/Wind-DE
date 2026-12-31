//! Ícones na área de trabalho: os arquivos da pasta Área de Trabalho e a lixeira.
//! Só existe com a opção ligada; desligada, não há janela nem nada olhando a pasta.

use crate::config::{Config, IconSize};
use crate::i18n::tr;
use crate::notices::Notices;
use crate::ui::{self, px};
use crate::{apps, images};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

/// Mais do que isso não cabe nas telas comuns.
const MOST: usize = 200;

pub struct Desk {
    app: gtk::Application,
    config: Config,
    notices: Rc<Notices>,
    /// Abre o menu da área de trabalho.
    ground: Rc<dyn Fn()>,
    open: RefCell<Option<Open>>,
}

struct Open {
    window: gtk::ApplicationWindow,
    grid: gtk::Grid,
    size: IconSize,
    /// Avisam quando a pasta ou a lixeira muda.
    _watch: Vec<gio::FileMonitor>,
    round: Rc<Cell<u32>>,
}

#[derive(Clone)]
struct Item {
    name: String,
    icon: Option<gio::Icon>,
    /// Imagem para mostrar no lugar do ícone.
    picture: Option<PathBuf>,
    target: Target,
}

#[derive(Clone)]
enum Target {
    File(PathBuf),
    App(PathBuf),
    Trash,
}

fn folder() -> Option<PathBuf> {
    // Sem uma pasta própria, o sistema responde com a pasta pessoal inteira.
    glib::user_special_dir(glib::UserDirectory::Desktop).filter(|d| *d != glib::home_dir())
}

/// Quem criou o atalho foi a Wind: some junto com o aplicativo.
const MARK: &str = "X-Wind-Atalho=true";

/// Dá para pôr atalhos e arquivos na área de trabalho agora?
pub fn takes_files(config: &Config) -> bool {
    config.get().windows.icons && folder().is_some()
}

/// Cria o atalho de um aplicativo. Se já houver um, troca por este.
pub fn shortcut(file: &Path) -> std::io::Result<()> {
    shortcut_in(&folder().ok_or(std::io::ErrorKind::NotFound)?, file)
}

fn shortcut_in(dir: &Path, file: &Path) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let name = file.file_name().and_then(|n| n.to_str()).ok_or(std::io::ErrorKind::InvalidInput)?;
    let original = dir.join(name);
    let ours = original.symlink_metadata().is_ok_and(|m| m.is_file())
        && images::read_regular(&original, 1024 * 1024).is_some_and(|t| String::from_utf8_lossy(&t).lines().any(|l| l == MARK));
    let target = if ours { original } else { dir.join(free_in(dir, name)) };
    let text = std::fs::read_to_string(file)?.replacen("[Desktop Entry]\n", &format!("[Desktop Entry]\n{MARK}\n"), 1);
    let temp = dir.join(format!(".wind-{}.desktop", glib::uuid_string_random()));
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o755).open(&temp)?;
    let result = out.write_all(text.as_bytes()).and_then(|_| {
        drop(out);
        if ours { std::fs::rename(&temp, &target) } else { rename_new(&temp, &target) }
    });
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

/// Linux: nunca substituir o destino se outro processo acabou de criá-lo.
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    if unsafe { libc::renameat2(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_NOREPLACE) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// O aplicativo saiu: o atalho que a Wind criou para ele sai também.
pub fn forget(file: &Path) {
    let Some(at) = folder().map(|d| d.join(file.file_name().unwrap_or_default())) else { return };
    if std::fs::read_to_string(&at).is_ok_and(|t| t.lines().any(|l| l == MARK)) {
        let _ = std::fs::remove_file(at);
    }
}

/// O nome serve para uma pasta?
pub fn good_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && n.len() < 250 && !n.contains('/') && n != "." && n != ".."
}

/// O nome pedido, ou "nome (2)" se já existir um igual.
pub fn free_name(name: &str) -> String {
    folder().map_or(name.into(), |d| free_in(&d, name))
}

fn free_in(dir: &Path, name: &str) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let taken = |n: &str| dir.join(n).symlink_metadata().is_ok();
    std::iter::once(name.to_string()).chain((2..).map(|i| format!("{stem} ({i}){ext}"))).find(|n| !taken(n)).unwrap_or_default()
}

pub fn create_folder(name: &str) -> std::io::Result<()> {
    if !good_name(name) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    std::fs::create_dir(folder().ok_or(std::io::ErrorKind::NotFound)?.join(name.trim()))
}

/// Muda o nome de um item da área de trabalho. Nunca troca o que já existe. Num atalho muda o nome que aparece.
fn rename(at: &Path, name: &str) -> std::io::Result<()> {
    if !good_name(name) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    if at.extension().is_some_and(|e| e == "desktop") {
        const GROUP: &str = "Desktop Entry";
        let kf = glib::KeyFile::new();
        let keep = glib::KeyFileFlags::KEEP_COMMENTS | glib::KeyFileFlags::KEEP_TRANSLATIONS;
        kf.load_from_file(at, keep).map_err(std::io::Error::other)?;
        // As traduções do nome antigo passariam na frente do que a pessoa escreveu.
        for k in kf.keys(GROUP).map_err(std::io::Error::other)?.iter().filter(|k| k.starts_with("Name[")) {
            let _ = kf.remove_key(GROUP, k);
        }
        kf.set_string(GROUP, "Name", name.trim());
        let mode = at.metadata()?.permissions();
        kf.save_to_file(at).map_err(std::io::Error::other)?;
        return std::fs::set_permissions(at, mode);
    }
    let to = at.with_file_name(name.trim());
    if to == at {
        return Ok(());
    }
    if to.symlink_metadata().is_ok() {
        return Err(std::io::Error::other(tr("Já existe algo com esse nome.")));
    }
    rename_new(at, &to)
}

/// Põe na área de trabalho o que um aplicativo de arquivos copiou ou recortou. Devolve os nomes que não deram certo.
/// Pode demorar: chame fora da linha principal.
pub fn paste(text: &str) -> Vec<String> {
    folder().map(|d| paste_in(&d, text)).unwrap_or_default()
}

fn paste_in(dir: &Path, text: &str) -> Vec<String> {
    let mut left = Vec::new();
    let cut = text.lines().next() == Some("cut");
    for uri in text.lines().map(str::trim).filter(|l| l.contains("://")) {
        let from = gio::File::for_uri(uri);
        let name = from.basename().unwrap_or_default().to_string_lossy().into_owned();
        // O que está em outro computador ou no lixo passa pelo aplicativo de arquivos.
        let Some(from) = from.path().filter(|p| p.symlink_metadata().is_ok()) else {
            left.push(name);
            continue;
        };
        if cut && from.parent() == Some(dir) {
            continue;
        }
        let to = dir.join(free_in(dir, &name));
        // Uma pasta não cabe dentro dela mesma.
        let real_dir = from.symlink_metadata().is_ok_and(|m| m.is_dir());
        let inside = real_dir
            && match (dir.canonicalize(), from.canonicalize()) {
                (Ok(d), Ok(f)) => d.starts_with(f),
                _ => true,
            };
        let done = if inside {
            false
        } else if cut && rename_new(&from, &to).is_ok() {
            true
        } else if copy(&from, &to).is_err() {
            false
        } else if cut {
            // Se não foi possível tirar da origem, não diga que o recorte terminou.
            if real_dir { std::fs::remove_dir_all(&from).is_ok() } else { std::fs::remove_file(&from).is_ok() }
        } else {
            true
        };
        if !done {
            left.push(name);
        }
    }
    left
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    let m = from.symlink_metadata()?;
    if m.is_symlink() {
        return std::os::unix::fs::symlink(std::fs::read_link(from)?, to);
    }
    if m.is_dir() {
        std::fs::create_dir(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy(&e.path(), &to.join(e.file_name()))?;
        }
        return std::fs::set_permissions(to, m.permissions());
    }
    if !m.is_file() {
        return Err(std::io::ErrorKind::Unsupported.into());
    }
    use std::os::unix::fs::OpenOptionsExt;
    let mut input = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW).open(from)?;
    if !input.metadata()?.is_file() {
        return Err(std::io::ErrorKind::Unsupported.into());
    }
    let mut output = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(to)?;
    std::io::copy(&mut input, &mut output)?;
    output.set_permissions(m.permissions())
}

fn trash() -> PathBuf {
    glib::user_data_dir().join("Trash/files")
}

impl Desk {
    pub fn new(app: &gtk::Application, config: Config, notices: Rc<Notices>, ground: impl Fn() + 'static) -> Rc<Self> {
        Rc::new(Desk { app: app.clone(), config, notices, ground: Rc::new(ground), open: RefCell::default() })
    }

    /// Mostra, esconde ou refaz conforme as preferências.
    pub fn apply(self: &Rc<Self>) {
        let w = self.config.get().windows;
        if self.open.borrow().as_ref().is_some_and(|o| w.icons && o.size == w.icon_size) {
            return self.refresh();
        }
        if let Some(o) = self.open.take() {
            o.window.destroy();
        }
        if !w.icons {
            return;
        }
        let window = gtk::ApplicationWindow::builder().application(&self.app).css_classes(["wind-desk"]).resizable(false).build();
        window.init_layer_shell();
        window.set_namespace(Some("wind-icones"));
        window.set_layer(Layer::Bottom);
        window.set_keyboard_mode(KeyboardMode::OnDemand);
        window.set_exclusive_zone(0);
        window.set_monitor(ui::main_monitor().as_ref());
        for e in [Edge::Top, Edge::Left] {
            window.set_anchor(e, true);
            window.set_margin(e, px(20));
        }
        window.connect_close_request(|_| glib::Propagation::Stop);
        let grid = gtk::Grid::builder().row_spacing(px(8)).column_spacing(px(8)).build();
        window.set_child(Some(&grid));
        let empty = gtk::GestureClick::builder().button(3).build();
        let ground = self.ground.clone();
        empty.connect_pressed(move |_, _, _, _| ground());
        window.add_controller(empty);

        let watch = [folder(), Some(trash())]
            .into_iter()
            .flatten()
            .filter_map(|d| gio::File::for_path(d).monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE).ok())
            .inspect(|m| {
                let weak = Rc::downgrade(self);
                m.connect_changed(move |_, _, _, _| later(&weak));
            })
            .collect();
        *self.open.borrow_mut() = Some(Open { window, grid, size: w.icon_size, _watch: watch, round: Rc::default() });
        self.refresh();
    }

    pub fn refresh(self: &Rc<Self>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            // Ler a pasta pode demorar num disco lento.
            let items = gio::spawn_blocking(read).await.unwrap_or_default();
            me.fill(items);
        });
    }

    fn fill(self: &Rc<Self>, items: Vec<Found>) {
        let open = self.open.borrow();
        let Some(o) = &*open else { return };
        while let Some(c) = o.grid.first_child() {
            o.grid.remove(&c);
        }
        let size = px(o.size.px());
        // Ícone, duas linhas de nome e as folgas.
        let height = size + px(60);
        let bar = ui::look();
        let taken = if bar.side.vertical() { 0 } else { px(bar.size + 24) };
        let rows = ((ui::screen().map_or(1080, |s| s.1) - taken - px(40)) / (height + px(8))).max(1);
        for (i, item) in items.into_iter().map(Item::from).enumerate() {
            let w = self.item(&item, size);
            w.set_size_request(size + px(44), height);
            o.grid.attach(&w, i as i32 / rows, i as i32 % rows, 1, 1);
        }
        o.window.set_default_size(-1, -1);
        o.window.present();
        GtkWindowExt::set_focus(&o.window, None::<&gtk::Widget>);
    }

    fn item(self: &Rc<Self>, item: &Item, size: i32) -> gtk::Button {
        let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(6)).build();
        let image = ui::app_image(item.icon.as_ref(), size);
        column.append(&image);
        let name = ui::label(&item.name, "desk-name");
        name.set_halign(gtk::Align::Fill);
        name.set_justify(gtk::Justification::Center);
        name.set_xalign(0.5);
        name.set_wrap(true);
        name.set_wrap_mode(pango::WrapMode::WordChar);
        name.set_lines(2);
        name.set_max_width_chars(1);
        name.set_hexpand(true);
        column.append(&name);
        if let Some(path) = item.picture.clone() {
            let side = (size as f64 * image.scale_factor() as f64) as i32;
            glib::spawn_future_local(async move {
                if let Ok(Some(t)) = gio::spawn_blocking(move || images::from_file(&path).map(|t| (t, side))).await {
                    image.set_paintable(Some(&t.0));
                }
            });
        }
        let button = gtk::Button::builder().child(&column).css_classes(["desk-item"]).tooltip_text(&item.name).build();
        button.update_property(&[gtk::accessible::Property::Label(&item.name)]);

        // Um clique seleciona, dois abrem. No teclado, Enter abre.
        let it = item.clone();
        button.connect_activate(move |_| it.open());
        let twice = gtk::GestureClick::builder().button(1).build();
        twice.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (it, b) = (item.clone(), button.downgrade());
        twice.connect_pressed(move |g, n, _, _| {
            if let Some(b) = b.upgrade() {
                b.grab_focus();
            }
            if n == 2 {
                it.open();
                g.set_state(gtk::EventSequenceState::Claimed);
            }
        });
        button.add_controller(twice);

        let (it, b, me) = (item.clone(), button.downgrade(), Rc::downgrade(self));
        let menu = Rc::new(move || {
            let (Some(b), Some(me)) = (b.upgrade(), me.upgrade()) else { return };
            b.grab_focus();
            let i = it.clone();
            let mut entries: Vec<ui::Entry> = vec![(tr("Abrir").into(), Box::new(move || i.open()))];
            if let Target::File(p) | Target::App(p) = &it.target {
                let p = p.clone();
                if matches!(&it.target, Target::File(_)) && p.is_dir() {
                    for tool in [crate::projects::Tool::Code, crate::projects::Tool::Terminal] {
                        let (notices, folder) = (me.notices.clone(), p.clone());
                        entries.push((tool.title().into(), Box::new(move || crate::projects::open_in_ui(&notices, &folder, tool))));
                    }
                }
                let (m, at, now) = (me.clone(), p.clone(), it.name.clone());
                entries.push((tr("Renomear").into(), Box::new(move || m.clone().rename(at.clone(), now.clone()))));
                entries.push((
                    tr("Mover para a lixeira").into(),
                    Box::new(move || {
                        if let Err(e) = gio::File::for_path(&p).trash(gio::Cancellable::NONE) {
                            eprintln!("wind-shell: não consegui mover para a lixeira: {e}");
                        }
                        me.refresh();
                    }),
                ));
            }
            ui::menu(&b, gtk::PositionType::Right, entries);
        });
        let m = menu.clone();
        ui::on_right_click(&button, move || m());
        ui::on_menu_key(&button, move || menu());

        // Arrastar para uma janela leva o arquivo.
        if let Target::File(p) | Target::App(p) = &item.target {
            let files = gdk::FileList::from_array(&[gio::File::for_path(p)]);
            let drag = gtk::DragSource::builder().actions(gdk::DragAction::COPY | gdk::DragAction::MOVE).build();
            drag.set_content(Some(&gdk::ContentProvider::for_value(&files.to_value())));
            button.add_controller(drag);
        }
        button
    }
}

impl Desk {
    /// Pergunta o nome novo. Em um arquivo, a terminação não vem marcada.
    fn rename(self: Rc<Self>, at: PathBuf, now: String) {
        glib::spawn_future_local(async move {
            // O nome escrito embaixo do ícone de um arquivo pode vir sem a terminação.
            let app = at.extension().is_some_and(|e| e == "desktop");
            let old = if app { now } else { at.file_name().unwrap_or_default().to_string_lossy().into_owned() };
            let Some(name) = crate::dialog::name("text", tr("Renomear"), tr("Nome novo"), &old, tr("Renomear"), good_name).await else {
                return;
            };
            if let Err(e) = rename(&at, &name) {
                self.notices.say("alert", tr("O nome não mudou"), &e.to_string(), None);
            }
            self.refresh();
        });
    }
}

/// Várias mudanças seguidas na pasta viram uma atualização só.
fn later(desk: &Weak<Desk>) {
    let Some(me) = desk.upgrade() else { return };
    let round = match &*me.open.borrow() {
        Some(o) => o.round.clone(),
        None => return,
    };
    round.set(round.get() + 1);
    let mine = round.get();
    glib::timeout_add_local_once(Duration::from_millis(200), move || {
        if round.get() == mine {
            me.refresh();
        }
    });
}

impl Item {
    fn open(&self) {
        match &self.target {
            Target::File(p) => apps::open_uri(&gio::File::for_path(p).uri()),
            Target::App(p) => {
                if let Some(i) = gio_unix::DesktopAppInfo::from_filename(p) {
                    apps::launch(i.upcast_ref());
                }
            }
            Target::Trash => apps::open_uri("trash:///"),
        }
    }
}

/// O que se lê do disco, fora da interface.
struct Found {
    path: Option<PathBuf>,
    is_dir: bool,
    runs: bool,
    full: bool,
}

fn read() -> Vec<Found> {
    use std::os::unix::fs::PermissionsExt;
    let mut out: Vec<Found> = Vec::new();
    for e in folder().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().take(MOST) {
        let name = e.file_name().to_string_lossy().into_owned();
        // Escondidos, e as sobras que alguns editores deixam.
        if name.starts_with('.') || name.ends_with('~') {
            continue;
        }
        let meta = std::fs::metadata(e.path()).ok();
        out.push(Found {
            is_dir: meta.as_ref().is_some_and(|m| m.is_dir()),
            runs: meta.is_some_and(|m| m.permissions().mode() & 0o100 != 0),
            path: Some(e.path()),
            full: false,
        });
    }
    // Pastas primeiro, depois por nome.
    out.sort_by_key(|f| (!f.is_dir, f.path.as_ref().and_then(|p| p.file_name()).map(|n| apps::fold(&n.to_string_lossy()))));
    let full = std::fs::read_dir(trash()).is_ok_and(|mut d| d.next().is_some());
    out.push(Found { path: None, is_dir: false, runs: false, full });
    out
}

impl From<Found> for Item {
    fn from(f: Found) -> Item {
        let themed = |names: &[&str]| Some(gio::ThemedIcon::from_names(names).upcast());
        let Some(path) = f.path else {
            let icon = themed(if f.full { &["user-trash-full", "user-trash"] } else { &["user-trash"] });
            return Item { name: tr("Lixeira").into(), icon, picture: None, target: Target::Trash };
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // Um atalho só vale como aplicativo se a pessoa o marcou como executável. Sem isso é um arquivo comum.
        if f.runs
            && name.ends_with(".desktop")
            && let Some(i) = gio_unix::DesktopAppInfo::from_filename(&path)
        {
            return Item { name: i.display_name().into(), icon: i.icon(), picture: None, target: Target::App(path) };
        }
        let kind = if f.is_dir { "inode/directory".into() } else { gio::content_type_guess(Some(&path), None::<&[u8]>).0 };
        let picture = kind.starts_with("image/").then(|| path.clone());
        Item { name, icon: Some(gio::content_type_get_icon(&kind)), picture, target: Target::File(path) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_without_replacing() {
        let dir = std::env::temp_dir().join(format!("wind-renomear-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, app) = (dir.join("a.txt"), dir.join("b.txt"), dir.join("x.desktop"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        assert!(rename(&a, "b.txt").is_err());
        assert!(rename(&a, "../fora").is_err());
        rename(&a, " c.txt ").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("c.txt")).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "b");
        std::fs::write(&app, "[Desktop Entry]\nName=Files\nName[pt_BR]=Arquivos\nExec=x\n").unwrap();
        rename(&app, "Meus arquivos").unwrap();
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "[Desktop Entry]\nName=Meus arquivos\nExec=x\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn shortcut_and_copy_do_not_overwrite_links_or_existing_files() {
        let root = std::env::temp_dir().join(format!("wind-safe-shortcut-{}", glib::uuid_string_random()));
        let dest = root.join("desktop");
        std::fs::create_dir_all(&dest).unwrap();
        let source = root.join("app.desktop");
        let victim = root.join("victim");
        std::fs::write(&source, "[Desktop Entry]\nName=App\n").unwrap();
        std::fs::write(&victim, "keep").unwrap();
        std::os::unix::fs::symlink(&victim, dest.join("app.desktop")).unwrap();
        shortcut_in(&dest, &source).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        assert!(dest.join("app (2).desktop").is_file());
        assert!(copy(&source, &victim).is_err());
        assert!(rename_new(&source, &victim).is_err());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        std::os::unix::fs::symlink(&dest, root.join("alias")).unwrap();
        assert_eq!(
            paste_in(&root.join("alias"), &format!("copy\nfile://{}", root.display())),
            [root.file_name().unwrap().to_str().unwrap()]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pastes_copies_and_moves() {
        let root = std::env::temp_dir().join(format!("wind-colar-{}", std::process::id()));
        let (from, to) = (root.join("de"), root.join("para"));
        std::fs::create_dir_all(from.join("pasta/dentro")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(from.join("a.txt"), "a").unwrap();
        std::fs::write(from.join("pasta/dentro/b"), "b").unwrap();
        std::os::unix::fs::symlink("a.txt", from.join("elo")).unwrap();
        let uri = |n: &str| format!("file://{}/{n}", from.display());
        let all = format!("copy\n{}\n{}\n{}", uri("a.txt"), uri("pasta"), uri("elo"));
        assert!(paste_in(&to, &all).is_empty() && paste_in(&to, &all).is_empty());
        assert_eq!(std::fs::read_to_string(to.join("a (2).txt")).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(to.join("pasta (2)/dentro/b")).unwrap(), "b");
        assert!(to.join("elo").is_symlink());
        // Recortar tira da origem; colar uma pasta nela mesma não faz nada.
        assert!(paste_in(&to, &format!("cut\n{}", uri("a.txt"))).is_empty());
        assert!(!from.join("a.txt").exists() && to.join("a (3).txt").exists());
        assert_eq!(paste_in(&from.join("pasta"), &uri("pasta")), ["pasta"]);
        assert_eq!(paste_in(&to, "copy\nsmb://casa/x.txt\n"), ["x.txt"]);
        std::fs::remove_dir_all(root).unwrap();
        assert!(good_name("Fotos 2026") && !good_name("a/b") && !good_name(" ") && !good_name(".."));
    }
}
