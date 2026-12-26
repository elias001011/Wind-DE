//! Página Sobre: versões e peças do computador. É tudo lido na hora, só para mostrar.

use super::{App, Card, head, page, row, say};
use crate::i18n::tr;
use crate::icon::Icon;
use crate::ui::{self, px};
use crate::{apps, config, dialog, report};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

pub fn build(app: &Rc<App>) -> gtk::Widget {
    let root = page();
    let brand = gtk::Box::builder().spacing(px(18)).css_classes(["set-brand"]).build();
    let mark = gtk::Box::builder().css_classes(["set-mark"]).valign(gtk::Align::Center).build();
    let wind = Icon::new("wind", px(42));
    wind.set_hexpand(true);
    mark.append(&wind);
    mark.set_hexpand(false);
    brand.append(&mark);
    let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
    texts.append(&ui::label("Wind", "set-big"));
    texts.append(&ui::label(&tf!("Versão {}", env!("CARGO_PKG_VERSION")), "set-detail"));
    brand.append(&texts);
    let copy = gtk::Button::builder().label(tr("Copiar")).css_classes(["pill-button"]).valign(gtk::Align::Center).sensitive(false).build();
    copy.set_tooltip_text(Some(tr("Copia esta lista, para mandar a alguém que esteja ajudando")));
    brand.append(&copy);
    root.append(&brand);

    let parts = page();
    root.append(&parts);
    let app = app.clone();
    glib::spawn_future_local(async move {
        let Ok(facts) = gio::spawn_blocking(facts).await else { return };
        let mut text = format!("Wind {}\n", env!("CARGO_PKG_VERSION"));
        for (title, list) in facts {
            parts.append(&head(title));
            let card = Card::new();
            for (name, value) in list {
                let v = gtk::Label::builder().label(&value).css_classes(["set-fact"]).selectable(true).xalign(1.0).wrap(true).build();
                // Com quebra de linha, o texto encolheria até a maior palavra.
                v.set_width_chars(value.chars().count().min(38) as i32);
                v.set_focusable(false);
                card.add(&row(None, name, "", Some(v.upcast_ref())));
                text += &format!("{name}: {value}\n");
            }
            parts.append(&card.0);
        }
        copy.set_sensitive(true);
        parts.append(&head(tr("Software livre")));
        let card = Card::new();
        let code = action(tr("Abrir"));
        code.connect_clicked(|_| crate::apps::open_uri(env!("CARGO_PKG_REPOSITORY")));
        card.add(&row(
            Some("globe"),
            tr("Código da Wind"),
            tr("Licença GNU GPL, versão 3. Sem nenhuma garantia."),
            Some(code.upcast_ref()),
        ));
        parts.append(&card.0);
        // No Wind OS dá para ver de novo as boas-vindas, com o que traz os arquivos de outro sistema.
        if let Some(tour) = crate::apps::find("windos-boas-vindas.desktop") {
            parts.append(&head(tr("Começo")));
            let card = Card::new();
            let open = action(tr("Abrir"));
            open.connect_clicked(move |_| crate::apps::launch(&tour));
            let text = tr("O passo a passo do primeiro dia e trazer arquivos de outro sistema.");
            card.add(&row(Some("wind"), tr("Boas-vindas"), text, Some(open.upcast_ref())));
            parts.append(&card.0);
        }
        parts.append(&head(tr("Se algo der errado")));
        let card = Card::new();
        card.add(&help(text.clone()));
        card.add(&defaults(&app));
        parts.append(&card.0);
        copy.connect_clicked(move |b| {
            b.clipboard().set_text(&text);
            b.set_label(tr("Copiado"));
        });
    });
    root.upcast()
}

fn action(text: &str) -> gtk::Button {
    gtk::Button::builder().label(text).css_classes(["pill-button"]).valign(gtk::Align::Center).build()
}

/// Junta o que ajuda a entender um problema em um arquivo, que a pessoa manda se quiser.
fn help(facts: String) -> gtk::Box {
    let save = action(tr("Salvar"));
    let detail = tr("Junta versões, preferências e avisos da Wind em um arquivo. Nada é enviado: ele fica com você.");
    let line = row(Some("text"), tr("Relato de erro"), detail, Some(save.upcast_ref()));
    let l = line.downgrade();
    let saved: Rc<RefCell<Option<PathBuf>>> = Rc::default();
    save.connect_clicked(move |b| {
        if let Some(file) = &*saved.borrow() {
            return apps::open_uri(&gio::File::for_path(file).uri());
        }
        b.set_sensitive(false);
        let (b, l, facts, saved) = (b.clone(), l.clone(), facts.clone(), saved.clone());
        glib::spawn_future_local(async move {
            let done = gio::spawn_blocking(move || report::write(&facts)).await;
            b.set_sensitive(true);
            let Some(line) = l.upgrade() else { return };
            match done {
                Ok(Ok(file)) => {
                    let short = file.to_string_lossy().replace(&*glib::home_dir().to_string_lossy(), "~");
                    say(&line, &tf!("Salvo em {}. Leia antes de mandar para alguém.", short));
                    b.set_label(tr("Abrir"));
                    saved.replace(Some(file));
                }
                _ => say(&line, tr("Não consegui salvar o arquivo.")),
            }
        });
    });
    line
}

fn defaults(app: &Rc<App>) -> gtk::Box {
    let button = action(tr("Restaurar"));
    let detail = tr("Volta a aparência e o jeito de usar para como a Wind vem. Monitores, teclado e aplicativos fixados ficam.");
    let line = row(Some("history"), tr("Restaurar padrões"), detail, Some(button.upcast_ref()));
    let (l, a) = (line.downgrade(), app.clone());
    let done = Rc::new(Cell::new(false));
    button.connect_clicked(move |b| {
        let (b, l, a, done) = (b.clone(), l.clone(), a.clone(), done.clone());
        glib::spawn_future_local(async move {
            let result = if done.get() {
                config::undo_reset()
            } else {
                let lines = [tr("Aplicativos, arquivos e contas não mudam. Dá para desfazer logo depois.").to_string()];
                if !dialog::ask("wind-padroes", "history", tr("Restaurar os padrões da Wind?"), &lines, &[], tr("Restaurar")).await {
                    return;
                }
                config::reset()
            };
            let Some(line) = l.upgrade() else { return };
            if result.is_err() {
                return say(&line, tr("Não consegui gravar as preferências."));
            }
            done.set(!done.get());
            a.refresh();
            b.set_label(if done.get() { tr("Desfazer") } else { tr("Restaurar") });
            say(&line, if done.get() { tr("Tudo voltou ao padrão.") } else { tr("As suas preferências estão de volta.") });
        });
    });
    line
}

type Facts = Vec<(&'static str, Vec<(&'static str, String)>)>;

fn facts() -> Facts {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let known = |list: Vec<(&'static str, Option<String>)>| -> Vec<(&'static str, String)> {
        list.into_iter().filter_map(|(k, v)| Some((k, v.filter(|v| !v.is_empty())?))).collect()
    };
    let cpu = field(&read("/proc/cpuinfo"), "model name", ':');
    let memory = field(&read("/proc/meminfo"), "MemTotal", ':').and_then(|m| m.split_whitespace().next()?.parse::<f64>().ok());
    vec![
        (
            tr("Sistema"),
            known(vec![
                (tr("Distribuição"), field(&read("/etc/os-release"), "PRETTY_NAME", '=')),
                ("Kernel", Some(read("/proc/sys/kernel/osrelease").trim().to_string())),
                ("Mesa", package("libgl1-mesa-dri")),
                (tr("Compositor"), package("labwc").map(|v| format!("labwc {v}"))),
            ]),
        ),
        (
            tr("Computador"),
            known(vec![
                (tr("Modelo"), Some(model(&read("/sys/class/dmi/id/sys_vendor"), &read("/sys/class/dmi/id/product_name")))),
                (tr("Processador"), cpu.map(|c| c.split_whitespace().collect::<Vec<_>>().join(" "))),
                // O núcleo reserva uma parte: 15,5 GB visíveis são 16 instalados.
                (tr("Memória"), memory.map(|kb| format!("{:.0} GB", (kb / 1024.0 / 1024.0).ceil()))),
                (tr("Vídeo"), Some(cards().join("\n"))),
            ]),
        ),
    ]
}

/// "chave: valor" ou `CHAVE="valor"`.
fn field(text: &str, key: &str, sep: char) -> Option<String> {
    let line = text.lines().find(|l| l.split(sep).next().is_some_and(|k| k.trim() == key))?;
    Some(line.split_once(sep)?.1.trim().trim_matches('"').to_string())
}

/// Placas-mãe avulsas trazem textos de fábrica no lugar do modelo.
fn model(vendor: &str, name: &str) -> String {
    let (vendor, name) = (vendor.trim(), name.trim());
    let filler = |s: &str| {
        s.is_empty() || ["To Be Filled", "System manufacturer", "System Product Name", "Default string"].iter().any(|f| s.starts_with(f))
    };
    match (filler(vendor), filler(name)) {
        (_, true) => String::new(),
        (true, _) => name.into(),
        _ if name.starts_with(vendor) => name.into(),
        _ => format!("{vendor} {name}"),
    }
}

fn package(name: &str) -> Option<String> {
    let out = Command::new("dpkg-query").args(["-W", "-f", "${Version}", name]).output().ok().filter(|o| o.status.success())?;
    // "1:26.3.2-1" vira "26.3.2".
    let v = String::from_utf8_lossy(&out.stdout).into_owned();
    let v = v.split_once(':').map_or(v.as_str(), |(_, v)| v);
    Some(v.split(['-', '+', '~']).next().unwrap_or(v).to_string())
}

fn cards() -> Vec<String> {
    let mut dirs: Vec<_> = std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten().map(|d| d.path()).collect();
    dirs.sort();
    let ids = ["/usr/share/misc/pci.ids", "/usr/share/hwdata/pci.ids"].iter().find_map(|p| std::fs::read(p).ok());
    let ids = ids.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let is_card =
        |p: &Path| p.file_name().is_some_and(|n| n.to_string_lossy().strip_prefix("card").is_some_and(|r| r.parse::<u8>().is_ok()));
    dirs.iter()
        .filter(|p| is_card(p))
        .filter_map(|p| {
            let id =
                |f: &str| std::fs::read_to_string(p.join("device").join(f)).ok().map(|s| s.trim().trim_start_matches("0x").to_string());
            let (vendor, device) = (id("vendor")?, id("device")?);
            Some(card(&ids, &vendor, &device).unwrap_or_else(|| format!("{vendor}:{device}")))
        })
        .collect()
}

/// Nome da placa na lista pública de aparelhos PCI.
fn card(ids: &str, vendor: &str, device: &str) -> Option<String> {
    let mut lines = ids.lines().skip_while(|l| !l.starts_with(vendor));
    let maker = lines.next()?.split_once("  ")?.1;
    let name =
        lines.take_while(|l| l.starts_with('\t') || l.starts_with('#')).find_map(|l| l.strip_prefix('\t')?.strip_prefix(device))?.trim();
    // O nome de venda fica entre colchetes: "Navi 33 [Radeon RX 7600/7600 XT]".
    let short = |s: &str| s.rsplit_once('[').and_then(|(_, r)| r.split(']').next()).unwrap_or(s).to_string();
    let maker = short(maker);
    Some(format!("{} {}", maker.split('/').next().unwrap_or(&maker), short(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nome_da_placa() {
        let ids = "# x\n1001  Outra\n\t7480  Errada\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t15d8  Picasso [Radeon Vega Mobile Series]\n\t\t1002 1  Sub\n\t7480  Navi 33 [Radeon RX 7600/7600 XT]\n10de  NVIDIA\n";
        assert_eq!(card(ids, "1002", "7480").unwrap(), "AMD Radeon RX 7600/7600 XT");
        assert_eq!(card(ids, "1002", "ffff"), None);
        assert_eq!(card("", "1002", "7480"), None);
    }

    #[test]
    fn campos_e_modelo() {
        assert_eq!(field("NAME=\"Debian\"\nPRETTY_NAME=\"Debian forky\"", "PRETTY_NAME", '=').unwrap(), "Debian forky");
        assert_eq!(model("ASUSTeK COMPUTER INC.\n", "M570DD\n"), "ASUSTeK COMPUTER INC. M570DD");
        assert_eq!(model("To Be Filled By O.E.M.", "To Be Filled By O.E.M."), "");
        assert_eq!(model("Gigabyte Technology Co., Ltd.", "B550M AORUS ELITE"), "Gigabyte Technology Co., Ltd. B550M AORUS ELITE");
    }
}
