//! Botão de atalhos, do outro lado da ilha: uma lista com os que a pessoa marcou ou, em fila, um ícone para cada um.
//!
//! Nada aqui fica rodando. Com ele desligado, a janela nem chega a existir na tela.

use crate::config::{self, Config, Quick};
use crate::i18n::tr;
use crate::keys::{self, NONE, Own, Run};
use crate::opening::Opening;
use crate::ui::{self, Popup, px};
use crate::{apps, settings_page};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

/// Medidas dentro da barra, iguais às da ilha: cada botão e a folga das pontas.
const PART: i32 = 44;
const ENDS: i32 = 20;
/// O máximo de ícones em fila. O resto vai para a lista.
const MOST: usize = 8;

pub struct QuickKeys {
    app: gtk::Application,
    config: Config,
    pub window: gtk::ApplicationWindow,
    pub shell: gtk::Box,
    pub pill: gtk::Box,
    /// O botão que abre a lista. Em fila, só existe quando ela não coube toda.
    opener: gtk::ToggleButton,
    popup: OnceCell<Popup>,
    /// O que está na barra agora.
    shown: RefCell<Vec<Own>>,
    /// Quantos cabem em fila.
    fits: Cell<usize>,
}

/// O que um atalho mostra: o nome, e a imagem do aplicativo ou o ícone do comando.
pub fn title(own: &Own) -> String {
    match &own.run {
        Run::App(id) => apps::find(id).map_or_else(|| id.clone(), |a| a.display_name().into()),
        Run::Command(c) => own.name.clone().unwrap_or_else(|| c.clone()),
    }
}

/// `icon` faz o ícone de um comando; o de um aplicativo é a imagem dele.
pub fn image(own: &Own, size: i32, icon: impl Fn(&str) -> gtk::Widget) -> gtk::Widget {
    match &own.run {
        Run::App(id) => ui::app_image(apps::find(id).and_then(|a| a.icon()).as_ref(), size).upcast(),
        Run::Command(_) => icon(own.icon()),
    }
}

pub fn run(own: &Own) {
    match &own.run {
        Run::App(id) => {
            if let Some(a) = apps::find(id) {
                apps::launch(&a);
            }
        }
        Run::Command(c) => {
            // O mesmo que o atalho do teclado faz. Para quem abre, um "%" sozinho seria um código.
            let line = format!("sh -c {}", glib::shell_quote(c).to_string_lossy()).replace('%', "%%");
            match gio::AppInfo::create_from_commandline(line, Some(&title(own)), gio::AppInfoCreateFlags::NONE) {
                Ok(a) => apps::launch(&a),
                Err(e) => eprintln!("wind-shell: não consegui rodar o atalho: {e}"),
            }
        }
    }
}

impl QuickKeys {
    pub fn new(app: &gtk::Application, config: Config) -> Rc<Self> {
        let window = ui::bar(app, "wind-atalhos");
        let shell = gtk::Box::builder().build();
        window.set_child(Some(&Opening::new(&shell)));
        // Sem dica ao passar o mouse: ela cobriria a lista que abre logo acima.
        let opener = gtk::ToggleButton::builder().css_classes(["island-part"]).build();
        opener.set_halign(gtk::Align::Center);
        opener.set_valign(gtk::Align::Center);
        opener.update_property(&[gtk::accessible::Property::Label(tr("Atalhos"))]);
        let me = Rc::new(QuickKeys {
            app: app.clone(),
            config,
            window,
            shell,
            pill: gtk::Box::builder().build(),
            opener,
            popup: OnceCell::new(),
            shown: RefCell::default(),
            fits: Cell::new(MOST),
        });
        let weak = Rc::downgrade(&me);
        me.opener.connect_clicked(move |b| {
            b.set_active(false);
            if let Some(me) = weak.upgrade() {
                me.toggle();
            }
        });
        me.on_right(&me.opener, None);
        me
    }

    pub fn on(&self) -> bool {
        self.config.get().quick != Quick::Off
    }

    /// Os marcados que ainda abrem alguma coisa.
    fn marked(&self) -> Vec<Own> {
        let there = |o: &&Own| o.quick && !matches!(&o.run, Run::App(id) if apps::find(id).is_none());
        self.config.get().keys.own.iter().filter(there).cloned().collect()
    }

    /// Os marcados mudaram desde a última vez?
    pub fn stale(&self) -> bool {
        *self.shown.borrow() != self.marked()
    }

    /// Refaz a peça. `long` é o comprimento que ela pode ter, sem a sombra.
    pub fn lay(&self, long: i32) {
        self.fits.set((((long - ui::bar_px(ENDS)) / ui::bar_px(PART)).max(2) as usize).min(MOST));
        self.pill.set_orientation(ui::axis());
        ui::clear(&self.pill);
        if let Some(p) = self.popup.get() {
            p.close();
        }
        let all = self.marked();
        let row = self.config.get().quick == Quick::Row && !all.is_empty();
        let whole = all.len() <= self.fits.get();
        if row {
            let first = if whole { all.len() } else { self.fits.get() - 1 };
            all.iter().take(first).for_each(|o| self.pill.append(&self.part(o)));
        }
        if !row || !whole {
            self.opener.set_child(Some(&ui::bar_icon(if row { "more" } else { "star" }, 22)));
            self.pill.append(&self.opener);
        }
        self.pill.set_visible(self.on());
        if !row && !ui::look().full {
            // Um botão sozinho fica em um círculo.
            self.pill.add_css_class("alone");
        } else {
            self.pill.remove_css_class("alone");
        }
        self.shown.replace(all);
    }

    fn part(&self, own: &Own) -> gtk::Button {
        let name = title(own);
        let image = image(own, ui::bar_px(26), |i| ui::bar_icon(i, 22).upcast());
        let b = gtk::Button::builder().child(&image).css_classes(["island-part"]).tooltip_text(&name).build();
        b.set_halign(gtk::Align::Center);
        b.set_valign(gtk::Align::Center);
        b.update_property(&[gtk::accessible::Property::Label(&name)]);
        let o = own.clone();
        b.connect_clicked(move |_| run(&o));
        self.on_right(&b, Some(own));
        b
    }

    fn on_right(&self, b: &impl IsA<gtk::Widget>, own: Option<&Own>) {
        let (weak, own) = (b.upcast_ref::<gtk::Widget>().downgrade(), own.map(|o| o.group.clone()));
        let open = Rc::new(move || {
            let Some(b) = weak.upgrade() else { return };
            let mut all: Vec<ui::Entry> = Vec::new();
            if let Some(group) = own.clone() {
                all.push((
                    tr("Tirar do botão").into(),
                    Box::new(move || {
                        config::save(&group, "no_botao", "false");
                        crate::tell("recarregar");
                    }),
                ));
            }
            all.push((tr("Configurar atalhos").into(), Box::new(|| settings_page("atalhos"))));
            let pop = ui::filled(all);
            pop.set_position(ui::away());
            ui::offset_away(&pop, px(20));
            // Perto do canto da tela, o menu começa junto com o botão em vez de ficar no meio dele.
            if ui::look().side.vertical() {
                pop.set_valign(gtk::Align::Start)
            } else {
                pop.set_halign(gtk::Align::Start)
            }
            ui::show(&pop, &b);
        });
        let f = open.clone();
        ui::on_right_click(b, move || f());
        ui::on_menu_key(b, move || open());
    }

    /// Abre ou fecha a lista. Sem o botão ligado, o atalho do teclado não faz nada.
    pub fn toggle(&self) {
        if !self.on() {
            return;
        }
        let popup = self.popup.get_or_init(|| {
            let p = Popup::new(&self.app, "wind-atalhos-lista", ui::Spot::Quick);
            p.panel.add_css_class("quick-list");
            p.panel.set_size_request(px(300), -1);
            let b = self.opener.clone();
            p.on_change(move |open| b.set_active(open));
            p
        });
        if popup.is_open() {
            return popup.close();
        }
        let first = self.fill(popup);
        self.align(popup);
        popup.open();
        first.grab_focus();
    }

    /// Monta a lista e devolve o primeiro botão dela.
    fn fill(&self, popup: &Popup) -> gtk::Button {
        ui::clear(&popup.panel);
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let all = self.marked();
        let mut first = None;
        for own in &all {
            let line = gtk::Box::builder().spacing(px(14)).build();
            line.append(&image(own, px(24), |i| {
                let i = crate::icon::Icon::new(i, px(22));
                i.set_margin_start(px(1));
                i.set_margin_end(px(1));
                i.upcast()
            }));
            let name = ui::label(&title(own), "quick-name");
            name.set_hexpand(true);
            // A janela alarga até um nome comum caber; um comprido demais é cortado.
            name.set_max_width_chars(32);
            line.append(&name);
            if own.keys != NONE {
                line.append(&ui::label(&keys::label(&own.keys), "quick-keys"));
            }
            let b = gtk::Button::builder().child(&line).css_classes(["quick-row"]).build();
            let (p, o) = (popup.clone(), own.clone());
            b.connect_clicked(move |_| {
                p.close();
                run(&o);
            });
            list.append(&b);
            first.get_or_insert(b);
        }
        let first = first.unwrap_or_else(|| {
            let text = ui::note(tr("Marque com a estrela os atalhos que devem aparecer aqui."));
            text.set_css_classes(&["quick-note"]);
            list.append(&text);
            let b = gtk::Button::builder().label(tr("Escolher atalhos")).css_classes(["pill-button"]).build();
            let p = popup.clone();
            b.connect_clicked(move |_| {
                p.close();
                settings_page("atalhos");
            });
            list.append(&b);
            b
        });
        let scroll = gtk::ScrolledWindow::builder()
            .overlay_scrolling(false)
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .propagate_natural_width(true)
            .max_content_height(px(46 * 11))
            .build();
        popup.panel.append(&scroll);
        first
    }

    /// Na barra inteira a lista abre no meio do botão, sem passar da borda da tela.
    fn align(&self, popup: &Popup) {
        if !ui::look().full {
            return popup.shift(0);
        }
        let axis = ui::axis();
        let vertical = axis == gtk::Orientation::Vertical;
        let from: gtk::Widget = if self.opener.is_mapped() { self.opener.clone().upcast() } else { self.pill.clone().upcast() };
        let Some((root, at)) = from.root().and_then(|r| from.compute_bounds(&r).map(|b| (r, b))) else { return };
        let center = at.center();
        let (end, center) = if vertical { (root.height(), center.y()) } else { (root.width(), center.x()) };
        // A moldura da sombra, de 12 px, já afasta o painel da borda.
        popup.shift(end - center as i32 - popup.panel.measure(axis, -1).1 / 2 - px(12));
    }
}
