//! Janela da senha de administrador. Roda em processo próprio, um por pedido.

use crate::config;
use crate::icon::Icon;
use crate::pam;
use crate::secret::{self, Secret};
use crate::ui::{self, px};
use gtk::glib::{self, Bytes, Variant};
use gtk::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::io::Read;
use std::rc::Rc;

pub const WINDOW: &str = "--pedir-senha";
/// Saída quando a pessoa cancela.
pub const REFUSED: i32 = 10;

#[derive(Debug, PartialEq, Clone)]
pub struct Request {
    pub action: String,
    pub message: String,
    /// Número secreto do pedido. Não é senha, mas também não aparece em lugar nenhum.
    pub cookie: String,
    pub uid: u32,
    pub program: String,
}

impl Request {
    pub fn pack(&self) -> Bytes {
        (&self.action, &self.message, &self.cookie, self.uid, &self.program).to_variant().data_as_bytes()
    }

    pub fn unpack(data: &[u8]) -> Option<Self> {
        let v = Variant::from_data::<(String, String, String, u32, String), _>(Vec::from(data));
        if !v.is_normal_form() {
            return None;
        }
        let (action, message, cookie, uid, program) = v.get()?;
        Some(Request { action, message, cookie, uid, program })
    }
}

// Conversa com o ajudante do polkit, pela biblioteca dele.

#[link(name = "polkit-gobject-1")]
unsafe extern "C" {
    fn polkit_unix_user_new(uid: libc::c_int) -> *mut glib::gobject_ffi::GObject;
}
#[link(name = "polkit-agent-1")]
unsafe extern "C" {
    fn polkit_agent_session_new(who: *mut glib::gobject_ffi::GObject, cookie: *const libc::c_char) -> *mut glib::gobject_ffi::GObject;
    fn polkit_agent_session_initiate(s: *mut glib::gobject_ffi::GObject);
    fn polkit_agent_session_response(s: *mut glib::gobject_ffi::GObject, text: *const libc::c_char);
    fn polkit_agent_session_cancel(s: *mut glib::gobject_ffi::GObject);
}

#[derive(Clone)]
struct Session(glib::Object);

impl Session {
    fn new(uid: u32, cookie: &str) -> Option<Self> {
        let cookie = CString::new(cookie).ok()?;
        unsafe {
            let who = polkit_unix_user_new(uid as libc::c_int);
            if who.is_null() {
                return None;
            }
            let who: glib::Object = glib::translate::from_glib_full(who);
            let s = polkit_agent_session_new(who.as_ptr(), cookie.as_ptr());
            (!s.is_null()).then(|| Session(glib::translate::from_glib_full(s)))
        }
    }

    fn start(&self) {
        unsafe { polkit_agent_session_initiate(self.0.as_ptr()) }
    }

    fn respond(&self, password: &Secret) {
        let text = password.c_string();
        unsafe { polkit_agent_session_response(self.0.as_ptr(), text.as_ptr()) }
    }

    fn cancel(&self) {
        unsafe { polkit_agent_session_cancel(self.0.as_ptr()) }
    }
}

struct Ask {
    request: Request,
    session: RefCell<Option<Session>>,
    /// O ajudante já perguntou a senha e está esperando.
    asked: Cell<bool>,
    /// Senha digitada antes de o ajudante perguntar.
    early: RefCell<Option<Secret>>,
    tries: Cell<u32>,
    field: gtk::Text,
    ok: gtk::Button,
    note: gtk::Label,
    main: glib::MainLoop,
    code: Cell<i32>,
}

pub fn window() -> glib::ExitCode {
    secret::protect();
    let mut data = Vec::new();
    let read = std::io::stdin().take(64 * 1024).read_to_end(&mut data);
    let Some(request) = read.ok().and_then(|_| Request::unpack(&data)) else { return glib::ExitCode::FAILURE };
    if !ui::prepare(&config::look(None)) || !gtk4_layer_shell::is_supported() {
        return glib::ExitCode::FAILURE;
    }

    let window = gtk::Window::builder().css_classes(["wind-popup", "dimmed"]).build();
    window.init_layer_shell();
    window.set_namespace(Some("wind-senha"));
    window.set_layer(Layer::Overlay);
    for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(e, true);
    }
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(KeyboardMode::Exclusive);

    let panel = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["panel", "ask"])
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .width_request(px(464))
        .build();
    let head = gtk::Box::builder().spacing(px(16)).build();
    let badge = gtk::Box::builder().css_classes(["ask-badge"]).halign(gtk::Align::Center).valign(gtk::Align::Start).build();
    let lock = Icon::new("lock", px(22));
    lock.set_hexpand(true);
    badge.append(&lock);
    head.append(&badge);
    let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(4)).valign(gtk::Align::Center).hexpand(true).build();
    texts.append(&ui::label("Senha de administrador", "ask-title"));
    let who = pam::account(request.uid).map(|(_, name)| name).unwrap_or_else(|| request.uid.to_string());
    let mut lines = vec![crate::markup::cut(&request.message, 300)];
    if !request.program.is_empty() {
        lines.push(format!("Pedido por: {}", crate::markup::cut(&request.program, 80)));
    }
    lines.push(format!("Usuário: {who}"));
    for text in lines {
        let l = ui::label(&text, "dim");
        l.set_wrap(true);
        l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        l.set_max_width_chars(1);
        l.set_hexpand(true);
        l.set_lines(4);
        texts.append(&l);
    }
    head.append(&texts);
    panel.append(&head);

    let pill = gtk::Box::builder().css_classes(["ask-field"]).margin_top(px(20)).build();
    let field = secret::field("Senha");
    pill.append(&field);
    panel.append(&pill);
    let note = gtk::Label::builder().css_classes(["ask-note"]).margin_top(px(8)).margin_bottom(px(8)).wrap(true).build();
    panel.append(&note);
    let buttons = gtk::Box::builder().spacing(px(12)).homogeneous(true).build();
    let cancel = gtk::Button::builder().label("Cancelar").css_classes(["pill-button"]).build();
    let ok = gtk::Button::builder().label("Autorizar").css_classes(["pill-button", "strong"]).build();
    buttons.append(&cancel);
    buttons.append(&ok);
    panel.append(&buttons);
    window.set_child(Some(&panel));

    let me = Rc::new(Ask {
        request,
        session: RefCell::default(),
        asked: Cell::new(false),
        early: RefCell::default(),
        tries: Cell::new(0),
        field,
        ok,
        note,
        main: glib::MainLoop::new(None, false),
        code: Cell::new(REFUSED),
    });
    let m = me.clone();
    me.field.connect_activate(move |_| m.submit());
    let m = me.clone();
    me.ok.connect_clicked(move |_| m.submit());
    let m = me.clone();
    cancel.connect_clicked(move |_| m.finish(REFUSED));
    let m = me.clone();
    window.connect_close_request(move |_| {
        m.finish(REFUSED);
        glib::Propagation::Stop
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let m = me.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            m.finish(REFUSED);
            return glib::Propagation::Stop;
        }
        if key.to_unicode().is_some_and(|c| !c.is_control()) && m.ok.is_sensitive() {
            m.note.set_label(if secret::caps_lock() { "O Caps Lock está ligado" } else { "" });
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);

    me.begin();
    window.present();
    me.field.grab_focus();
    me.main.run();
    glib::ExitCode::from(me.code.get() as u8)
}

impl Ask {
    fn finish(&self, code: i32) {
        self.code.set(code);
        if let Some(s) = self.session.borrow_mut().take() {
            s.cancel();
        }
        self.main.quit();
    }

    /// Uma sessão do polkit vale por uma tentativa.
    fn begin(self: &Rc<Self>) {
        self.asked.set(false);
        let Some(s) = Session::new(self.request.uid, &self.request.cookie) else { return self.finish(1) };
        let m = Rc::downgrade(self);
        s.0.connect_local("request", false, move |_| {
            if let Some(m) = m.upgrade() {
                let early = m.early.borrow_mut().take();
                match (early, m.session.borrow().as_ref()) {
                    (Some(pw), Some(s)) => s.respond(&pw),
                    _ => m.asked.set(true),
                }
            }
            None
        });
        for signal in ["show-error", "show-info"] {
            let m = Rc::downgrade(self);
            s.0.connect_local(signal, false, move |v| {
                if let (Some(m), Ok(text)) = (m.upgrade(), v[1].get::<String>()) {
                    m.note.set_label(text.trim());
                }
                None
            });
        }
        let m = Rc::downgrade(self);
        s.0.connect_local("completed", false, move |v| {
            let right = v[1].get::<bool>().unwrap_or(false);
            // Fora do aviso, porque aqui a sessão antiga ainda está em uso.
            let m = m.clone();
            glib::idle_add_local_once(move || {
                if let Some(m) = m.upgrade() {
                    m.completed(right);
                }
            });
            None
        });
        *self.session.borrow_mut() = Some(s.clone());
        s.start();
    }

    fn completed(self: &Rc<Self>, right: bool) {
        if self.session.borrow_mut().take().is_none() {
            return; // já cancelado
        }
        if right {
            return self.finish(0);
        }
        let tried = !self.ok.is_sensitive();
        self.set_busy(false);
        self.tries.set(self.tries.get() + 1);
        // Falhou antes de a pessoa tentar: o polkit não conseguiu perguntar.
        if !tried || self.tries.get() >= 5 {
            return self.finish(if tried { REFUSED } else { 1 });
        }
        self.note.set_label("Senha errada. Tente de novo.");
        self.field.grab_focus();
        self.begin();
    }

    fn set_busy(&self, on: bool) {
        self.ok.set_sensitive(!on);
        self.field.set_editable(!on);
    }

    fn submit(&self) {
        if !self.ok.is_sensitive() {
            return;
        }
        let pw = Secret::take(&self.field);
        self.set_busy(true);
        self.note.set_label("");
        if self.asked.replace(false) {
            if let Some(s) = &*self.session.borrow() {
                s.respond(&pw);
            }
        } else {
            *self.early.borrow_mut() = Some(pw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pedido_vai_e_volta_inteiro() {
        let r = Request {
            action: "org.exemplo.instalar".into(),
            message: "É preciso autorização".into(),
            cookie: "3-abc".into(),
            uid: 1000,
            program: "apt".into(),
        };
        assert_eq!(Request::unpack(&r.pack()), Some(r));
        assert_eq!(Request::unpack(b"lixo"), None);
        assert_eq!(Request::unpack(b""), None);
    }
}
