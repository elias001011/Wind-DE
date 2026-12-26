//! Janela com as peças da biblioteca, para conferir o visual: `cargo run -p wind-ui --example pecas`.

use gtk::prelude::*;
use wind_ui::dialog::ask;
use wind_ui::pieces::{self, Card};
use wind_ui::{style::px, window};

fn main() {
    wind_ui::start("");
    let app = gtk::Application::builder().application_id("io.github.elias001011.wind.pecas").build();
    wind_ui::follow(&app);
    app.connect_activate(|app| {
        let content = pieces::page();
        content.append(&pieces::head("Um grupo"));
        let card = Card::new();
        card.add(&pieces::switch("Uma chave", "Liga e desliga alguma coisa.", true, |on| println!("chave: {on}")));
        let options = || vec![("Primeira".to_string(), true), ("Segunda".to_string(), false)];
        card.add(&pieces::choice(Some("monitor"), "Uma escolha", "Primeira", options, |i| println!("escolha: {i}")));
        card.add(&pieces::range("sun", "Uma barra", 50, 0..=100, 5, |v| format!("{v}%"), |v| println!("barra: {v}")));
        content.append(&card.0);
        content.append(&pieces::note("Uma explicação embaixo do bloco."));
        let button = gtk::Button::builder().label("Perguntar").css_classes(["set-link"]).halign(gtk::Align::Start).build();
        button.connect_clicked(|_| {
            gtk::glib::spawn_future_local(async {
                let lines = ["Um texto que explica.".to_string()];
                println!("resposta: {}", ask("pecas", "info", "Quer continuar?", &lines, &[], "Continuar").await);
            });
        });
        content.append(&button);
        let w = window::new(app, "Peças", (px(720), px(420)));
        w.set_child(Some(&window::page(&w, "Peças", &content)));
        w.present();
    });
    app.run();
}
