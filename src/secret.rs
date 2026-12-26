//! Senha digitada: guardada o mínimo de tempo e apagada da memória ao ser solta.
//! Nunca vai para registro, argumento de programa ou disco.

use gtk::prelude::*;
use std::sync::atomic::{Ordering, compiler_fence};

pub struct Secret(Vec<u8>);

/// Escreve zeros de um jeito que o compilador não pode pular.
fn wipe(p: *mut u8, len: usize) {
    for i in 0..len {
        unsafe { p.add(i).write_volatile(0) };
    }
    compiler_fence(Ordering::SeqCst);
}

impl Secret {
    /// Tira a senha do campo e o deixa vazio.
    pub fn take(field: &gtk::Text) -> Self {
        let text = field.text();
        let s = Secret(text.as_bytes().to_vec());
        // `text` é uma cópia só nossa: apaga antes de devolver a memória.
        wipe(text.as_ptr() as *mut u8, text.len());
        drop(text);
        field.set_text("");
        s
    }

    /// Passa a cuidar de bytes já prontos, sem copiar.
    pub fn from_bytes(v: Vec<u8>) -> Self {
        Secret(v)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// Cópia terminada em zero, como as bibliotecas em C pedem. Também se apaga sozinha.
    pub fn c_string(&self) -> Secret {
        let mut v = Vec::with_capacity(self.0.len() + 1);
        v.extend(self.0.iter().copied().take_while(|b| *b != 0));
        v.push(0);
        Secret(v)
    }

    pub fn as_ptr(&self) -> *const libc::c_char {
        self.0.as_ptr().cast()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
impl From<&str> for Secret {
    fn from(s: &str) -> Self {
        Secret(s.as_bytes().to_vec())
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(self.0.as_mut_ptr(), self.0.len());
    }
}

/// Campo de senha com memória protegida, sem copiar, sem sugestões e sem menu.
pub fn field(hint: &str) -> gtk::Text {
    let t = gtk::Text::builder()
        .buffer(&gtk::PasswordEntryBuffer::new())
        .visibility(false)
        .placeholder_text(hint)
        .hexpand(true)
        .max_length(512)
        .input_purpose(gtk::InputPurpose::Password)
        .input_hints(gtk::InputHints::PRIVATE | gtk::InputHints::NO_SPELLCHECK | gtk::InputHints::NO_EMOJI)
        .enable_emoji_completion(false)
        .build();
    t.update_property(&[gtk::accessible::Property::Label(hint)]);
    t
}

/// Impede que outro programa leia a memória deste processo ou que ela vá para um arquivo de falha.
pub fn protect() {
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0);
        let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        libc::setrlimit(libc::RLIMIT_CORE, &none);
    }
}

/// Volta ao normal num programa que continua aberto depois de a senha sair da memória.
pub fn unprotect() {
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 1) };
}

pub fn caps_lock() -> bool {
    let seat = gtk::gdk::Display::default().and_then(|d| d.default_seat());
    seat.and_then(|s| s.keyboard()).is_some_and(|k| k.is_caps_locked())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copia_em_c_para_no_zero() {
        let s = Secret::from("a\0b").c_string();
        assert_eq!(s.0, b"a\0");
        assert!(Secret::from("").is_empty());
    }
}
