//! Diz aos aplicativos o tema e a cor de destaque da Wind, na hora em que mudam, pelo portal padrão
//! (org.freedesktop.appearance). Usam isso os aplicativos GTK 4, Qt, Electron, os navegadores e os Flatpaks.

use crate::bus;
use crate::config::{Config, Look};
use gtk::gio;
use gtk::glib::Variant;
use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const NAME: &str = "org.freedesktop.impl.portal.desktop.wind";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.impl.portal.Settings";
const SPACE: &str = "org.freedesktop.appearance";
/// Letra e tamanho do texto, lidos daqui pelos aplicativos GTK em Flatpak.
const LETTERS: &str = "org.gnome.desktop.interface";
const XML: &str = r#"<node><interface name="org.freedesktop.impl.portal.Settings">
<method name="ReadAll"><arg type="as" direction="in"/><arg type="a{sa{sv}}" direction="out"/></method>
<method name="Read"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
<signal name="SettingChanged"><arg type="s"/><arg type="s"/><arg type="v"/></signal>
<property name="version" type="u" access="read"/>
</interface></node>"#;

type Values = HashMap<(&'static str, &'static str), Variant>;

fn values(look: &Look) -> Values {
    let dark = look.theme.is_dark();
    let [r, g, b] = look.accent.rgb(dark).map(|v| v as f64 / 255.0);
    // 1 é escuro e 2 é claro.
    let mut out = HashMap::from([
        ((SPACE, "color-scheme"), (if dark { 1u32 } else { 2 }).to_variant()),
        ((SPACE, "accent-color"), (r, g, b).to_variant()),
        ((SPACE, "contrast"), u32::from(look.contrast).to_variant()),
        ((SPACE, "reduced-motion"), u32::from(look.still).to_variant()),
    ]);
    // Sem escolha da pessoa, vale o que o sistema dela já tem.
    let system = gio::SettingsSchemaSource::default().and_then(|s| s.lookup(LETTERS, true)).map(|_| gio::Settings::new(LETTERS));
    let font =
        if look.font.is_empty() { system.as_ref().map(|s| s.string("font-name").to_string()) } else { Some(format!("{} 11", look.font)) };
    let text = if look.text == 100 { system.map(|s| s.double("text-scaling-factor")) } else { Some(look.text as f64 / 100.0) };
    if let (Some(f), Some(t)) = (font, text) {
        out.insert((LETTERS, "font-name"), f.to_variant());
        out.insert((LETTERS, "text-scaling-factor"), t.to_variant());
    }
    out
}

/// O pedido pode vir vazio, com o nome inteiro ou terminado em "*".
fn wanted(spaces: &[String], space: &str) -> bool {
    spaces.is_empty() || spaces.iter().any(|s| s.is_empty() || s == space || s.strip_suffix('*').is_some_and(|p| space.starts_with(p)))
}

pub struct Portal {
    bus: RefCell<Option<gio::DBusConnection>>,
    last: RefCell<Values>,
}

impl Portal {
    pub fn serve(config: Config) -> Rc<Self> {
        let me = Rc::new(Portal { bus: RefCell::default(), last: RefCell::new(values(&config.get().look)) });
        let p = me.clone();
        gtk::glib::spawn_future_local(async move {
            let Some(c) = bus::session().await else { return };
            let weak = Rc::downgrade(&p);
            let done = c
                .register_object(PATH, &bus::interface(XML))
                .method_call(move |_, _, _, _, method, args, call| {
                    let Some(p) = weak.upgrade() else { return bus::refuse(call, "org.freedesktop.DBus.Error.Failed", "encerrando") };
                    let all = p.last.borrow();
                    if method == "ReadAll" {
                        let spaces: Vec<String> = args.child_value(0).get().unwrap_or_default();
                        let mut out: HashMap<&str, HashMap<&str, Variant>> = HashMap::new();
                        for ((space, key), v) in all.iter().filter(|((s, _), _)| wanted(&spaces, s)) {
                            out.entry(space).or_default().insert(key, v.clone());
                        }
                        return call.return_value(Some(&(out,).to_variant()));
                    }
                    let (space, key) = args.get::<(String, String)>().unwrap_or_default();
                    match all.iter().find(|((s, k), _)| *s == space && *k == key) {
                        Some((_, v)) => call.return_value(Some(&Variant::tuple_from_iter([Variant::from_variant(v)]))),
                        None => bus::refuse(call, "org.freedesktop.portal.Error.NotFound", "a Wind não tem essa preferência"),
                    }
                })
                .property(|_, _, _, _, _| 1u32.to_variant())
                .build();
            if let Err(e) = done {
                return eprintln!("wind-shell: tema dos aplicativos: {e}");
            }
            let _ = gio::bus_own_name_on_connection(&c, NAME, gio::BusNameOwnerFlags::NONE, |_, _| {}, |_, _| {});
            *p.bus.borrow_mut() = Some(c);
        });
        me
    }

    /// Avisa os aplicativos abertos do que mudou.
    pub fn update(&self, look: &Look) {
        let new = values(look);
        let old = self.last.replace(new.clone());
        let bus = self.bus.borrow();
        let Some(c) = &*bus else { return };
        for ((space, key), v) in new.iter().filter(|(k, v)| old.get(*k) != Some(*v)) {
            let args = Variant::tuple_from_iter([space.to_variant(), key.to_variant(), Variant::from_variant(v)]);
            let _ = c.emit_signal(None, PATH, IFACE, "SettingChanged", Some(&args));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pedidos_do_portal() {
        assert!(wanted(&[], SPACE));
        assert!(wanted(&["org.freedesktop.*".into()], SPACE));
        assert!(wanted(&["org.gnome.desktop".into(), SPACE.into()], SPACE));
        assert!(!wanted(&["org.gnome.desktop.interface".into()], SPACE));
        assert!(wanted(&["org.gnome.*".into()], LETTERS));
    }
}
