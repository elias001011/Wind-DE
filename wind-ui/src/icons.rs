//! Tema de ícones dos aplicativos.

use crate::config::Look;
use gtk::gio;
use gtk::prelude::*;

/// Usa o tema de ícones escolhido pela pessoa e acompanha se ele mudar. O resultado precisa ficar guardado:
/// o aviso de mudança para quando ele some.
pub fn follow(look: impl Fn() -> Look + 'static) -> Option<gio::Settings> {
    let settings = settings()?;
    apply(&settings, &look());
    settings.connect_changed(None, move |s, _| apply(s, &look()));
    Some(settings)
}

/// As preferências de aparência dos aplicativos, se o sistema as tiver.
pub fn settings() -> Option<gio::Settings> {
    const SCHEMA: &str = "org.gnome.desktop.interface";
    gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    Some(gio::Settings::new(SCHEMA))
}

/// O tema em uso. Sem escolha da pessoa, é o da cor de destaque: o padrão do dconf é o de quando a sessão começou.
pub fn theme(s: Option<&gio::Settings>, look: &Look) -> String {
    let own = s.and_then(|s| s.user_value("icon-theme")).and_then(|v| v.str().map(str::to_string));
    own.unwrap_or_else(|| look.accent.icons())
}

pub fn apply(s: &gio::Settings, look: &Look) {
    let Some(g) = gtk::Settings::default() else { return };
    g.set_gtk_icon_theme_name(Some(&theme(Some(s), look)));
    g.set_gtk_enable_animations(s.boolean("enable-animations") && !look.still);
}
