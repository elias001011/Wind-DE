//! Saúde física dos discos, consultada só quando a página de armazenamento abre.
use super::{Card, head, page, row};
use crate::i18n::tr;
use crate::{system, ui};
use gtk::prelude::*;
use gtk::{gio, glib};
use serde::Deserialize;
use std::cell::Cell;
use std::process::{Command, Stdio};
use std::rc::Rc;

#[derive(Deserialize, Debug)]
struct Health {
    status: String,
    disks: Vec<Disk>,
}

#[derive(Deserialize, Debug)]
struct Disk {
    name: String,
    model: String,
    state: String,
    temperature: Option<i32>,
    wear: Option<u32>,
}

impl Disk {
    fn detail(&self) -> String {
        let state = match self.state.as_str() {
            "healthy" => tr("Sem sinais de falha"),
            "warning" => tr("Atenção: o disco relatou problemas"),
            "partial" => tr("Sem falha prevista, mas parte dos dados não está disponível"),
            "sleeping" => tr("Em repouso; não foi acordado"),
            "unsupported" => tr("Este disco não oferece dados SMART ativos"),
            _ => tr("Não consegui ler a saúde deste disco"),
        };
        let mut parts = vec![state.to_string()];
        if let Some(c) = self.temperature {
            parts.push(tf!("{} °C", c));
        }
        if let Some(p) = self.wear {
            parts.push(tf!("{}% da vida útil estimada consumida", p));
        }
        parts.join(" · ")
    }
}

async fn query() -> Option<Health> {
    gio::spawn_blocking(|| {
        let out = Command::new("/usr/bin/pkexec")
            .args(["--disable-internal-agent", "/usr/lib/wind/wind-saude"])
            .stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        out.status.success().then(|| serde_json::from_slice(&out.stdout).ok()).flatten()
    }).await.ok().flatten()
}

struct Page {
    content: gtk::Box,
    busy: Cell<bool>,
    opened: Cell<bool>,
}

pub fn build() -> gtk::Box {
    let root = page();
    let content = page();
    root.append(&content);
    let me = Rc::new(Page { content, busy: Cell::new(false), opened: Cell::new(false) });
    let m = me.clone();
    root.connect_map(move |_| {
        m.opened.set(true);
        m.read(None);
    });
    root.connect_unmap(move |_| me.opened.set(false));
    root
}

impl Page {
    fn read(self: &Rc<Self>, error: Option<String>) {
        if self.busy.replace(true) {
            return;
        }
        self.show(None, error.as_deref(), true);
        let me = self.clone();
        glib::spawn_future_local(async move {
            let health = query().await;
            me.busy.set(false);
            if me.opened.get() {
                me.show(health.as_ref(), error.as_deref(), false);
            }
        });
    }

    fn show(self: &Rc<Self>, health: Option<&Health>, error: Option<&str>, pending: bool) {
        ui::clear(&self.content);
        if health.is_some_and(|h| h.status == "none") {
            return;
        }
        let title = head(tr("Saúde dos discos"));
        title.set_margin_top(ui::px(14));
        self.content.append(&title);
        let card = Card::new();
        let note = |s: &str| row(Some("disk"), tr("SMART"), s, None);
        if pending {
            card.add(&note(tr("Consultando…")));
        } else {
            match health.map(|h| h.status.as_str()) {
                Some("missing") => {
                    let b = gtk::Button::builder().label(tr("Instalar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
                    card.add(&row(Some("disk"), tr("SMART"), tr("Instale a ferramenta de saúde dos discos. Nenhum monitor fica aberto."), Some(b.upcast_ref())));
                    let weak = Rc::downgrade(self);
                    b.connect_clicked(move |b| {
                        let Some(me) = weak.upgrade().filter(|m| !m.busy.replace(true)) else { return };
                        b.set_sensitive(false);
                        glib::spawn_future_local(async move {
                            let error = system::run(&["instalar", "saude"]).await.err().filter(|e| !e.is_empty());
                            me.busy.set(false);
                            if me.opened.get() {
                                me.read(error);
                            }
                        });
                    });
                }
                Some("ok" | "limited") => {
                    let h = health.unwrap();
                    for d in &h.disks {
                        card.add(&row(Some("disk"), &format!("{} ({})", d.model, d.name), &d.detail(), None));
                    }
                    if h.disks.is_empty() {
                        card.add(&note(tr("Nenhum disco físico com informações de saúde foi encontrado.")));
                    }
                    if h.status == "limited" {
                        card.add(&note(tr("Mostrando os primeiros 16 discos.")));
                    }
                }
                Some("busy") => card.add(&note(tr("Outra consulta aos discos está em andamento."))),
                _ => card.add(&note(tr("Não consegui consultar a saúde dos discos."))),
            }
            let refresh = gtk::Button::builder().label(tr("Consultar novamente")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
            let weak = Rc::downgrade(self);
            refresh.connect_clicked(move |_| weak.upgrade().iter().for_each(|me| me.read(None)));
            card.add(&row(Some("restart"), tr("Leitura sob demanda"), tr("Nenhum teste ou monitor em segundo plano é iniciado."), Some(refresh.upcast_ref())));
        }
        self.content.append(&card.0);
        if health.is_some_and(|h| h.disks.iter().any(|d| d.state == "warning")) {
            self.content.append(&ui::note(tr("Guarde uma cópia dos seus arquivos importantes e confira o disco. O SMART não garante que um disco saudável nunca falhe.")));
        }
        if let Some(e) = error {
            self.content.append(&ui::note(e));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_partial_data_is_not_healthy() {
        let json = r#"{"status":"ok","disks":[{"name":"sda","model":"disk","state":"unavailable","temperature":null,"wear":null}]}"#;
        let h: Health = serde_json::from_str(json).unwrap();
        assert_eq!(h.disks[0].state, "unavailable");
        assert!(h.disks[0].temperature.is_none());
    }
}
