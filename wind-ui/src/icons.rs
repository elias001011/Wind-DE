//! Tema de ícones dos aplicativos.

use crate::config::Look;
use gtk::gio;
use gtk::prelude::*;

/// Usa o tema de ícones escolhido pela pessoa e acompanha se ele mudar. O resultado precisa ficar guardado:
/// o aviso de mudança para quando ele some.
pub fn follow(look: impl Fn() -> Look + 'static) -> Option<gio::Settings> {
    const SCHEMA: &str = "org.gnome.desktop.interface";
    gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    let settings = gio::Settings::new(SCHEMA);
    apply(&settings, &look());
    settings.connect_changed(None, move |s, _| apply(s, &look()));
    Some(settings)
}

pub fn apply(s: &gio::Settings, look: &Look) {
    let Some(g) = gtk::Settings::default() else { return };
    // Sem escolha da pessoa, vale o da cor de destaque. O padrão do dconf é o de quando a sessão começou.
    let own = s.user_value("icon-theme").and_then(|v| v.str().map(str::to_string));
    g.set_gtk_icon_theme_name(Some(&own.unwrap_or_else(|| look.accent.icons())));
    g.set_gtk_enable_animations(s.boolean("enable-animations") && !look.still);
}
