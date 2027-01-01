//! Janela da Wind, com barra de título própria e o conteúdo separado dela.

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
    // A barra é instalada por Titlebar; mantém a compatibilidade com os programas
    // que ainda desenham a própria moldura.
    window.set_titlebar(Some(&gtk::Box::builder().visible(false).build()));
    resize(&window, size);
    window
}

/// O tamanho inclui a margem da sombra: 40 px em cada sentido.
pub fn resize(window: &gtk::ApplicationWindow, (width, height): (i32, i32)) {
    let (w, h) = screen().unwrap_or((1920, 1080));
    window.set_default_size((width + 40).min(w), (height + 40).min(h - 90));
}

/// Título na moldura e o conteúdo embaixo, na mesma coluna das Configurações.
pub fn page(window: &gtk::ApplicationWindow, title: &str, content: &impl IsA<gtk::Widget>) -> gtk::Overlay {
    window.set_title(Some(title));
    // Sem um título dentro da página, o espaço do alto vem daqui.
    content.add_css_class("set-alone");
    let scroll = scroll(content);
    scroll.set_vexpand(true);
    with_buttons(window, &scroll)
}

/// Faixa do título, que também arrasta a janela.
pub fn handle(title: &gtk::Label) -> gtk::WindowHandle {
    gtk::WindowHandle::builder().child(&Clamp::new(title, px(COLUMN))).build()
}

/// Conteúdo que rola, no meio da janela.
pub fn scroll(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    content.add_css_class("set-page");
    content.set_valign(gtk::Align::Start);
    gtk::ScrolledWindow::builder()
        .overlay_scrolling(false)
        .child(&Clamp::new(content, px(COLUMN)))
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build()
}

/// Instala a barra de título, sem cobrir o conteúdo. O retorno conserva o tipo
/// que os programas que usam esta função já esperam.
pub fn with_buttons(window: &gtk::ApplicationWindow, child: &impl IsA<gtk::Widget>) -> gtk::Overlay {
    let titlebar = Titlebar::new(window, Controls::All);
    titlebar.follow();
    gtk::Overlay::builder().child(child).build()
}

/// Controles disponíveis em cada tipo de janela, como no instalador.
#[derive(Clone, Copy)]
pub enum Controls {
    All,
    Fixed,
    Close,
}

/// Uma faixa de 38 px, que permite arrastar a janela sem atrapalhar a página.
pub struct Titlebar {
    root: gtk::CenterBox,
    buttons: Buttons,
}

impl Titlebar {
    pub fn new(window: &gtk::ApplicationWindow, controls: Controls) -> Self {
        let title = label(window.title().as_deref().unwrap_or_default(), "wind-titlebar-text");
        title.set_xalign(0.5);
        title.set_hexpand(true);
        title.set_valign(gtk::Align::Center);
        let text = title.clone();
        window.connect_title_notify(move |w| text.set_label(w.title().as_deref().unwrap_or_default()));

        let root = gtk::CenterBox::builder().center_widget(&title).build();
        let handle = gtk::WindowHandle::builder().css_classes(["wind-titlebar"]).child(&root).build();
        let buttons = Buttons::with_controls(window, controls);
        buttons.0.set_valign(gtk::Align::Center);
        window.set_titlebar(Some(&handle));
        crate::pieces::skip_still_areas(window);
        let bar = Self { root, buttons };
        bar.place(crate::config::left_buttons());
        bar
    }

    pub fn place(&self, left: bool) {
        self.buttons.place(left);
        // Retira antes de mover, pois um widget tem um só pai.
        if self.root.start_widget().is_some() == left && self.root.end_widget().is_some() != left {
            return;
        }
        self.root.set_start_widget(gtk::Widget::NONE);
        self.root.set_end_widget(gtk::Widget::NONE);
        if left {
            self.root.set_start_widget(Some(&self.buttons.0));
        } else {
            self.root.set_end_widget(Some(&self.buttons.0));
        }
    }

    /// Para os programas que acompanham as preferências com wind_ui::follow.
    pub fn follow(&self) {
        let (root, buttons) = (self.root.downgrade(), self.buttons.0.downgrade());
        crate::on_change(move || {
            if let (Some(root), Some(buttons)) = (root.upgrade(), buttons.upgrade()) {
                Self { root, buttons: Buttons(buttons) }.place(crate::config::left_buttons());
            }
        });
    }
}

/// Minimizar, maximizar e fechar.
pub struct Buttons(pub gtk::Box);

impl Buttons {
    pub fn new(w: &gtk::ApplicationWindow) -> Self {
        Self::with_controls(w, Controls::All)
    }

    fn with_controls(w: &gtk::ApplicationWindow, controls: Controls) -> Self {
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
        if !matches!(controls, Controls::Close) {
            add("minus", tr("Minimizar"), |w| w.minimize());
        }
        if matches!(controls, Controls::All) {
            add("square", tr("Maximizar"), |w| if w.is_maximized() { w.unmaximize() } else { w.maximize() });
        }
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
            (false, Some(b)) => {
                if let Some(last) = self.0.last_child().filter(|last| last != &b) {
                    self.0.reorder_child_after(&b, Some(&last));
                }
            }
            _ => {}
        }
    }
}
