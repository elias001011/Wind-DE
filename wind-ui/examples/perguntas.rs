//! Mostra as janelas de pergunta com textos curtos e compridos, para conferir margens e alinhamentos sem mexer em nada.
//! `cargo run -p wind-ui --example perguntas -- caixas` (ou lista, texto, recado, escolha)

use gtk::prelude::*;
use wind_ui::dialog::{Dialog, list, option};
use wind_ui::{config, pieces, style};

fn main() {
    let kind = std::env::args().nth(1).unwrap_or_default();
    if !style::prepare(&config::look(None)) {
        return;
    }
    let middle = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(style::px(14)).build();
    let mut lines = vec!["Seus arquivos não entram aqui.".to_string()];
    let paths = ["~/.config/aplicativo-de-nome-comprido, 1,2 MB", "~/.cache/aplicativo, 310 MB"].map(String::from);
    match kind.as_str() {
        "caixas" => {
            option(&middle, "Pacotes guardados, 730 MB", "Já foram instalados. O sistema baixa de novo se precisar.", true, &[]);
            option(&middle, "Nome curto", "Uma linha.", false, &[]);
            let long = "Uma explicação que passa de duas linhas, para ver se a caixa continua na altura do nome e se a margem da direita se mantém.";
            option(&middle, "Apagar também as configurações", long, true, &paths);
        }
        "escolha" => {
            let first = pieces::check("A tela inteira", "Tudo o que aparecer nela, até os avisos.", true);
            let other =
                pieces::check("Uma janela de título muito comprido, que não cabe em uma linha só da pergunta", "Só esta janela", false);
            other.set_group(Some(&first));
            middle.append(&first);
            middle.append(&other);
        }
        "lista" => middle.append(&list(&paths, 230)),
        "texto" => {
            lines = vec!["Um texto que passa de uma linha, para ver o ícone, o título e os botões com a janela sem nada no meio.".into()]
        }
        _ => middle.append(&gtk::Entry::builder().placeholder_text("Senha").css_classes(["ask-field"]).build()),
    }
    let some = middle.first_child().is_some().then_some(middle.upcast_ref());
    let d = Dialog::new("wind-exemplo", "clean", "Limpar o sistema?", &lines, some, "Limpar 733 MB");
    if kind == "recado" {
        d.note.set_label("Senha errada. Tente de novo.");
    }
    let main = gtk::glib::MainLoop::new(None, false);
    let m = main.clone();
    gtk::glib::spawn_future_local(async move {
        d.answer().await;
        m.quit();
    });
    main.run();
}
