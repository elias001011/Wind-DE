//! Tamanho, cores, formas e letra.

use crate::colors;
use crate::config::{FONT, Look};
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};

thread_local! {
    static SCALE: Cell<f64> = const { Cell::new(1.0) };
    /// Tamanho só do texto. 1 é o padrão.
    static TEXT: Cell<f64> = const { Cell::new(1.0) };
    static STYLE: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    static BARS: Cell<(f64, f64)> = const { Cell::new((1.0, 1.0)) };
}

/// Converte uma medida do desenho (tela de 1080 linhas) para o tamanho em uso.
pub fn px(n: i32) -> i32 {
    (n as f64 * SCALE.get()).round() as i32
}

/// O mesmo sem arredondar, para o que é desenhado à mão.
pub fn pxf(n: f32) -> f32 {
    n * SCALE.get() as f32
}

/// Área da menor tela ligada, já descontada a escala do monitor.
pub fn screen() -> Option<(i32, i32)> {
    let monitors = gdk::Display::default()?.monitors();
    let sizes = monitors.iter::<gdk::Monitor>().flatten().map(|m| (m.geometry().width(), m.geometry().height()));
    sizes.filter(|(w, h)| (1..=32_768).contains(w) && (1..=32_768).contains(h)).min_by_key(|(_, h)| *h)
}

/// Tamanho da interface: 1 em telas de 1080 linhas ou mais, um pouco menor nas baixas.
/// `wish` é a escala escolhida pela pessoa; o resultado sempre deixa o menu caber na tela.
pub fn fit(screen: (i32, i32), wish: f64) -> f64 {
    let (w, h) = (screen.0 as f64, screen.1 as f64);
    let base = (h / 1080.0).clamp(0.85, 1.0) * wish.clamp(0.5, 2.5);
    let most = f64::min((h - 60.0) / 640.0, (w - 40.0) / 760.0).max(0.5);
    (base.min(most) * 100.0).round() / 100.0
}

pub fn scale() -> f64 {
    SCALE.get()
}

pub fn set_scale(k: f64) {
    SCALE.set(k);
}

/// Troca as medidas em "Bx", do que fica dentro das barras, por px.
fn bar_css(css: &str) -> String {
    let k = BARS.get().0;
    let mut parts = css.split("Bx");
    let mut out = parts.next().unwrap_or_default().to_string();
    for next in parts {
        let start = out.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |i| i + 1);
        let n = out[start..].parse::<f64>().unwrap_or_default();
        out.truncate(start);
        out.push_str(&format!("{:.2}px{next}", n * k));
    }
    out
}

/// Aplica a escala a todas as medidas em px do CSS. Linhas de 1 e 2 px continuam finas,
/// e o que estiver escrito como "Px" fica do tamanho que está.
pub fn scale_css(css: &str) -> String {
    let (k, text) = (SCALE.get(), TEXT.get());
    let mut out = String::with_capacity(css.len() + 256);
    let mut rest = css;
    while let Some(at) = rest.find("px") {
        let head = &rest[..at];
        let start = head.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |i| i + 1);
        out.push_str(&head[..start]);
        match head[start..].parse::<f64>() {
            Ok(n) if n > 2.0 => {
                let letter = head[..start].trim_end().ends_with("font-size:");
                out.push_str(&format!("{:.2}", n * k * if letter { text } else { 1.0 }));
            }
            _ => out.push_str(&head[start..]),
        }
        out.push_str("px");
        rest = &rest[at + 2..];
    }
    (out + rest).replace("Px", "px")
}

/// Tamanho das barras, em relação ao padrão, e a opacidade delas. Só a própria Wind tem barras.
pub fn set_bars(size: f64, opacity: f64) {
    BARS.set((size, opacity));
}

/// Cores, formas e letra. Vale para a interface, a tela de bloqueio e a janela de senha.
pub fn style(display: &gdk::Display, look: &Look) {
    if let Some(s) = screen() {
        set_scale(fit(s, look.scale));
    }
    let css = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    STYLE.replace(Some(css));
    recolor(look);
    // Sem "hinting": em letra pequena ele apagava o pingo do i e o topo do f.
    if let Some(s) = gtk::Settings::default() {
        s.set_property("gtk-font-rendering", gtk::FontRendering::Manual);
        s.set_gtk_xft_antialias(1);
        s.set_gtk_xft_hinting(0);
        s.set_gtk_xft_hintstyle(Some("hintnone"));
    }
}

/// Troca as cores na hora, sem refazer nenhuma janela.
pub fn recolor(look: &Look) {
    TEXT.set(look.text as f64 / 100.0);
    STYLE.with_borrow(|css| {
        if let Some(css) = css {
            let shapes = scale_css(&bar_css(include_str!("../../data/style.css")));
            // Vale para as janelas prontas do GTK, como a de escolher um arquivo.
            if let Some(s) = gtk::Settings::default() {
                if look.still {
                    s.set_gtk_enable_animations(false);
                }
                // Do GTK 4.20 em diante a propriedade é outra, e a antiga só gera aviso.
                let nick = if look.theme.is_dark() { "dark" } else { "light" };
                let new = s
                    .find_property("gtk-interface-color-scheme")
                    .and_then(|p| glib::EnumClass::with_type(p.value_type())?.to_value_by_nick(nick));
                if let Some(v) = new {
                    s.set_property_from_value("gtk-interface-color-scheme", &v);
                } else {
                    s.set_gtk_application_prefer_dark_theme(look.theme.is_dark());
                }
            }
            css.load_from_string(&format!(
                "{}{}:root {{ --w-bar: alpha(var(--w-bg), {:.2}); --w-accent-dark: {}; --w-font: \"{}\"; }}\n{shapes}{}{}{}",
                colors::css(look.theme, look.accent),
                if look.contrast { colors::stronger(look.theme) } else { "" },
                BARS.get().1,
                colors::hex(look.accent.rgb(true)),
                if look.font.is_empty() { FONT } else { &look.font },
                colors::dots(),
                if look.shadows { "" } else { ".wind-settings.csd { --w-shadow: transparent; }" },
                if look.still { "* { transition-duration: 0s; animation-duration: 0s; }" } else { "" }
            ));
        }
    });
}

/// Ajustes de ambiente só da interface.
pub const OWN_ENV: [(&str, &str); 2] = [("GSK_RENDERER", "cairo"), ("GDK_DEBUG", "no-portals")];

/// Ajustes de ambiente da interface, antes de o GTK abrir.
pub fn own_env() {
    for (key, value) in OWN_ENV {
        if std::env::var_os(key).is_none() {
            // Seguro: ainda não existe nenhuma outra thread.
            unsafe { std::env::set_var(key, value) };
        }
    }
}

/// Abre o GTK para as telas que rodam em processo próprio.
pub fn prepare(look: &Look) -> bool {
    own_env();
    if gtk::init().is_err() {
        return false;
    }
    let Some(d) = gdk::Display::default() else { return false };
    style(&d, look);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_muda_so_as_medidas() {
        set_scale(0.5);
        assert_eq!(scale_css("a{b:10px 1px 3.0px;c:0.4;d:-6px}"), "a{b:5.00px 1px 1.50px;c:0.4;d:-3.00px}");
        set_scale(1.0);
    }
}
