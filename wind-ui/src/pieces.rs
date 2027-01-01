//! Peças que servem a qualquer janela da Wind: textos, linhas, blocos, chaves, listas de escolha e menus.

use crate::i18n::{portuguese, tr};
use crate::icon::Icon;
use crate::style::px;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

thread_local! {
    /// Menus do botão direito abertos.
    static MENUS: Cell<u32> = const { Cell::new(0) };
    static MENU: RefCell<Option<glib::WeakRef<gtk::Popover>>> = const { RefCell::new(None) };
    static ON_MENUS: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

pub fn label(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder().label(text).css_classes([class]).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

/// Valor no fim de uma linha. Um curto aparece sempre inteiro, e a explicação ao lado é que cede o lugar; um comprido,
/// como o nome de uma caixa de som, ainda pode ser cortado.
fn set_value(l: &gtk::Label, value: &str) {
    let short = value.chars().count() <= 26;
    l.set_ellipsize(if short { gtk::pango::EllipsizeMode::None } else { gtk::pango::EllipsizeMode::End });
    l.set_label(value);
}

/// Passa adiante o foco que o Tab deixa em uma área de rolagem sem o que rolar: ali ele não aparece e não serve para nada.
pub fn skip_still_areas(window: &impl IsA<gtk::Window>) {
    window.connect_focus_widget_notify(|w| {
        let still = |w: &gtk::Window| {
            let area = GtkWindowExt::focus(w).and_downcast::<gtk::ScrolledWindow>()?;
            let a = area.vadjustment();
            (a.upper() <= a.page_size() + 1.0).then_some(area)
        };
        let w = w.upcast_ref::<gtk::Window>();
        if still(w).is_none() {
            return;
        }
        let keyboard = RootExt::display(w).default_seat().and_then(|s| s.keyboard());
        let back = keyboard.is_some_and(|k| k.modifier_state().contains(gdk::ModifierType::SHIFT_MASK));
        let w = w.downgrade();
        glib::idle_add_local_once(move || {
            let Some(w) = w.upgrade() else { return };
            if let Some(area) = still(&w) {
                let shown = w.gets_focus_visible();
                area.emit_move_focus(if back { gtk::DirectionType::TabBackward } else { gtk::DirectionType::TabForward });
                w.set_focus_visible(shown);
            }
        });
    });
}

/// Texto que quebra a linha em vez de alargar a janela.
pub fn wrapped(text: &str, class: &str) -> gtk::Label {
    let l = label(text, class);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    l.set_ellipsize(gtk::pango::EllipsizeMode::None);
    l.set_max_width_chars(1);
    l.set_hexpand(true);
    l
}

/// Frase de apoio abaixo de um bloco.
pub fn note(text: &str) -> gtk::Label {
    wrapped(text, "set-note")
}

/// "1,6 GB", como as lojas e os discos escrevem: 1 GB é um bilhão de bytes. Zero fica vazio.
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    let (v, unit) = match bytes {
        0 => return String::new(),
        ..1_000_000 => ((b / 1e3).max(1.0), "kB"),
        ..1_000_000_000 => (b / 1e6, "MB"),
        ..1_000_000_000_000 => (b / 1e9, "GB"),
        _ => (b / 1e12, "TB"),
    };
    // Uma casa só onde ela diz alguma coisa.
    let small = v < 10.0 && matches!(unit, "GB" | "TB");
    let n = if small { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {unit}", if portuguese() { n.replace('.', ",") } else { n })
}

pub fn icon_button(icon: &str, size: i32, tip: &str, class: &str) -> gtk::Button {
    let b = gtk::Button::builder().child(&Icon::new(icon, size)).tooltip_text(tip).css_classes([class]).valign(gtk::Align::Center).build();
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    b
}

pub fn app_image(icon: Option<&gio::Icon>, size: i32) -> gtk::Image {
    let img = gtk::Image::builder().pixel_size(size).build();
    set_app_icon(&img, icon);
    img
}

/// Aplicativo sem ícone, ou com um ícone que o tema não tem, recebe o ícone genérico.
pub fn set_app_icon(img: &gtk::Image, icon: Option<&gio::Icon>) {
    let theme = gtk::IconTheme::for_display(&img.display());
    match icon.filter(|i| !i.is::<gio::ThemedIcon>() || theme.has_gicon(*i)) {
        Some(i) => img.set_from_gicon(i),
        None => img.set_icon_name(Some("application-x-executable")),
    }
}

pub fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

/// Chama `f` com a tecla de menu ou Shift + F10 no item em foco.
pub fn on_menu_key(w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, mods| {
        if key == gdk::Key::Menu || (key == gdk::Key::F10 && mods.contains(gdk::ModifierType::SHIFT_MASK)) {
            f();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    w.add_controller(keys);
}

/// Partes de uma página, uma de cada vez, escolhidas no alto. Cada uma é montada quando aparece.
pub fn parts(all: Vec<(&'static str, Box<dyn Fn() -> gtk::Widget>)>) -> gtk::Box {
    parts_from(0, all)
}

/// O mesmo, já aberta na parte `at`.
pub fn parts_from(at: usize, all: Vec<(&'static str, Box<dyn Fn() -> gtk::Widget>)>) -> gtk::Box {
    let root = page();
    let bar = gtk::Box::builder().css_classes(["set-segments"]).homogeneous(true).margin_bottom(px(18)).build();
    let body = page();
    root.append(&bar);
    root.append(&body);
    let (mut first, mut open): (Option<gtk::ToggleButton>, Option<gtk::ToggleButton>) = (None, None);
    for (i, (name, build)) in all.into_iter().enumerate() {
        let b = gtk::ToggleButton::builder().label(name).css_classes(["set-segment"]).build();
        b.set_group(first.as_ref());
        let body = body.clone();
        b.connect_toggled(move |b| {
            if b.is_active() {
                clear(&body);
                body.append(&build());
            }
        });
        bar.append(&b);
        if i == at {
            open = Some(b.clone());
        }
        first.get_or_insert(b);
    }
    if let Some(b) = open {
        b.set_active(true);
    }
    root
}

/// Bloco do que pouca gente muda: fica recolhido até a pessoa abrir.
pub fn more(rows: Vec<gtk::Widget>) -> gtk::Box {
    let root = page();
    let text = gtk::Box::builder().spacing(px(7)).build();
    text.append(&gtk::Label::new(Some(tr("Mais opções"))));
    text.append(&Icon::new("up-down", px(16)));
    let b = gtk::ToggleButton::builder().child(&text).css_classes(["set-more"]).halign(gtk::Align::Start).build();
    let card = Card::new();
    rows.iter().for_each(|r| card.add(r));
    b.bind_property("active", &card.0, "visible").sync_create().build();
    root.append(&b);
    root.append(&card.0);
    root
}

/// Página vazia, com espaço para títulos e blocos.
pub fn page() -> gtk::Box {
    gtk::Box::builder().orientation(gtk::Orientation::Vertical).build()
}

pub fn head(text: &str) -> gtk::Label {
    label(text, "set-head")
}

/// Bloco de linhas, separadas por um traço fino.
#[derive(Clone)]
pub struct Card(pub gtk::Box);

impl Card {
    pub fn new() -> Self {
        Card(gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["set-card"]).build())
    }

    pub fn add(&self, w: &impl IsA<gtk::Widget>) {
        if self.0.first_child().is_some() {
            // O traço some junto com a linha dele.
            let line = gtk::Box::builder().css_classes(["set-line"]).build();
            w.bind_property("visible", &line, "visible").sync_create().build();
            self.0.append(&line);
        }
        self.0.append(w);
    }
}

/// Linha com ícone, texto, explicação e o que estiver à direita.
pub fn row(icon: Option<&str>, title: &str, detail: &str, end: Option<&gtk::Widget>) -> gtk::Box {
    row_with(icon.map(dim_icon).as_ref().map(|i| i.upcast_ref()), title, detail, end)
}

/// Ícone apagado, do tamanho dos que ficam no começo das linhas.
pub fn dim_icon(name: &str) -> Icon {
    let i = Icon::new(name, px(20));
    i.add_css_class("set-dim");
    i
}

/// Como `row`, com qualquer peça no começo: a imagem de um aplicativo, por exemplo.
pub fn row_with(start: Option<&gtk::Widget>, title: &str, detail: &str, end: Option<&gtk::Widget>) -> gtk::Box {
    let line = gtk::Box::builder().spacing(px(14)).css_classes(["set-row"]).build();
    if let Some(s) = start {
        line.append(s);
    }
    let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
    texts.add_css_class("set-texts");
    texts.append(&label(title, "set-text"));
    if !detail.is_empty() {
        let d = label(detail, "set-detail");
        d.set_wrap(true);
        d.set_max_width_chars(1);
        d.set_hexpand(true);
        d.set_lines(3);
        // Um espaço guarda o lugar para `say`, sem tirar o título do meio.
        d.set_visible(!detail.trim().is_empty());
        texts.append(&d);
    }
    line.append(&texts);
    if let Some(e) = end {
        line.append(e);
    }
    line
}

/// Linha que é um botão: leva a outro lugar ou faz alguma coisa.
pub fn action(line: &gtk::Box, name: &str, f: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().child(line).css_classes(["set-choice"]).build();
    b.update_property(&[gtk::accessible::Property::Label(name)]);
    b.connect_clicked(move |_| f());
    b
}

/// Linha com chave. Vale clicar em qualquer ponto dela.
pub fn switch(title: &str, detail: &str, on: bool, f: impl Fn(bool) + 'static) -> gtk::Box {
    switch_with(None, title, detail, on, f)
}

pub fn switch_with(icon: Option<&str>, title: &str, detail: &str, on: bool, f: impl Fn(bool) + 'static) -> gtk::Box {
    let s = gtk::Switch::builder().active(on).valign(gtk::Align::Center).build();
    s.update_property(&[gtk::accessible::Property::Label(title)]);
    s.connect_active_notify(move |s| f(s.is_active()));
    let line = row(icon, title, detail, Some(s.upcast_ref()));
    let click = gtk::GestureClick::new();
    let own = s.clone();
    click.connect_released(move |g, _, x, y| {
        // A chave cuida do próprio clique.
        let on_switch = g.widget().and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT)).is_some_and(|w| w == own || w.is_ancestor(&own));
        if !on_switch {
            own.set_active(!own.is_active());
        }
    });
    line.add_controller(click);
    line
}

/// Caixa de marcar com título e explicação, para as perguntas.
pub fn check(title: &str, detail: &str, on: bool) -> gtk::CheckButton {
    let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(2)).hexpand(true).build();
    // Um nome comprido quebra em duas linhas em vez de alargar a janela.
    let name = label(title, "set-text");
    name.set_wrap(true);
    name.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    name.set_lines(2);
    name.set_max_width_chars(1);
    name.set_hexpand(true);
    texts.append(&name);
    if !detail.is_empty() {
        let l = label(detail, "set-detail");
        l.set_wrap(true);
        l.set_ellipsize(gtk::pango::EllipsizeMode::None);
        l.set_max_width_chars(1);
        l.set_hexpand(true);
        texts.append(&l);
    }
    let c = gtk::CheckButton::builder().child(&texts).active(on).css_classes(["ask-check"]).build();
    // Na altura do nome, qualquer que seja o tamanho da explicação.
    if let Some(mark) = c.first_child() {
        mark.set_valign(gtk::Align::Start);
    }
    c
}

/// Troca a explicação embaixo do título de uma linha.
pub fn say(line: &gtk::Box, text: &str) {
    let mut found = None;
    walk(line.upcast_ref(), &mut |w| {
        if w.has_css_class("set-detail") && found.is_none() {
            found = w.clone().downcast::<gtk::Label>().ok();
        }
    });
    if let Some(l) = found {
        l.set_label(text);
        l.set_visible(!text.trim().is_empty());
    }
}

pub fn find<T: IsA<gtk::Widget>>(root: &gtk::Widget) -> Option<T> {
    let mut found = None;
    walk(root, &mut |w| {
        if found.is_none() {
            found = w.clone().downcast::<T>().ok();
        }
    });
    found
}

pub fn walk(w: &gtk::Widget, f: &mut dyn FnMut(&gtk::Widget)) {
    f(w);
    let mut next = w.first_child();
    while let Some(c) = next {
        walk(&c, f);
        next = c.next_sibling();
    }
}

/// Uma opção: como aparece e se é a atual.
pub type Options = Vec<(String, bool)>;

/// Linha que mostra o valor atual e abre a lista de opções.
/// `options` é chamada ao abrir a lista; `pick` recebe a posição escolhida.
pub fn choice(
    icon: Option<&str>,
    title: &str,
    value: &str,
    options: impl Fn() -> Options + 'static,
    pick: impl Fn(usize) + 'static,
) -> gtk::Button {
    choice_with(icon, title, "", value, options, pick)
}

/// Como `choice`, com uma explicação embaixo do nome.
pub fn choice_with(
    icon: Option<&str>,
    title: &str,
    detail: &str,
    value: &str,
    options: impl Fn() -> Options + 'static,
    pick: impl Fn(usize) + 'static,
) -> gtk::Button {
    let end = gtk::Box::builder().spacing(px(7)).css_classes(["set-value"]).build();
    let text = gtk::Label::new(None);
    set_value(&text, value);
    end.append(&text);
    end.append(&Icon::new("up-down", px(17)));
    let button = gtk::Button::builder().child(&row(icon, title, detail, Some(end.upcast_ref()))).css_classes(["set-choice"]).build();
    let name = |title: &str, value: &str| format!("{title}: {value}");
    button.update_property(&[gtk::accessible::Property::Label(&name(title, value))]);
    let (title, pick) = (title.to_string(), Rc::new(pick));
    button.connect_clicked(move |b| {
        let (text, title, pick, b) = (text.clone(), title.clone(), pick.clone(), b.clone());
        choose(&end, options(), move |i, value| {
            set_value(&text, value);
            b.update_property(&[gtk::accessible::Property::Label(&name(&title, value))]);
            pick(i);
        });
    });
    button
}

/// Lista de opções com a marca na atual, presa a `anchor`.
fn choose(anchor: &gtk::Box, options: Options, pick: impl Fn(usize, &str) + 'static) {
    let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    let scroll = gtk::ScrolledWindow::builder()
        .overlay_scrolling(false)
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .propagate_natural_width(true)
        .max_content_height(px(420))
        .build();
    if options.len() > 12 {
        // Sempre à mostra, a barra entra na conta da largura, e as linhas não passam por baixo dela.
        scroll.set_vscrollbar_policy(gtk::PolicyType::Always);
    }
    let pop = gtk::Popover::builder().child(&scroll).has_arrow(false).css_classes(["wind-menu"]).build();
    // Sem isto, o "crescer" das opções chega até a linha e empurra o valor dela.
    pop.set_hexpand(false);
    // A borda direita da lista cai na do cartão, que fica a 20 px do fim da linha.
    pop.set_halign(gtk::Align::End);
    pop.set_offset(px(20), 0);
    let pick = Rc::new(pick);
    let mut current = None;
    for (i, (text, now)) in options.into_iter().enumerate() {
        let line = gtk::Box::builder().spacing(px(24)).build();
        let l = label(&text, "menu-text");
        l.set_hexpand(true);
        // Inteira mesmo quando a lista rola e a barra toma parte da largura.
        if text.chars().count() <= 40 {
            l.set_ellipsize(gtk::pango::EllipsizeMode::None);
        }
        line.append(&l);
        let check = Icon::new("check", px(16));
        check.set_opacity(if now { 1.0 } else { 0.0 });
        line.append(&check);
        let b = gtk::Button::builder().child(&line).css_classes(["menu-row"]).build();
        let (p, pick) = (pop.downgrade(), pick.clone());
        b.connect_clicked(move |_| {
            if !now {
                let (pick, text) = (pick.clone(), text.clone());
                // A escolha pode reconstruir a página que segura o menu.
                glib::idle_add_local_once(move || pick(i, &text));
            }
            if let Some(p) = p.upgrade().filter(|p| p.is_mapped()) {
                p.popdown();
            }
        });
        if now {
            current = Some(b.clone());
        }
        list.append(&b);
    }
    // Abre com o foco na opção atual, que fica à vista. Só dá para medir depois que a lista aparece.
    pop.connect_map(move |_| {
        if let Some(b) = current.clone() {
            glib::idle_add_local_once(move || {
                if b.is_mapped() {
                    b.grab_focus();
                }
            });
        }
        if let Some(b) = &current {
            let frames = Cell::new(0);
            b.add_tick_callback(move |b, _| {
                frames.set(frames.get() + 1);
                if frames.get() < 3 {
                    return glib::ControlFlow::Continue;
                }
                if let Some(v) = b.ancestor(gtk::Viewport::static_type()).and_downcast::<gtk::Viewport>() {
                    v.scroll_to(b, None);
                }
                glib::ControlFlow::Break
            });
        }
    });
    show(&pop, anchor);
}

/// Traço discreto na posição do valor de fábrica, sem alterar o valor atual.
pub fn mark_default(scale: &gtk::Scale, value: f64) {
    scale.add_mark(value, gtk::PositionType::Bottom, None);
    scale.add_css_class("factory-mark");
}

/// Linha com barra deslizante. `f` recebe o valor quando a mão para.
pub fn slider(title: &str, value: f64, f: impl Fn(f64) + 'static) -> gtk::Box {
    let s = gtk::Scale::builder().orientation(gtk::Orientation::Horizontal).draw_value(false).width_request(px(220)).build();
    s.set_range(-1.0, 1.0);
    mark_default(&s, 0.0);
    s.set_increments(0.1, 0.25);
    s.set_value(value);
    s.add_css_class("set-scale");
    s.update_property(&[gtk::accessible::Property::Label(title)]);
    let round = Rc::new(Cell::new(0u32));
    let f = Rc::new(f);
    s.connect_value_changed(move |s| {
        round.set(round.get() + 1);
        let (mine, round, f, v, slider) = (round.get(), round.clone(), f.clone(), s.value(), s.downgrade());
        glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            // Se a página foi desmontada (por exemplo, por Desfazer), não grava
            // de novo o valor que acabou de ser restaurado.
            if round.get() == mine && slider.upgrade().is_some_and(|s| s.root().is_some()) {
                f((v * 20.0).round() / 20.0);
            }
        });
    });
    let line = row(None, title, "", Some(s.upcast_ref()));
    line.add_css_class("slider-row");
    line
}

/// Cartão de escolha com uma miniatura em cima do nome.
pub fn card_choice(name: &str, picture: &gtk::Picture, mock: &impl IsA<gtk::Widget>) -> gtk::ToggleButton {
    let over = gtk::Overlay::builder().child(picture).css_classes(["set-view"]).overflow(gtk::Overflow::Hidden).build();
    over.add_overlay(mock);
    let line = gtk::Box::builder().css_classes(["set-theme-name"]).build();
    let l = label(name, "set-strong");
    l.set_hexpand(true);
    line.append(&l);
    let mark = gtk::Box::builder().css_classes(["set-check"]).valign(gtk::Align::Center).build();
    let check = Icon::new("check", px(13));
    check.set_margin_start(px(4));
    mark.append(&check);
    line.append(&mark);
    let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    col.append(&over);
    col.append(&line);
    gtk::ToggleButton::builder().child(&col).css_classes(["set-theme"]).build()
}

/// Lista de opções que entrega o código da escolhida.
pub fn pick<T: Copy + PartialEq + 'static>(
    icon: &str,
    title: &str,
    all: &'static [(T, &'static str, &'static str)],
    now: T,
    save: impl Fn(&'static str) + 'static,
) -> gtk::Button {
    let current = Rc::new(Cell::new(now));
    let name = all.iter().find(|a| a.0 == now).map_or("", |a| tr(a.2));
    let c = current.clone();
    choice(
        (!icon.is_empty()).then_some(icon),
        title,
        name,
        move || all.iter().map(|(v, _, text)| (tr(text).to_string(), *v == c.get())).collect(),
        move |i| {
            current.set(all[i].0);
            save(all[i].1);
        },
    )
}

/// Linha com barra e o valor ao lado. Chama `save` quando a mão para.
#[allow(clippy::too_many_arguments)]
pub fn range(
    icon: &str,
    title: &str,
    now: i32,
    between: std::ops::RangeInclusive<i32>,
    step: i32,
    show: impl Fn(i32) -> String + 'static,
    save: impl Fn(i32) + 'static,
) -> gtk::Box {
    let s = gtk::Scale::builder().orientation(gtk::Orientation::Horizontal).draw_value(false).width_request(px(180)).build();
    s.set_range(*between.start() as f64, *between.end() as f64);
    s.set_increments(step as f64, step as f64 * 4.0);
    s.set_value(now as f64);
    s.add_css_class("set-scale");
    s.update_property(&[gtk::accessible::Property::Label(title)]);
    let value = gtk::Label::builder().label(show(now)).css_classes(["set-fact"]).width_request(px(56)).xalign(1.0).build();
    let end = gtk::Box::builder().spacing(px(8)).valign(gtk::Align::Center).build();
    end.append(&s);
    end.append(&value);
    let (round, saved, save) = (Rc::new(Cell::new(0u32)), Rc::new(Cell::new(now)), Rc::new(save));
    s.connect_value_changed(move |s| {
        let v = (s.value() / step as f64).round() as i32 * step;
        value.set_label(&show(v));
        round.set(round.get() + 1);
        let (mine, round, saved, save, slider) = (round.get(), round.clone(), saved.clone(), save.clone(), s.downgrade());
        glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
            if round.get() == mine && slider.upgrade().is_some_and(|s| s.root().is_some()) && saved.replace(v) != v {
                save(v);
            }
        });
    });
    let line = row((!icon.is_empty()).then_some(icon), title, "", Some(end.upcast_ref()));
    line.add_css_class("slider-row");
    line
}

/// Há algum menu do botão direito aberto?
pub fn menus_open() -> bool {
    MENUS.get() > 0
}

/// Chama `f` quando um menu abre ou fecha.
pub fn on_menus(f: impl Fn() + 'static) {
    ON_MENUS.set(Some(Rc::new(f)));
}

fn menus_changed() {
    let f = ON_MENUS.with_borrow(|f| f.clone());
    if let Some(f) = f {
        f();
    }
}

pub type Entry = (String, Box<dyn Fn()>);

/// Menu do botão direito, preso a `anchor`. Um item sem texto é um traço.
pub fn menu(anchor: &impl IsA<gtk::Widget>, side: gtk::PositionType, entries: Vec<Entry>) {
    let pop = filled(entries);
    pop.set_position(side);
    show(&pop, anchor);
}

/// O mesmo, aberto em um ponto de `anchor`, como onde a pessoa clicou.
pub fn menu_at(anchor: &impl IsA<gtk::Widget>, (x, y): (f64, f64), entries: Vec<Entry>) -> gtk::Popover {
    let pop = filled(entries);
    pop.set_halign(gtk::Align::Start);
    pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    show(&pop, anchor);
    pop
}

/// O traço entre partes de um menu.
pub fn dash() -> Entry {
    (String::new(), Box::new(|| {}))
}

/// Lista de itens pronta para mostrar com `show`. Traços seguidos ou nas pontas não aparecem.
pub fn filled(entries: Vec<Entry>) -> gtk::Popover {
    let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    let pop = gtk::Popover::builder().child(&list).has_arrow(false).css_classes(["wind-menu"]).build();
    let mut line = false;
    for (text, f) in entries {
        if text.is_empty() {
            line = list.first_child().is_some();
            continue;
        }
        if std::mem::take(&mut line) {
            list.append(&gtk::Box::builder().css_classes(["menu-line"]).build());
        }
        let text = label(&text, "menu-text");
        text.set_max_width_chars(40);
        let b = gtk::Button::builder().child(&text).css_classes(["menu-row"]).build();
        let (p, f) = (pop.downgrade(), Rc::new(f));
        b.connect_clicked(move |_| {
            let f = f.clone();
            // Fora do evento do menu: a ação pode fechar a janela que o segura.
            glib::idle_add_local_once(move || f());
            if let Some(p) = p.upgrade().filter(|p| p.is_mapped()) {
                p.popdown();
            }
        });
        list.append(&b);
    }
    pop
}

/// Fecha o menu do botão direito que estiver aberto, que senão ficaria com o teclado.
pub fn close_menu() {
    if let Some(p) = MENU.take().and_then(|p| p.upgrade()).filter(|p| p.is_mapped()) {
        p.popdown();
    }
}

/// Fecha o menu antes de esconder a janela que o possui, sem afetar outra janela.
pub fn close_menu_in(root: &impl IsA<gtk::Root>) {
    let ours = MENU.with_borrow(|m| m.as_ref().and_then(|m| m.upgrade()).and_then(|p| p.root()).is_some_and(|r| &r == root.as_ref()));
    if ours {
        close_menu();
    }
}

/// Mostra um menu e o solta quando fecha.
pub fn show(pop: &gtk::Popover, anchor: &impl IsA<gtk::Widget>) {
    // Uma resposta assíncrona (por exemplo, da bandeja) pode chegar com o botão já fora da tela.
    if !anchor.is_mapped() || anchor.root().is_none() {
        return;
    }
    pop.set_parent(anchor);
    MENUS.set(MENUS.get() + 1);
    menus_changed();
    close_menu();
    MENU.replace(Some(pop.downgrade()));
    let closed = Rc::new(Cell::new(false));
    let finish = Rc::new(move |p: &gtk::Popover| {
        if closed.replace(true) {
            return;
        }
        MENU.with_borrow_mut(|m| {
            if m.as_ref().and_then(|m| m.upgrade()).as_ref() == Some(p) {
                m.take();
            }
        });
        MENUS.set(MENUS.get().saturating_sub(1));
        menus_changed();
        let p = p.clone();
        // O pai pode ter sido desmontado pela ação do menu; não o solta duas vezes.
        glib::idle_add_local_once(move || {
            if p.parent().is_some() {
                p.unparent();
            }
        });
    });
    let f = finish.clone();
    pop.connect_closed(move |p| f(p));
    // O pai pode sumir antes de o menu ter recebido o aviso de fechamento.
    pop.connect_unmap(move |p| finish(p));
    // Antes do primeiro desenho os itens ainda estão um em cima do outro, e o mouse parado acenderia o último.
    if let Some(c) = pop.child() {
        c.set_can_target(false);
        let c = c.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis(60), move || {
            if let Some(c) = c.upgrade().filter(|c| c.is_mapped()) {
                c.set_can_target(true);
            }
        });
    }
    pop.popup();
}

/// Chama `f` no clique com o botão direito.
pub fn on_right_click(w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let g = gtk::GestureClick::builder().button(3).build();
    g.connect_pressed(move |g, _, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
        f();
    });
    w.add_controller(g);
}
