//! Janela com a barra de título da Wind, em que os botões fazem parte do conteúdo.

use crate::clamp::Clamp;
use crate::i18n::tr;
use crate::pieces::{icon_button, label};
use crate::style::{px, screen};
use gtk::prelude::*;

/// Largura máxima do conteúdo. Em janelas largas, o que sobra fica dos dois lados.
pub const COLUMN: i32 = 600;

/// Janela vazia. `size` é o do conteúdo; em telas pequenas ela diminui para caber.
pub fn new(app: &gtk::Application, title: &str, size: (i32, i32)) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::builder().application(app).css_classes(["wind-popup", "wind-settings"]).build();
    window.set_title(Some(title));
    // Barra de título vazia: os botões da janela fazem parte do conteúdo.
    window.set_titlebar(Some(&gtk::Box::builder().visible(false).build()));
    resize(&window, size);
    window
}

/// O tamanho inclui a margem da sombra: 40 px em cada sentido.
pub fn resize(window: &gtk::ApplicationWindow, (width, height): (i32, i32)) {
    let (w, h) = screen().unwrap_or((1920, 1080));
    window.set_default_size((width + 40).min(w), (height + 40).min(h - 90));
}

/// Título no alto e o conteúdo embaixo, na mesma coluna das Configurações, com os botões da janela.
pub fn page(window: &gtk::ApplicationWindow, title: &str, content: &impl IsA<gtk::Widget>) -> gtk::Overlay {
    let main = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    main.append(&handle(&label(title, "set-title")));
    let scroll = scroll(content);
    scroll.set_vexpand(true);
    main.append(&scroll);
    with_buttons(window, &main)
}

/// Faixa do título, que também arrasta a janela.
pub fn handle(title: &gtk::Label) -> gtk::WindowHandle {
    gtk::WindowHandle::builder().child(&Clamp::new(title, px(COLUMN))).build()
}

/// Conteúdo que rola, no meio da janela.
pub fn scroll(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    content.add_css_class("set-page");
    content.set_valign(gtk::Align::Start);
    gtk::ScrolledWindow::builder().overlay_scrolling(false).child(&Clamp::new(content, px(COLUMN))).hscrollbar_policy(gtk::PolicyType::Never).build()
}

/// Põe os botões da janela por cima do conteúdo, do lado escolhido nas Configurações.
pub fn with_buttons(window: &gtk::ApplicationWindow, child: &impl IsA<gtk::Widget>) -> gtk::Overlay {
    let over = gtk::Overlay::builder().child(child).build();
    let buttons = Buttons::new(window);
    buttons.place(crate::config::left_buttons());
    over.add_overlay(&buttons.0);
    crate::on_change(move || buttons.place(crate::config::left_buttons()));
    over
}

/// Minimizar, maximizar e fechar.
pub struct Buttons(pub gtk::Box);

impl Buttons {
    pub fn new(w: &gtk::ApplicationWindow) -> Self {
        let b = gtk::Box::builder().css_classes(["set-buttons"]).valign(gtk::Align::Start).build();
        let add = |icon: &str, tip: &str, f: fn(&gtk::ApplicationWindow)| {
            let button = icon_button(icon, px(18), tip, "set-window");
            button.set_focus_on_click(false);
            let w = w.downgrade();
            button.connect_clicked(move |_| {
                if let Some(w) = w.upgrade() {
                    f(&w);
                }
            });
            b.append(&button);
        };
        add("minus", tr("Minimizar"), |w| w.minimize());
        add("square", tr("Maximizar"), |w| if w.is_maximized() { w.unmaximize() } else { w.maximize() });
        add("close", tr("Fechar"), |w| w.close());
        Buttons(b)
    }

    /// Os botões ficam do mesmo lado que os das outras janelas.
    pub fn place(&self, left: bool) {
        self.0.set_halign(if left { gtk::Align::Start } else { gtk::Align::End });
        // Fechar fica sempre na ponta.
        let first = self.0.first_child().filter(|b| b.tooltip_text().is_some_and(|t| t == tr("Fechar")));
        match (left, first) {
            (true, None) => self.0.last_child().iter().for_each(|b| self.0.reorder_child_after(b, gtk::Widget::NONE)),
            (false, Some(b)) => self.0.reorder_child_after(&b, self.0.last_child().as_ref()),
            _ => {}
        }
    }
}
