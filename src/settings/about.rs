//! Página Sobre: versões e peças do computador. É tudo lido na hora, só para mostrar.

use super::{App, Card, head, page, row, say};
use crate::i18n::tr;
use crate::icon::Icon;
use crate::preferences::Portable;
use crate::ui::{self, px};
use crate::{apps, config, dialog, report};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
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
        parts.append(&head(tr("Preferências portáteis")));
        parts.append(&portable(&app));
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

/// A cópia é local e contém só o que serve em outro computador.
fn portable(app: &Rc<App>) -> gtk::Box {
    let card = Card::new();
    let export = action(tr("Exportar"));
    let import = action(tr("Importar"));
    card.add(&row(
        Some("upload"),
        tr("Exportar preferências"),
        tr("Dock, tema, atalhos e botões do painel em um arquivo para usar em outra Wind."),
        Some(export.upcast_ref()),
    ));
    let commands = gtk::Switch::builder().valign(gtk::Align::Center).build();
    let title = tr("Incluir atalhos de comando personalizados");
    commands.update_property(&[gtk::accessible::Property::Label(title)]);
    card.add(&row(Some("terminal"), title, "", Some(commands.upcast_ref())));
    card.add(&row(
        Some("download"),
        tr("Importar preferências"),
        tr("Traz essas escolhas de outro computador sem alterar contas, monitores, imagens ou serviços."),
        Some(import.upcast_ref()),
    ));
    let note = super::pieces::wrapped("", "set-note");
    note.set_visible(false);
    note.set_margin_bottom(px(12));
    card.add(&note);
    let line = super::pieces::wrapped(
        tr("Não inclua comandos com senhas, chaves ou dados pessoais. Só importe os de confiança. O arquivo fica com você."),
        "set-note",
    );
    line.set_margin_bottom(px(12));
    card.add(&line);

    let show = |note: &gtk::Label, message: &str| {
        note.set_label(message);
        note.set_visible(!message.is_empty());
    };
    let (a, e, i, n, commands) = (app.clone(), export.clone(), import.clone(), note.clone(), commands.clone());
    export.connect_clicked(move |_| {
        let (a, e, i, n, commands) = (a.clone(), e.clone(), i.clone(), n.clone(), commands.is_active());
        e.set_sensitive(false);
        i.set_sensitive(false);
        glib::spawn_future_local(async move {
            let picker = gtk::FileDialog::builder()
                .title(tr("Exportar preferências"))
                .initial_name("wind-preferencias.json")
                .accept_label(tr("Exportar"))
                .modal(true)
                .build();
            if let Some(path) = picker.save_future(Some(&a.window)).await.ok().and_then(|f| f.path()) {
                let pins = a.config.get().pinned.clone();
                let result = gio::spawn_blocking(move || Portable::export(&path, commands, &pins)).await;
                match result {
                    Ok(Ok(())) => show(&n, tr("Preferências exportadas.")),
                    Ok(Err(error)) => show(&n, &error),
                    Err(_) => show(&n, tr("Não consegui salvar o arquivo.")),
                }
            }
            e.set_sensitive(true);
            i.set_sensitive(true);
        });
    });

    let (a, e, i, n) = (app.clone(), export.clone(), import.clone(), note.clone());
    import.connect_clicked(move |_| {
        let (a, e, i, n) = (a.clone(), e.clone(), i.clone(), n.clone());
        e.set_sensitive(false);
        i.set_sensitive(false);
        glib::spawn_future_local(async move {
            let picker = gtk::FileDialog::builder().title(tr("Importar preferências")).accept_label(tr("Importar")).modal(true).build();
            if let Some(path) = picker.open_future(Some(&a.window)).await.ok().and_then(|f| f.path()) {
                match gio::spawn_blocking(move || Portable::load(&path)).await {
                    Ok(Ok(copy)) => {
                        let all = copy.commands();
                        let mut lines = vec![tr("Substitui apenas as preferências portáteis. Dá para desfazer nesta abertura das Configurações.").into()];
                        if !all.is_empty() {
                            lines.push(tr("Este arquivo traz comandos que podem rodar quando você usar os atalhos. Importe apenas de uma fonte confiável.").into());
                        }
                        if crate::session::own_labwc().is_some() {
                            lines.push(tr("Seu rc.xml personalizado continua tendo prioridade sobre os atalhos da Wind.").into());
                        }
                        if dialog::ask("wind-preferencias", "download", tr("Importar estas preferências?"), &lines, &all, tr("Importar")).await {
                            match copy.import(&config::path()) {
                                Ok(changes) => {
                                    a.record_import(changes);
                                    show(&n, tr("Preferências importadas."));
                                }
                                Err(error) => show(&n, &error),
                            }
                        }
                    }
                    Ok(Err(error)) => show(&n, &error),
                    Err(_) => show(&n, tr("O arquivo de preferências é inválido ou contém uma opção não suportada.")),
                }
            }
            e.set_sensitive(true);
            i.set_sensitive(true);
        });
    });
    card.0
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
                (tr("Vídeo"), Some(crate::gpu::all().into_iter().map(|c| c.name).collect::<Vec<_>>().join("\n"))),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn campos_e_modelo() {
        assert_eq!(field("NAME=\"Debian\"\nPRETTY_NAME=\"Debian forky\"", "PRETTY_NAME", '=').unwrap(), "Debian forky");
        assert_eq!(model("ASUSTeK COMPUTER INC.\n", "M570DD\n"), "ASUSTeK COMPUTER INC. M570DD");
        assert_eq!(model("To Be Filled By O.E.M.", "To Be Filled By O.E.M."), "");
        assert_eq!(model("Gigabyte Technology Co., Ltd.", "B550M AORUS ELITE"), "Gigabyte Technology Co., Ltd. B550M AORUS ELITE");
    }
}
