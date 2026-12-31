//! Pergunta qual tela ou janela um aplicativo pode ver. Quem chama é o portal, em processo próprio, um por pedido:
//! as opções chegam na entrada, uma por linha, e a escolhida volta igual na saída. Sair sem escrever nada é recusar.

use crate::dialog::Dialog;
use crate::i18n::tr;
use crate::ui::{self, px};
use crate::{bus, config};
use gtk::glib::{self, prelude::*};
use gtk::prelude::*;
use std::io::Read;
use std::rc::Rc;

pub const ASK: &str = "compartilhar";
/// O que o portal avisa à interface quando alguém começa a ver a tela e quando ninguém mais vê.
pub const ON: &str = "compartilhando";
pub const OFF: &str = "compartilhou";

#[derive(Debug, PartialEq)]
enum What {
    /// Descrição do monitor.
    Screen(String),
    /// Título da janela.
    Window(String),
}

/// "Monitor: DP-1 LG 27GL850" ou "Window: Título (identificador)". Junto vai a linha inteira, que é a resposta.
fn read(text: &str) -> Vec<(What, String)> {
    let one = |l: &str| {
        let what = if let Some(m) = l.strip_prefix("Monitor: ") {
            What::Screen(m.split_once(' ').map_or(m, |p| p.1).trim().into())
        } else {
            let w = l.strip_prefix("Window: ")?;
            What::Window(w.rsplit_once(" (").map_or(w, |p| p.0).trim().into())
        };
        Some((what, l.to_string()))
    };
    text.lines().filter_map(one).collect()
}

pub fn window() -> glib::ExitCode {
    let mut text = String::new();
    let _ = std::io::stdin().take(256 * 1024).read_to_string(&mut text);
    let all = read(&text);
    if all.is_empty() || !ui::prepare(&config::look(None)) || !gtk4_layer_shell::is_supported() {
        return glib::ExitCode::FAILURE;
    }
    let screens = all.iter().filter(|(w, _)| matches!(w, What::Screen(_))).count();
    let middle = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(14)).css_classes(["share-list"]).build();
    let mut marks: Vec<gtk::CheckButton> = Vec::new();
    let mut n = 0;
    for (what, _) in &all {
        let (title, detail) = match what {
            What::Screen(_) if screens == 1 => (tr("A tela inteira").to_string(), tr("Tudo o que aparecer nela, até os avisos.").into()),
            What::Screen(name) => {
                n += 1;
                (tf!("Tela {}", n), name.clone())
            }
            What::Window(title) if title.is_empty() => (tr("Janela sem nome").into(), String::new()),
            What::Window(title) => (crate::markup::cut(title, 120), tr("Só esta janela").into()),
        };
        let c = wind_ui::pieces::check(&title, &detail, false);
        c.set_group(marks.first());
        middle.append(&c);
        marks.push(c);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .overlay_scrolling(false)
        .child(&middle)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(px(300))
        .build();
    let lines = [tr("Um aplicativo pediu para ver. Escolha o que ele pode ver até parar de compartilhar.").to_string()];
    let d = Dialog::new("wind-compartilhar", "monitor", tr("Compartilhar a tela?"), &lines, Some(scroll.upcast_ref()), tr("Compartilhar"));
    // Nada vem marcado: um Enter que já estava a caminho não pode mostrar a tela a ninguém.
    d.yes.set_sensitive(false);
    for c in &marks {
        let yes = d.yes.clone();
        c.connect_toggled(move |_| yes.set_sensitive(true));
    }
    let main = glib::MainLoop::new(None, false);
    let m = main.clone();
    d.on_cancel(move || m.quit());
    let (m, marks) = (main.clone(), Rc::new(marks));
    d.yes.connect_clicked(move |_| {
        if let Some(i) = marks.iter().position(|c| c.is_active()) {
            println!("{}", all[i].1);
        }
        m.quit();
    });
    d.window.present();
    main.run();
    glib::ExitCode::SUCCESS
}

/// Encerra o portal que entrega a tela, e com ele tudo o que estava sendo mostrado. Ele volta sozinho no próximo pedido.
pub async fn stop() {
    let Some(c) = bus::session().await else { return };
    let name = ("org.freedesktop.impl.portal.desktop.wlr",).to_variant();
    let me = ("org.freedesktop.DBus", "/org/freedesktop/DBus");
    let pid = c
        .call_future(Some(me.0), me.1, me.0, "GetConnectionUnixProcessID", Some(&name), None, gtk::gio::DBusCallFlags::NO_AUTO_START, 2000)
        .await;
    if let Some((pid,)) = pid.ok().and_then(|v| v.get::<(u32,)>())
        && pid > 1
    {
        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
    }
    // Só apaga o aviso se o nome realmente deixou o barramento. Um
    // pedido de parar pode falhar, ou outro pedido pode abrir o portal.
    glib::timeout_future(std::time::Duration::from_millis(250)).await;
    if c.call_future(
        Some(me.0), me.1, me.0, "NameHasOwner", Some(&name), None,
        gtk::gio::DBusCallFlags::NO_AUTO_START, 2000,
    ).await.ok().and_then(|v| v.get::<(bool,)>()) == Some((false,)) {
        crate::tell(OFF);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_portal_offers() {
        let text = "Monitor: DP-1 LG 27GL850\nMonitor: eDP-1\nWindow: Relatório (final) (810a6a37)\nWindow:  (12)\nlixo\n";
        let all = read(text);
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].0, What::Screen("LG 27GL850".into()));
        assert_eq!(all[1].0, What::Screen("eDP-1".into()));
        assert_eq!(all[2], (What::Window("Relatório (final)".into()), "Window: Relatório (final) (810a6a37)".into()));
        assert_eq!(all[3].0, What::Window(String::new()));
    }
}
