//! O firewall nativo, opcional, sem serviço residente. A chave lê as regras reais.
use super::{App, Card, page, row, say};
use crate::i18n::tr;
use crate::{system, ui};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;
use std::process::{Command, Stdio};
use std::rc::Rc;

const HELPER: &str = "/usr/lib/wind/wind-firewall";

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Missing,
    Off,
    On,
    OnExternal,
    External,
    Unsupported,
    Error,
}

impl State {
    fn from_output(s: &str) -> Self {
        match s.trim() {
            "missing" => Self::Missing,
            "off" => Self::Off,
            "on" => Self::On,
            "on_external" => Self::OnExternal,
            "external" => Self::External,
            "unsupported" => Self::Unsupported,
            _ => Self::Error,
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::Missing => tr("Instale o nftables para usar o firewall da Wind."),
            Self::Off => tr("Firewall da Wind desligado."),
            Self::On => tr("Firewall da Wind ligado."),
            Self::OnExternal => tr("O firewall da Wind está ligado; há outras regras no sistema."),
            Self::External => tr("Outro firewall ou regras próprias já existem. A Wind não muda essas regras."),
            Self::Unsupported => tr("Este sistema não oferece suporte ao firewall nftables."),
            Self::Error => tr("Não consegui consultar o estado do firewall."),
        }
    }
}

async fn state() -> State {
    gio::spawn_blocking(|| {
        let Ok(out) = Command::new("/usr/bin/pkexec").args(["--disable-internal-agent", HELPER, "status"])
            .stdin(Stdio::null()).stderr(Stdio::null()).output() else { return State::Error };
        if !out.status.success() {
            return State::Error;
        }
        State::from_output(&String::from_utf8_lossy(&out.stdout))
    }).await.unwrap_or(State::Error)
}

async fn change(on: bool) -> Result<(), String> {
    gio::spawn_blocking(move || {
        let out = Command::new("/usr/bin/pkexec").args([HELPER, if on { "enable" } else { "disable" }])
            .stdin(Stdio::null()).status();
        match out.ok().and_then(|s| s.code()) {
            Some(0) => Ok(()),
            Some(126) => Err(String::new()),
            Some(127) => Err(tr("A senha de administrador não foi confirmada.").into()),
            _ => Err(tr("Não consegui mudar o firewall.").into()),
        }
    }).await.unwrap_or_else(|_| Err(tr("Não consegui mudar o firewall.").into()))
}

struct Page {
    line: gtk::Box,
    switch: gtk::Switch,
    install: gtk::Button,
    refresh: gtk::Button,
    busy: Cell<bool>,
    quiet: Cell<bool>,
}

pub fn build(_: &Rc<App>) -> gtk::Widget {
    let root = page();
    let card = Card::new();
    let title = tr("Firewall");
    let switch = gtk::Switch::builder().valign(gtk::Align::Center).visible(false).build();
    switch.update_property(&[gtk::accessible::Property::Label(title)]);
    let install = gtk::Button::builder().label(tr("Instalar")).css_classes(["pill-button"]).valign(gtk::Align::Center).visible(false).build();
    let refresh = ui::icon_button("restart", ui::px(18), tr("Consultar novamente"), "round");
    let end = gtk::Box::builder().spacing(ui::px(8)).build();
    end.append(&install);
    end.append(&switch);
    end.append(&refresh);
    let line = row(Some("shield"), title, tr("Consultando o estado…"), Some(end.upcast_ref()));
    card.add(&line);
    root.append(&card.0);
    root.append(&ui::note(tr("Quando ligado, bloqueia novas conexões de entrada, inclusive IPv6. Seus acessos à internet continuam; compartilhamentos de arquivos e outros serviços locais podem precisar de ajustes.")));
    let me = Rc::new(Page { line, switch, install, refresh, busy: Cell::new(false), quiet: Cell::new(false) });
    let weak = Rc::downgrade(&me);
    me.switch.connect_active_notify(move |s| {
        let Some(me) = weak.upgrade().filter(|m| !m.quiet.get() && !m.busy.get()) else { return };
        let on = s.is_active();
        me.begin();
        glib::spawn_future_local(async move {
            let error = change(on).await.err().filter(|e| !e.is_empty());
            me.finish(error.as_deref()).await;
        });
    });
    let weak = Rc::downgrade(&me);
    me.install.connect_clicked(move |_| {
        let Some(me) = weak.upgrade().filter(|m| !m.busy.get()) else { return };
        me.begin();
        glib::spawn_future_local(async move {
            let error = system::run(&["instalar", "firewall"]).await.err().filter(|e| !e.is_empty());
            me.finish(error.as_deref()).await;
        });
    });
    let weak = Rc::downgrade(&me);
    me.refresh.connect_clicked(move |_| weak.upgrade().iter().for_each(|m| m.read()));
    root.connect_map(move |_| me.read());
    root.upcast()
}

impl Page {
    fn begin(&self) {
        self.busy.set(true);
        self.switch.set_sensitive(false);
        self.install.set_sensitive(false);
        self.refresh.set_sensitive(false);
        say(&self.line, tr("Consultando o estado…"));
    }

    fn read(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        self.begin();
        let me = self.clone();
        glib::spawn_future_local(async move { me.finish(None).await });
    }

    async fn finish(&self, error: Option<&str>) {
        let current = state().await;
        self.quiet.set(true);
        self.switch.set_active(matches!(current, State::On | State::OnExternal));
        self.switch.set_visible(matches!(current, State::Off | State::On | State::OnExternal));
        self.switch.set_sensitive(true);
        self.install.set_visible(current == State::Missing);
        self.install.set_sensitive(true);
        self.refresh.set_sensitive(true);
        self.quiet.set(false);
        self.busy.set(false);
        let detail = match error {
            Some(e) => format!("{e} {}", current.detail()),
            None => current.detail().into(),
        };
        say(&self.line, &detail);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_only_confirmed_firewall_states() {
        assert_eq!(State::from_output("on\n"), State::On);
        assert_eq!(State::from_output("off"), State::Off);
        assert_eq!(State::from_output("on_external"), State::OnExternal);
        assert_eq!(State::from_output("external"), State::External);
        assert_eq!(State::from_output(""), State::Error);
        assert_eq!(State::from_output("on after something"), State::Error);
    }
}
