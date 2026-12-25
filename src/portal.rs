//! Diz aos aplicativos o tema e a cor de destaque da Wind, na hora em que mudam, pelo portal padrão
//! (org.freedesktop.appearance). Usam isso os aplicativos GTK 4, Qt, Electron, os navegadores e os Flatpaks.

use crate::bus;
use crate::config::{Config, Look};
use gtk::gio;
use gtk::glib::{Variant, prelude::*};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const NAME: &str = "org.freedesktop.impl.portal.desktop.wind";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.impl.portal.Settings";
const SPACE: &str = "org.freedesktop.appearance";
const XML: &str = r#"<node><interface name="org.freedesktop.impl.portal.Settings">
<method name="ReadAll"><arg type="as" direction="in"/><arg type="a{sa{sv}}" direction="out"/></method>
<method name="Read"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
<signal name="SettingChanged"><arg type="s"/><arg type="s"/><arg type="v"/></signal>
<property name="version" type="u" access="read"/>
</interface></node>"#;

fn values(look: &Look) -> HashMap<String, Variant> {
    let dark = look.theme.is_dark();
    let [r, g, b] = look.accent.rgb(dark).map(|v| v as f64 / 255.0);
    // 1 é escuro e 2 é claro.
    HashMap::from([("color-scheme".into(), (if dark { 1u32 } else { 2 }).to_variant()), ("accent-color".into(), (r, g, b).to_variant())])
}

/// O pedido pode vir vazio, com o nome inteiro ou terminado em "*".
fn wanted(spaces: &[String]) -> bool {
    spaces.is_empty() || spaces.iter().any(|s| s.is_empty() || s == SPACE || s.strip_suffix('*').is_some_and(|p| SPACE.starts_with(p)))
}

pub struct Portal {
    bus: RefCell<Option<gio::DBusConnection>>,
    last: RefCell<HashMap<String, Variant>>,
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
                        let out = if wanted(&spaces) { HashMap::from([(SPACE.to_string(), all.clone())]) } else { HashMap::new() };
                        return call.return_value(Some(&(out,).to_variant()));
                    }
                    let (space, key) = args.get::<(String, String)>().unwrap_or_default();
                    match all.get(&key).filter(|_| space == SPACE) {
                        Some(v) => call.return_value(Some(&Variant::tuple_from_iter([Variant::from_variant(v)]))),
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
        for (key, v) in new.iter().filter(|(k, v)| old.get(*k) != Some(*v)) {
            let args = Variant::tuple_from_iter([SPACE.to_variant(), key.to_variant(), Variant::from_variant(v)]);
            let _ = c.emit_signal(None, PATH, IFACE, "SettingChanged", Some(&args));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pedidos_do_portal() {
        assert!(wanted(&[]));
        assert!(wanted(&["org.freedesktop.*".into()]));
        assert!(wanted(&["org.gnome.desktop".into(), SPACE.into()]));
        assert!(!wanted(&["org.gnome.desktop.interface".into()]));
    }
}
