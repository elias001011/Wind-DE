//! Liga e desliga os programas de apoio conforme as preferências.

use crate::colors::{self, Theme};
use crate::config::Config;
use crate::helper::Helper;
use crate::{night, ui};
use std::cell::Cell;

pub const KEYBOARD: &str = "wvkbd-mobintl";
pub const READER: &str = "orca";

pub struct Support {
    config: Config,
    light: Helper,
    keyboard: Helper,
    reader: Helper,
    started: Cell<bool>,
}

impl Support {
    pub fn new(config: Config) -> Self {
        let me = Support {
            config,
            light: Helper::new(night::PROGRAM),
            keyboard: Helper::new(KEYBOARD),
            reader: Helper::new(READER),
            started: Cell::default(),
        };
        me.apply();
        me.started.set(true);
        me
    }

    pub fn apply(&self) {
        let d = self.config.get();
        self.light.set(night::args(&d.night));
        let was = self.keyboard.running();
        self.keyboard.set(d.touch_keys.then(|| keyboard(d.look.theme, &d.look.font)));
        // Começa escondido com a sessão. Quem acabou de ligar a chave quer ver o teclado.
        if self.started.get() && !was {
            self.show_keyboard();
        }
        self.reader.set(d.reader.then(|| vec!["--replace".into()]));
    }

    /// O teclado está ligado e pronto para aparecer.
    pub fn keyboard(&self) -> bool {
        self.keyboard.running()
    }

    pub fn toggle_keyboard(&self) {
        self.keyboard.signal(libc::SIGRTMIN());
    }

    fn show_keyboard(&self) {
        if self.keyboard.running() {
            self.keyboard.signal_soon(libc::SIGUSR2);
        }
    }
}

/// Teclado nas cores e na letra da Wind.
fn keyboard(theme: Theme, font: &str) -> Vec<String> {
    let color = |name: &str| colors::value(theme, name).trim_start_matches('#').to_string();
    let (bg, key, special, press, text) = (color("--w-bg"), color("--w-up"), color("--w-list"), color("--w-press"), color("--w-fg"));
    let height = ui::screen().map_or(300, |s| (s.1 * 3 / 10).clamp(220, 420)).to_string();
    let font = format!("{} {}", if font.is_empty() { crate::config::FONT } else { font }, 15);
    [
        "--hidden",
        "-L",
        &height,
        "-R",
        "10",
        "--fn",
        &font,
        "--bg",
        &bg,
        "--fg",
        &key,
        "--fg-sp",
        &special,
        "--press",
        &press,
        "--press-sp",
        &press,
        "--text",
        &text,
        "--text-sp",
        &text,
    ]
    .map(String::from)
    .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_uses_the_theme() {
        let a = keyboard(Theme::Dark { black: true }, "").join(" ");
        assert!(a.contains("--bg 000000") && a.contains("--text f1f1f4") && a.contains("--fn Inter 15"), "{a}");
    }
}
