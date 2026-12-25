//! Confere a senha da conta pelo PAM, do mesmo jeito que a tela de login.

use crate::secret::Secret;
use libc::{c_char, c_int, c_void};
use std::ffi::{CStr, CString};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Regras em /etc/pam.d/. Sem o arquivo, o PAM recusaria qualquer senha.
pub const SERVICE: &str = "wind-bloqueio";

const SUCCESS: c_int = 0;
const PROMPT_ECHO_OFF: c_int = 1;
const PROMPT_ECHO_ON: c_int = 2;
const ERROR_MSG: c_int = 3;
const TEXT_INFO: c_int = 4;
const BUF_ERR: c_int = 5;
const CONV_ERR: c_int = 19;
const MAXTRIES: c_int = 11;
const REFRESH_CRED: c_int = 0x10;
const MAX_MESSAGES: c_int = 32;

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    code: c_int,
}

#[repr(C)]
struct Conversation {
    talk: extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int,
    data: *mut c_void,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(service: *const c_char, user: *const c_char, conv: *const Conversation, handle: *mut *mut c_void) -> c_int;
    fn pam_authenticate(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_setcred(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(handle: *mut c_void, status: c_int) -> c_int;
}

struct Talk<'a> {
    password: Secret,
    user: &'a CStr,
    say: &'a dyn Fn(String),
}

extern "C" fn talk(n: c_int, messages: *mut *const Message, out: *mut *mut Response, data: *mut c_void) -> c_int {
    // Um pânico não pode atravessar para o código em C.
    catch_unwind(AssertUnwindSafe(|| {
        if !(1..=MAX_MESSAGES).contains(&n) || messages.is_null() || out.is_null() || data.is_null() {
            return CONV_ERR;
        }
        let (n, t) = (n as usize, unsafe { &*(data as *const Talk) });
        // O PAM libera estas respostas com free().
        let replies = unsafe { libc::calloc(n, size_of::<Response>()) } as *mut Response;
        if replies.is_null() {
            return BUF_ERR;
        }
        for i in 0..n {
            let m = unsafe { &**messages.add(i) };
            let answer = match m.style {
                PROMPT_ECHO_OFF => unsafe { libc::strdup(t.password.as_ptr()) },
                PROMPT_ECHO_ON => unsafe { libc::strdup(t.user.as_ptr()) },
                ERROR_MSG | TEXT_INFO => {
                    if !m.text.is_null() {
                        (t.say)(unsafe { CStr::from_ptr(m.text) }.to_string_lossy().trim().to_string());
                    }
                    std::ptr::null_mut()
                }
                _ => std::ptr::null_mut(),
            };
            unsafe { (*replies.add(i)).text = answer };
        }
        unsafe { *out = replies };
        SUCCESS
    }))
    .unwrap_or(CONV_ERR)
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Answer {
    Right,
    Wrong,
    /// Muitas tentativas: o sistema pediu para esperar.
    Wait,
    /// O PAM nem chegou a conferir.
    Broken,
}

/// Demora de propósito quando a senha está errada, então roda fora da thread da interface.
/// `say` recebe recados do sistema, como "conta travada por 10 minutos".
pub fn check(service: &str, user: &str, password: &Secret, say: &dyn Fn(String)) -> Answer {
    let (Ok(service), Ok(user)) = (CString::new(service), CString::new(user)) else { return Answer::Broken };
    let t = Talk { password: password.c_string(), user: &user, say };
    let conv = Conversation { talk, data: &t as *const Talk as *mut c_void };
    let mut handle = std::ptr::null_mut();
    unsafe {
        if pam_start(service.as_ptr(), user.as_ptr(), &conv, &mut handle) != SUCCESS || handle.is_null() {
            return Answer::Broken;
        }
        let r = pam_authenticate(handle, 0);
        if r == SUCCESS {
            // Renova bilhetes de rede (Kerberos), se houver. Falhar aqui não impede de entrar.
            pam_setcred(handle, REFRESH_CRED);
        }
        pam_end(handle, r);
        match r {
            SUCCESS => Answer::Right,
            MAXTRIES => Answer::Wait,
            // Erros de abertura e de sistema, e serviço sem módulo.
            1..=5 | 9 | 28 => Answer::Broken,
            _ => Answer::Wrong,
        }
    }
}

/// O bloqueio só pode começar se houver como conferir a senha depois.
pub fn ready() -> bool {
    ["/etc/pam.d", "/usr/lib/pam.d"].iter().any(|d| std::path::Path::new(d).join(SERVICE).is_file())
}

/// Nome de entrada e nome para mostrar da conta em uso.
pub fn account(uid: u32) -> Option<(String, String)> {
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as c_char; 16 * 1024];
    let mut found = std::ptr::null_mut();
    let r = unsafe { libc::getpwuid_r(uid, &mut entry, buf.as_mut_ptr(), buf.len(), &mut found) };
    if r != 0 || found.is_null() {
        return None;
    }
    let text = |p: *const c_char| if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() };
    let login = text(entry.pw_name);
    let shown = shown_name(&login, &text(entry.pw_gecos));
    Some((login, shown))
}

/// O nome completo do cadastro ou, sem ele, o de entrada com a primeira letra maiúscula.
pub fn shown_name(login: &str, gecos: &str) -> String {
    let full = gecos.split(',').next().unwrap_or_default().trim();
    if !full.is_empty() {
        return full.into();
    }
    let mut c = login.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servico_que_nao_existe_nunca_libera() {
        // Sem arquivo próprio vale o "other", que recusa.
        let (login, _) = account(unsafe { libc::getuid() }).unwrap();
        for pw in ["", "qualquer"] {
            assert_ne!(check("wind-nao-existe", &login, &Secret::from(pw), &|_| {}), Answer::Right);
        }
        assert_eq!(check("com\0zero", &login, &Secret::from(""), &|_| {}), Answer::Broken);
    }

    #[test]
    fn senha_errada_nunca_libera() {
        // Usa as regras reais quando a Wind está instalada; se não, cai no "other", que recusa.
        let (login, _) = account(unsafe { libc::getuid() }).unwrap();
        assert_ne!(check(SERVICE, &login, &Secret::from("esta não é a senha 9f3"), &|_| {}), Answer::Right);
    }

    #[test]
    fn conta_desconhecida_nao_tem_nome() {
        assert!(account(3_999_999_999).is_none());
    }
}
