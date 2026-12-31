//! Permissões do Flatpak: metadados efetivos (manifesto + overrides) e concessões do portal desta conta.
//! Nenhuma consulta fica rodando depois de abrir a página. O CLI faz todas as mudanças, sem sudo.

use super::{Card, action, head, page, row};
use crate::i18n::tr;
use crate::ui::{self, px};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::process::Command;
use std::rc::Rc;

#[derive(Debug, Clone, Eq, PartialEq)]
enum Scope {
    User,
    System,
    Named(String),
}

impl Scope {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "user" => Some(Self::User),
            "system" => Some(Self::System),
            s => {
                let name = s.strip_prefix("system (")?.strip_suffix(')')?;
                safe_part(name).then(|| Self::Named(name.into()))
            }
        }
    }

    fn arg(&self) -> String {
        match self {
            Self::User => "--user".into(),
            Self::System => "--system".into(),
            Self::Named(s) => format!("--installation={s}"),
        }
    }

    fn title(&self) -> String {
        match self {
            Self::User => tr("Nesta conta").into(),
            Self::System => tr("Instalado no sistema").into(),
            Self::Named(s) => tf!("Instalação do sistema: {}", s),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct AppRef {
    id: String,
    reference: String,
    name: String,
    origin: String,
    scope: Scope,
}

fn safe_part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('-')
        && s != "."
        && s != ".."
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn app_id(s: &str) -> bool {
    s.len() <= 255 && s.split('.').count() >= 3 && s.split('.').all(safe_part)
}

fn reference(s: &str, id: &str) -> Option<String> {
    let s = s.strip_prefix("app/").unwrap_or(s);
    let mut parts = s.split('/');
    let (name, arch, branch) = (parts.next()?, parts.next()?, parts.next()?);
    (app_id(id) && name == id && safe_part(arch) && safe_part(branch) && parts.next().is_none()).then(|| format!("app/{s}"))
}

fn parse_apps(text: &str) -> Vec<AppRef> {
    let mut apps: Vec<_> = text
        .lines()
        .filter_map(|l| {
            let mut c = l.split('\t');
            let id = c.next()?;
            let reference = reference(c.next()?, id)?;
            let name = c.next()?;
            let origin = c.next()?;
            let scope = Scope::parse(c.next()?)?;
            if c.next().is_some() {
                return None;
            }
            Some(AppRef {
                id: id.into(),
                reference,
                name: if name.trim().is_empty() { id } else { name }.into(),
                origin: origin.into(),
                scope,
            })
        })
        .collect();
    apps.sort_by_key(|a| (a.name.to_lowercase(), a.reference.clone(), a.scope.arg()));
    apps.dedup();
    apps
}

fn run(args: &[String]) -> Result<String, String> {
    let output = Command::new("flatpak")
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .env("NO_COLOR", "1")
        .output()
        .map_err(|e| tf!("Não consegui abrir o Flatpak: {}", e))?;
    if !output.status.success() {
        let detail: String = String::from_utf8_lossy(&output.stderr).trim().chars().take(350).collect();
        return Err(tf!("O Flatpak recusou a operação: {}", detail));
    }
    String::from_utf8(output.stdout).map_err(|_| tr("Resposta do Flatpak não reconhecida.").into())
}

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).into()).collect()
}

fn installed() -> Result<Vec<AppRef>, String> {
    let out = run(&args(&["list", "--app", "--columns=application,ref,name,origin,installation"]))?;
    let apps = parse_apps(&out);
    if out.lines().filter(|l| !l.trim().is_empty()).count() != apps.len() {
        return Err(tr("Resposta do Flatpak não reconhecida.").into());
    }
    Ok(apps)
}

#[derive(Debug, Default)]
struct Static {
    files: Vec<String>,
    sockets: Vec<String>,
    devices: Vec<String>,
    other: Vec<(String, String)>,
}

impl Static {
    fn parse(text: &str) -> Result<Self, String> {
        let kf = glib::KeyFile::new();
        kf.load_from_data(text, glib::KeyFileFlags::NONE).map_err(|_| tr("Resposta do Flatpak não reconhecida.").to_string())?;
        let list = |key| {
            if !kf.has_key("Context", key).unwrap_or(false) {
                return Ok(Vec::new());
            }
            kf.string_list("Context", key)
                .map(|l| l.iter().map(ToString::to_string).filter(|v: &String| !v.is_empty() && !v.starts_with('!')).collect())
                .map_err(|_| tr("Resposta do Flatpak não reconhecida.").to_string())
        };
        let mut other = Vec::new();
        for key in ["shared", "features", "persistent"] {
            for value in list(key)? {
                other.push((key.into(), value));
            }
        }
        for group in ["Session Bus Policy", "System Bus Policy"] {
            if let Ok(keys) = kf.keys(group) {
                for key in keys.iter() {
                    if let Ok(value) = kf.string(group, key) {
                        other.push((group.into(), format!("{key}: {value}")));
                    }
                }
            }
        }
        Ok(Self { files: list("filesystems")?, sockets: list("sockets")?, devices: list("devices")?, other })
    }

    fn query(a: &AppRef) -> Result<Self, String> {
        if reference(&a.reference, &a.id).is_none() {
            return Err(tr("Identificador de aplicativo inválido.").into());
        }
        let text = run(&vec!["info".into(), a.scope.arg(), "--show-permissions".into(), "--".into(), a.reference.clone()])?;
        Self::parse(&text)
    }

    fn has(items: &[String], exact: &str) -> bool {
        items.iter().any(|s| s == exact || s.strip_prefix("if:").and_then(|s| s.split_once(':')).is_some_and(|(k, _)| k == exact))
    }

    fn has_file(&self, path: &str) -> bool {
        self.files.iter().any(|s| file_path(s) == Some(path))
    }
}

fn file_path(s: &str) -> Option<&str> {
    // Apenas a localização, sem o modo :ro/:rw/:create. O CLI recebe um argumento,
    // nunca uma linha de shell. Não aceitamos negações, reset ou controles no nome.
    let s = [":ro", ":rw", ":create"].into_iter().find_map(|end| s.strip_suffix(end)).unwrap_or(s);
    let allowed = matches!(s, "home" | "host" | "host-os" | "host-etc" | "host-root")
        || s.starts_with('/')
        || s.starts_with("~/")
        || s.starts_with("xdg-");
    (allowed && s.len() <= 4096 && !s.ends_with(":reset") && !s.chars().any(char::is_control)).then_some(s)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PortalState {
    Granted,
    Denied,
    Ask,
    Unset,
    Other,
}

impl PortalState {
    fn parse(s: &str) -> Self {
        match s {
            "yes" => Self::Granted,
            "no" => Self::Denied,
            "ask" => Self::Ask,
            _ => Self::Other,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Granted => tr("Permitido pelo portal"),
            Self::Denied => tr("Negado pelo portal"),
            Self::Ask => tr("Perguntar pelo portal"),
            Self::Unset => tr("Sem decisão registrada"),
            Self::Other => tr("Decisão não reconhecida"),
        }
    }
}

#[derive(Debug)]
struct Portal {
    camera: PortalState,
    microphone: PortalState,
    docs: BTreeMap<String, String>,
    other: Vec<(String, String)>,
}

fn doc_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Portal {
    fn parse(text: &str, id: &str) -> Result<Self, String> {
        let mut p = Self { camera: PortalState::Unset, microphone: PortalState::Unset, docs: BTreeMap::new(), other: Vec::new() };
        for line in text.lines().filter(|s| !s.trim().is_empty()) {
            // No stdout de um processo sem terminal, o Flatpak usa tabulações.
            let mut c = line.split('\t');
            let (table, object, app, perms) = (c.next(), c.next(), c.next(), c.next());
            let (Some(table), Some(object), Some(app), Some(perms)) = (table, object, app, perms) else {
                return Err(tr("Resposta do Flatpak não reconhecida.").into());
            };
            if app != id {
                return Err(tr("Resposta do Flatpak não reconhecida.").into());
            }
            match (table, object) {
                ("devices", "camera") => p.camera = PortalState::parse(perms),
                ("devices", "microphone") => p.microphone = PortalState::parse(perms),
                ("documents", _) if doc_id(object) && !perms.is_empty() => {
                    p.docs.insert(object.into(), perms.into());
                }
                _ => p.other.push((format!("{table} / {object}"), perms.into())),
            }
        }
        Ok(p)
    }

    fn query(id: &str) -> Result<Self, String> {
        if !app_id(id) {
            return Err(tr("Identificador de aplicativo inválido.").into());
        }
        Self::parse(&run(&args(&["permission-show", "--", id]))?, id)
    }
}

// Documents has its own in-memory view of grants. Editing the generic permission
// store can miss live changes, so read/revoke through the official document portal.
fn documents_call(method: &str, value: &glib::Variant) -> Result<glib::Variant, String> {
    let bus =
        gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).map_err(|e| tf!("O portal de documentos não respondeu: {}", e))?;
    bus.call_sync(
        Some("org.freedesktop.portal.Documents"),
        "/org/freedesktop/portal/documents",
        "org.freedesktop.portal.Documents",
        method,
        Some(value),
        None,
        gio::DBusCallFlags::NONE,
        15_000,
        gio::Cancellable::NONE,
    )
    .map_err(|e| tf!("O portal de documentos não respondeu: {}", e))
}

fn doc_paths(id: &str) -> Result<BTreeMap<String, String>, String> {
    if !app_id(id) {
        return Err(tr("Identificador de aplicativo inválido.").into());
    }
    let reply = documents_call("List", &(id,).to_variant())?;
    let (entries,) =
        reply.get::<(HashMap<String, Vec<u8>>,)>().ok_or_else(|| tr("Resposta do portal de documentos não reconhecida.").to_string())?;
    entries
        .into_iter()
        .map(|(doc, path)| {
            if !doc_id(&doc) {
                return Err(tr("Resposta do portal de documentos não reconhecida.").into());
            }
            let path = path.strip_suffix(&[0]).unwrap_or(&path);
            Ok((doc, String::from_utf8_lossy(path).into_owned()))
        })
        .collect()
}

fn document_params(doc: &str, id: &str) -> Option<glib::Variant> {
    (doc_id(doc) && app_id(id)).then(|| (doc, id, vec!["read", "write", "grant-permissions", "delete"]).to_variant())
}

#[derive(Clone)]
enum Revoke {
    File(String),
    Document(String),
    Camera,
    Microphone,
    Sound,
    Device(String),
}

impl Revoke {
    fn command(&self, id: &str) -> Option<Vec<String>> {
        if !app_id(id) {
            return None;
        }
        Some(match self {
            Self::File(path) if file_path(path) == Some(path.as_str()) => {
                vec!["override".into(), "--user".into(), format!("--nofilesystem={path}"), "--".into(), id.into()]
            }
            Self::Camera => args(&["permission-set", "--", "devices", "camera", id, "no"]),
            Self::Microphone => args(&["permission-set", "--", "devices", "microphone", id, "no"]),
            Self::Sound => args(&["override", "--user", "--nosocket=pulseaudio", "--", id]),
            Self::Device(device) if matches!(device.as_str(), "all" | "usb") => {
                vec!["override".into(), "--user".into(), format!("--nodevice={device}"), "--".into(), id.into()]
            }
            _ => return None,
        })
    }

    fn execute(&self, id: &str) -> Result<(), String> {
        if let Self::Document(doc) = self {
            let params = document_params(doc, id).ok_or_else(|| tr("Identificador de aplicativo inválido.").to_string())?;
            documents_call("RevokePermissions", &params)?;
        } else {
            let cmd = self.command(id).ok_or_else(|| tr("Identificador de aplicativo inválido.").to_string())?;
            run(&cmd)?;
        }
        Ok(())
    }

    fn explanation(&self) -> String {
        match self {
            Self::File(p) => tf!("Remover a concessão direta de {}. Outra concessão mais ampla e o portal de documentos são independentes.", p),
            Self::Document(d) => tf!("Remover o acesso deste aplicativo ao documento {}. Não apaga o arquivo nem altera outras contas ou aplicativos.", d),
            Self::Camera => tr("Negar o acesso pelo portal da câmera. Não impede acesso direto a dispositivos já concedido pelo sandbox.").into(),
            Self::Microphone => tr("Negar a decisão de microfone registrada no portal. Só tem efeito se o programa e a sessão a respeitarem.").into(),
            Self::Sound => tr("Remover o soquete PulseAudio. Isso pode impedir tanto o microfone quanto a reprodução de som; outros caminhos de áudio podem existir.").into(),
            Self::Device(d) => tf!("Remover a concessão de dispositivos {}. Outros equipamentos e funções do aplicativo podem deixar de funcionar.", d),
        }
    }

    fn confirmed(&self, snap: &Snapshot) -> bool {
        match self {
            Self::File(p) => snap.sandbox.as_ref().is_ok_and(|s| !s.has_file(p)),
            Self::Document(d) => snap.paths.as_ref().is_ok_and(|p| !p.contains_key(d)),
            Self::Camera => snap.portal.as_ref().is_ok_and(|p| p.camera == PortalState::Denied),
            Self::Microphone => snap.portal.as_ref().is_ok_and(|p| p.microphone == PortalState::Denied),
            Self::Sound => snap.sandbox.as_ref().is_ok_and(|s| !Static::has(&s.sockets, "pulseaudio")),
            Self::Device(d) => snap.sandbox.as_ref().is_ok_and(|s| !Static::has(&s.devices, d)),
        }
    }
}

struct Snapshot {
    sandbox: Result<Static, String>,
    portal: Result<Portal, String>,
    paths: Result<BTreeMap<String, String>, String>,
}

impl Snapshot {
    fn read(a: &AppRef) -> Self {
        let sandbox = Static::query(a);
        let portal = Portal::query(&a.id);
        let paths = doc_paths(&a.id);
        Self { sandbox, portal, paths }
    }
}

struct View {
    // Os botões guardam a View; ela não deve manter a página viva depois de fechada.
    body: glib::WeakRef<gtk::Box>,
    busy: Cell<bool>,
    revision: Cell<u64>,
}

pub fn build() -> gtk::Widget {
    let body = page();
    let view = Rc::new(View { body: body.downgrade(), busy: Cell::new(false), revision: Cell::new(0) });
    glib::spawn_future_local(async move { view.list().await });
    body.upcast()
}

fn button(title: &str) -> gtk::Button {
    gtk::Button::builder().label(title).css_classes(["pill-button"]).valign(gtk::Align::Center).build()
}

impl View {
    fn loading(&self) -> Option<u64> {
        let body = self.body.upgrade()?;
        self.revision.set(self.revision.get().wrapping_add(1));
        ui::clear(&body);
        body.append(&ui::note(tr("Lendo permissões…")));
        Some(self.revision.get())
    }

    async fn list(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        let Some(revision) = self.loading() else { return };
        let result = gio::spawn_blocking(installed).await;
        let Some(body) = self.body.upgrade().filter(|_| revision == self.revision.get()) else { return };
        ui::clear(&body);
        let bar = gtk::Box::builder().spacing(px(8)).build();
        let label = head(tr("Permissões do Flatpak"));
        label.set_hexpand(true);
        bar.append(&label);
        let reload = button(tr("Reler"));
        let me = self.clone();
        reload.connect_clicked(move |_| {
            let me = me.clone();
            glib::spawn_future_local(async move { me.list().await });
        });
        bar.append(&reload);
        body.append(&bar);
        body.append(&ui::note(tr("Escolha um aplicativo para conferir o que ele pode acessar nesta conta.")));
        match result {
            Ok(Ok(all)) if !all.is_empty() => {
                let card = Card::new();
                for a in all {
                    let detail = format!("{} · {} · {}", a.scope.title(), a.origin, a.reference.trim_start_matches("app/"));
                    let line = row(Some("app"), &a.name, &detail, None);
                    let (me, app) = (self.clone(), a.clone());
                    card.add(&action(&line, &a.name, move || {
                        let (me, app) = (me.clone(), app.clone());
                        glib::spawn_future_local(async move { me.details(app, String::new()).await });
                    }));
                }
                body.append(&card.0);
            }
            Ok(Ok(_)) => body.append(&ui::note(tr("Nenhum aplicativo Flatpak instalado."))),
            Ok(Err(e)) => body.append(&ui::note(&e)),
            Err(_) => body.append(&ui::note(tr("Não consegui ler as permissões."))),
        }
    }

    async fn details(self: &Rc<Self>, app: AppRef, message: String) {
        if self.busy.get() {
            return;
        }
        let Some(revision) = self.loading() else { return };
        let a = app.clone();
        let snap = gio::spawn_blocking(move || Snapshot::read(&a)).await.ok();
        if revision == self.revision.get() {
            self.render(app, message, snap);
        }
    }

    fn render(self: &Rc<Self>, app: AppRef, message: String, snap: Option<Snapshot>) {
        let Some(body) = self.body.upgrade() else { return };
        ui::clear(&body);
        let bar = gtk::Box::builder().spacing(px(8)).build();
        let back = button(tr("Voltar"));
        let me = self.clone();
        back.connect_clicked(move |_| {
            let me = me.clone();
            glib::spawn_future_local(async move { me.list().await });
        });
        let title = head(&app.name);
        title.set_hexpand(true);
        title.set_wrap(true);
        bar.append(&back);
        bar.append(&title);
        let reload = button(tr("Reler"));
        let (me, a) = (self.clone(), app.clone());
        reload.connect_clicked(move |_| {
            let (me, a) = (me.clone(), a.clone());
            glib::spawn_future_local(async move { me.details(a, String::new()).await });
        });
        bar.append(&reload);
        body.append(&bar);
        body.append(&ui::note(&format!("{} · {} · {}", app.id, app.scope.title(), app.origin)));
        body.append(&ui::note(tr("Mudanças valem só nesta conta, para todas as instalações e versões com o mesmo identificador. Feche e abra o aplicativo para aplicar os limites do sandbox.")));
        if !message.is_empty() {
            body.append(&ui::note(&message));
        }
        let Some(snap) = snap else {
            body.append(&ui::note(tr("Não consegui ler as permissões.")));
            return;
        };

        body.append(&head(tr("Pastas e arquivos")));
        let files = Card::new();
        match &snap.sandbox {
            Ok(s) => {
                if s.files.is_empty() {
                    files.add(&row(
                        Some("folder"),
                        tr("Sem concessão direta de pastas"),
                        tr("O aplicativo ainda pode usar sua pasta privada e arquivos escolhidos pelo portal."),
                        None,
                    ));
                }
                for f in &s.files {
                    let revoke = file_path(f).map(|p| Revoke::File(p.into()));
                    self.permission(&files, &app, "folder", tr("Concessão direta"), f, revoke);
                }
            }
            Err(e) => files.add(&row(Some("alert"), tr("Acesso direto desconhecido"), e, None)),
        }
        match &snap.paths {
            Ok(paths) => {
                if paths.is_empty() {
                    files.add(&row(Some("file"), tr("Nenhuma concessão de documento registrada"), "", None));
                }
                for (id, path) in paths {
                    let perms = snap.portal.as_ref().ok().and_then(|p| p.docs.get(id)).map(String::as_str).unwrap_or("");
                    let detail = if perms.is_empty() { path.clone() } else { format!("{path}\n{perms}") };
                    self.permission(&files, &app, "file", tr("Documento pelo portal"), &detail, Some(Revoke::Document(id.clone())));
                }
            }
            Err(e) => files.add(&row(Some("alert"), tr("Concessões do portal desconhecidas"), e, None)),
        }
        body.append(&files.0);

        body.append(&head(tr("Câmera e microfone")));
        let devices = Card::new();
        match &snap.portal {
            Ok(p) => {
                self.permission(
                    &devices,
                    &app,
                    "video",
                    tr("Câmera pelo portal"),
                    p.camera.title(),
                    (!matches!(p.camera, PortalState::Denied | PortalState::Other)).then_some(Revoke::Camera),
                );
                if p.microphone != PortalState::Unset {
                    self.permission(
                        &devices,
                        &app,
                        "mic",
                        tr("Registro de microfone no portal"),
                        p.microphone.title(),
                        (!matches!(p.microphone, PortalState::Denied | PortalState::Other)).then_some(Revoke::Microphone),
                    );
                } else {
                    devices.add(&row(
                        Some("mic"),
                        tr("Microfone"),
                        tr("Não há decisão registrada; não existe um controle universal de microfone pelo portal."),
                        None,
                    ));
                }
            }
            Err(e) => devices.add(&row(Some("alert"), tr("Decisões do portal desconhecidas"), e, None)),
        }
        match &snap.sandbox {
            Ok(s) => {
                if Static::has(&s.sockets, "pulseaudio") {
                    self.permission(
                        &devices,
                        &app,
                        "volume",
                        tr("Acesso ao som (PulseAudio)"),
                        tr("Inclui microfone e reprodução de áudio."),
                        Some(Revoke::Sound),
                    );
                } else {
                    devices.add(&row(
                        Some("volume"),
                        tr("Sem soquete PulseAudio concedido"),
                        tr("Isso não comprova que o microfone esteja bloqueado por outros caminhos."),
                        None,
                    ));
                }
                for d in ["all", "usb"] {
                    if Static::has(&s.devices, d) {
                        let detail = if d == "all" {
                            tr("Acesso amplo a dispositivos, inclusive câmeras; revogar pode afetar outros equipamentos.")
                        } else {
                            tr("Acesso direto a USB; revogar pode afetar outros equipamentos.")
                        };
                        self.permission(&devices, &app, "chip", &tf!("Dispositivos: {}", d), detail, Some(Revoke::Device(d.into())));
                    }
                }
                if !s.devices.is_empty() || !s.sockets.is_empty() {
                    devices.add(&row(
                        None,
                        tr("Dispositivos e soquetes declarados"),
                        &format!("{}\n{}", s.devices.join(", "), s.sockets.join(", ")),
                        None,
                    ));
                }
            }
            Err(e) => devices.add(&row(Some("alert"), tr("Acesso direto desconhecido"), e, None)),
        }
        body.append(&devices.0);
        let other = Card::new();
        if let Ok(s) = &snap.sandbox {
            for (kind, value) in &s.other {
                let line = row(None, kind, value, None);
                line.set_tooltip_text(Some(value));
                other.add(&line);
            }
        }
        if let Ok(p) = &snap.portal {
            for (kind, value) in &p.other {
                let line = row(None, kind, value, None);
                line.set_tooltip_text(Some(value));
                other.add(&line);
            }
        }
        if other.0.first_child().is_some() {
            body.append(&head(tr("Outras permissões (somente leitura)")));
            body.append(&other.0);
        }
        body.append(&ui::note(tr("As concessões diretas, as do portal e outros serviços são independentes; esta página não comprova isolamento completo de câmera ou microfone.")));
    }

    fn permission(self: &Rc<Self>, card: &Card, app: &AppRef, icon: &str, title: &str, detail: &str, revoke: Option<Revoke>) {
        let end = revoke.map(|revoke| {
            let b = button(tr("Revogar"));
            let (me, a) = (self.clone(), app.clone());
            b.connect_clicked(move |_| {
                let (me, a, revoke) = (me.clone(), a.clone(), revoke.clone());
                glib::spawn_future_local(async move { me.revoke(a, revoke).await });
            });
            b
        });
        let line = row(Some(icon), title, detail, end.as_ref().map(|b| b.upcast_ref()));
        line.set_tooltip_text(Some(detail));
        if let Some(b) = end {
            b.update_property(&[gtk::accessible::Property::Description(detail)]);
        }
        card.add(&line);
    }

    async fn revoke(self: &Rc<Self>, app: AppRef, what: Revoke) {
        let Some(body) = self.body.upgrade() else { return };
        if self.busy.replace(true) {
            return;
        }
        body.set_sensitive(false);
        let explanation = [app.id.clone(), what.explanation()];
        let yes = crate::dialog::ask("wind-flatpak", "shield", tr("Revogar permissão?"), &explanation, &[], tr("Revogar")).await;
        if !yes {
            self.busy.set(false);
            body.set_sensitive(true);
            return;
        }
        let _ = self.loading();
        let (a, w) = (app.clone(), what.clone());
        let result = gio::spawn_blocking(move || -> Result<Snapshot, String> {
            if !installed()?.iter().any(|i| i.id == a.id && i.scope == a.scope && i.reference == a.reference) {
                return Err(tr("O aplicativo não está mais instalado.").into());
            }
            w.execute(&a.id)?;
            Ok(Snapshot::read(&a))
        })
        .await;
        self.busy.set(false);
        body.set_sensitive(true);
        match result {
            Ok(Ok(s)) => {
                let message = if what.confirmed(&s) {
                    tr("A concessão foi revogada. Feche e abra o aplicativo, se estiver em uso.")
                } else {
                    tr("O comando terminou, mas não consegui confirmar a revogação.")
                };
                self.render(app, message.into(), Some(s));
            }
            Ok(Err(e)) => self.details(app, e).await,
            Err(_) => self.details(app, tr("Não consegui revogar a permissão.").into()).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_refs_keep_scope_and_identity() {
        let list = parse_apps(
            "org.example.App\torg.example.App/x86_64/stable\tExemplo\tflathub\tuser\norg.example.App\torg.example.App/x86_64/stable\tExemplo\tflathub\tsystem\norg.example.App\torg.example.Other/x86_64/stable\tX\tflathub\tsystem\n",
        );
        assert_eq!(list.len(), 2);
        assert_ne!(list[0].scope, list[1].scope);
        assert_eq!(list[0].reference, "app/org.example.App/x86_64/stable");
        assert_eq!(Scope::parse("system (extra)"), Some(Scope::Named("extra".into())));
        assert!(Scope::parse("system (--user)").is_none());
    }

    #[test]
    fn reads_effective_grants_with_modes_and_conditions() {
        let s = Static::parse("[Context]\nfilesystems=home;xdg-download:ro;!host;~/Fotos:rw;\nsockets=if:pulseaudio:has-wayland;pulseaudio;\ndevices=all;dri;\n").unwrap();
        assert!(s.has_file("xdg-download"));
        assert!(s.has_file("~/Fotos"));
        assert!(!s.has_file("host"));
        assert!(Static::has(&s.sockets, "pulseaudio"));
        assert!(Static::has(&s.devices, "all"));
        assert!(file_path("host:reset").is_none());
        assert!(file_path("!home").is_none());
        assert!(Static::parse("").unwrap().files.is_empty());
    }

    #[test]
    fn portal_only_reads_exact_app_and_known_table() {
        let p = Portal::parse("devices\tcamera\torg.example.App\tno\t0x00\ndevices\tmicrophone\torg.example.App\tyes\t0x00\ndocuments\tabcd1234\torg.example.App\tread,write\tvalue\n", "org.example.App").unwrap();
        assert_eq!(p.camera, PortalState::Denied);
        assert_eq!(p.microphone, PortalState::Granted);
        assert_eq!(p.docs.get("abcd1234").unwrap(), "read,write");
        assert!(Portal::parse("devices\tcamera\torg.example.Other\tyes\t0x00", "org.example.App").is_err());
        assert_eq!(Portal::parse("", "org.example.App").unwrap().camera, PortalState::Unset);
    }

    #[test]
    fn revocation_never_targets_all_apps_or_system() {
        let id = "org.example.App";
        assert_eq!(
            Revoke::File("xdg-download".into()).command(id).unwrap(),
            args(&["override", "--user", "--nofilesystem=xdg-download", "--", id])
        );
        assert_eq!(Revoke::Sound.command(id).unwrap(), args(&["override", "--user", "--nosocket=pulseaudio", "--", id]));
        assert_eq!(Revoke::Camera.command(id).unwrap(), args(&["permission-set", "--", "devices", "camera", id, "no"]));
        assert!(Revoke::Document("abcdef".into()).command(id).is_none());
        let (doc, app, perms) = document_params("abcdef", id).unwrap().get::<(String, String, Vec<String>)>().unwrap();
        assert_eq!((doc.as_str(), app.as_str()), ("abcdef", id));
        assert_eq!(perms, ["read", "write", "grant-permissions", "delete"]);
        assert!(document_params("abcdef", "").is_none());
        assert!(document_params("--all", id).is_none());
        for bad in ["--all", "", "../org.example.App", "org.example.App;touch", "org.example.App/branch", "org.example.App\n--all"] {
            assert!(Revoke::Sound.command(bad).is_none());
            assert!(Revoke::Camera.command(bad).is_none());
        }
        assert!(Revoke::Device("all --system".into()).command(id).is_none());
        assert!(Revoke::Document("--all".into()).command(id).is_none());
        assert!(Revoke::File("home\n--filesystem=host".into()).command(id).is_none());
    }
}
