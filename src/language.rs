//! Idioma da sessão. A escolha vale só para a conta da pessoa e não pede senha: quem a aplica é o `wind-session`, na
//! entrada, e por isso ela chega também aos aplicativos. A tela de entrada segue o idioma do sistema.

use crate::config::Language;
use crate::{greeter, system};
use gtk::gio;
use std::process::Command;

/// O que o ajudante e o `wind-session` entendem, e o nome no sistema.
fn locale(l: Language) -> Option<(&'static str, &'static str)> {
    match l {
        Language::System => None,
        Language::Portuguese => Some(("pt", "pt_BR.utf8")),
        Language::English => Some(("en", "en_US.utf8")),
    }
}

/// A escolha só aparece depois de sair e entrar?
pub fn waits(l: Language) -> bool {
    let after = match l {
        Language::System => {
            let all = greeter::system_locale();
            let get = |k: &str| all.iter().filter_map(|v| v.split_once('=')).find(|v| v.0 == k).map(|v| v.1.to_string());
            wind_ui::i18n::speaks(get)
        }
        l => l == Language::Portuguese,
    };
    after != crate::i18n::portuguese()
}

/// O sistema tem os textos e formatos deste idioma?
fn has(name: &str, list: &str) -> bool {
    list.lines().any(|l| l.trim().replace("UTF-8", "utf8") == name)
}

/// Deixa o idioma pronto para a próxima entrada. Só pede a senha se o sistema ainda não o tiver.
pub async fn prepare(l: Language) -> Result<(), String> {
    let Some((word, name)) = locale(l) else { return Ok(()) };
    let there = gio::spawn_blocking(move || {
        Command::new("locale").arg("-a").output().is_ok_and(|o| has(name, &String::from_utf8_lossy(&o.stdout)))
    });
    if there.await.unwrap_or(false) { Ok(()) } else { system::run(&["idioma", word]).await }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_language_the_system_has() {
        let list = "C\nC.utf8\npt_BR.utf8\nen_US.UTF-8\n";
        assert!(has("pt_BR.utf8", list) && has("en_US.utf8", list));
        assert!(!has("en_US.utf8", "C\nen_US\nen_US.iso88591\npt_BR.utf8\n"));
    }
}
