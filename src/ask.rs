//! Janela da senha de administrador. Roda em processo próprio, um por pedido.

use crate::config;
use crate::dialog::Dialog;
use crate::i18n::tr;
use crate::pam;
use crate::secret::{self, Secret};
use crate::ui;
use gtk::glib::{self, Bytes, Variant};
use gtk::prelude::*;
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
    /// Em cima do que é o pedido, quando ele é da própria Wind. Pode ficar vazio.
    pub subject: String,
}

impl Request {
    pub fn pack(&self) -> Bytes {
        (&self.action, &self.message, &self.cookie, self.uid, &self.program, &self.subject).to_variant().data_as_bytes()
    }

    pub fn unpack(data: &[u8]) -> Option<Self> {
        let v = Variant::from_data::<(String, String, String, u32, String, String), _>(Vec::from(data));
        if !v.is_normal_form() {
            return None;
        }
        let (action, message, cookie, uid, program, subject) = v.get()?;
        Some(Request { action, message, cookie, uid, program, subject })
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

    let who = pam::account(request.uid).map(|(_, name)| name).unwrap_or_else(|| request.uid.to_string());
    let mut lines = vec![crate::markup::cut(&request.message, 300)];
    if !request.subject.is_empty() {
        lines.push(crate::markup::cut(&request.subject, 200));
    }
    if !request.program.is_empty() {
        lines.push(tf!("Pedido por: {}", crate::markup::cut(&request.program, 80)));
    }
    lines.push(tf!("Usuário: {}", who));
    let pill = gtk::Box::builder().css_classes(["ask-field"]).build();
    let field = secret::field(tr("Senha"));
    pill.append(&field);
    let dialog = Dialog::new("wind-senha", "lock", tr("Senha de administrador"), &lines, Some(pill.upcast_ref()), tr("Autorizar"));

    dialog.keep_note();

    let me = Rc::new(Ask {
        request,
        session: RefCell::default(),
        asked: Cell::new(false),
        early: RefCell::default(),
        tries: Cell::new(0),
        field,
        ok: dialog.yes.clone(),
        note: dialog.note.clone(),
        main: glib::MainLoop::new(None, false),
        code: Cell::new(REFUSED),
    });
    let m = me.clone();
    me.field.connect_activate(move |_| m.submit());
    let m = me.clone();
    me.ok.connect_clicked(move |_| m.submit());
    let m = me.clone();
    dialog.on_cancel(move || m.finish(REFUSED));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let m = me.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key.to_unicode().is_some_and(|c| !c.is_control()) && m.ok.is_sensitive() {
            m.note.set_label(if secret::caps_lock() { tr("O Caps Lock está ligado") } else { "" });
        }
        glib::Propagation::Proceed
    });
    dialog.window.add_controller(keys);

    me.begin();
    dialog.window.present();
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
        s.0.connect_local("request", false, move |v| {
            if let Some(m) = m.upgrade() {
                let early = m.early.borrow_mut().take();
                match (early, m.session.borrow().as_ref()) {
                    (Some(pw), Some(s)) => s.respond(&pw),
                    _ => {
                        m.asked.set(true);
                        // PAM pode pedir um código ou outra resposta depois
                        // da senha. O campo precisa voltar a aceitar entrada.
                        m.set_busy(false);
                        if let Some(text) = v.get(1).and_then(|p| p.get::<String>().ok()) {
                            m.note.set_label(crate::i18n::known(text.trim()));
                        }
                        m.field.grab_focus();
                    }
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
        self.note.set_label(tr("Senha errada. Tente de novo."));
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
            subject: "Pacote: mpv".into(),
        };
        assert_eq!(Request::unpack(&r.pack()), Some(r));
        assert_eq!(Request::unpack(b"lixo"), None);
        assert_eq!(Request::unpack(b""), None);
    }
}
