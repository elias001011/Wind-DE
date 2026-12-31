//! Clima no menu iniciar: o resumo (quadro ou pílula) e a tela de detalhes, dentro do próprio menu.

use crate::apps;
use crate::clock;
use crate::config::Config;
use crate::i18n::tr;
use crate::icon::{self, Icon};
use crate::ui::{self, px};
use crate::weather::{self, Hour, Place, Report, Source, Style, degrees, sky};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const NAMES: [&str; 7] = ["Segunda", "Terça", "Quarta", "Quinta", "Sexta", "Sábado", "Domingo"];

/// Quantas das próximas horas cabem no quadro grande.
const NEXT: usize = 6;

/// Jeitos de mostrar o resumo. Quem escolhe é o menu, conforme o que mais está nele.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    /// Quadro ao lado do relógio.
    Card,
    /// Quadro no lugar do relógio, na largura toda.
    Focus,
    /// Pílula na linha dos botões de sessão.
    Pill,
    /// Só o ícone e a temperatura, no menu estreito.
    Tiny,
}

pub struct Sky {
    /// Resumo no menu. O clique abre os detalhes.
    pub root: gtk::Button,
    /// Tela de detalhes.
    pub page: gtk::Box,
    pub back: gtk::Button,
    config: Config,
    shape: Cell<Shape>,
    icon: Icon,
    now: gtk::Label,
    city: gtk::Label,
    text: gtk::Label,
    range: gtk::Label,
    alarm: gtk::Box,
    alarm_text: gtk::Label,
    hours: gtk::Box,
    /// Há lugar para as próximas horas?
    roomy: Cell<bool>,
    title: gtk::Label,
    body: gtk::Box,
    credit: gtk::Button,
    link: Cell<&'static str>,
    busy: Cell<bool>,
    /// Os detalhes estão à vista.
    open: Cell<bool>,
    /// A espera para tentar de novo. Só existe com o menu aberto.
    again: RefCell<Option<glib::SourceId>>,
    report: RefCell<Option<Report>>,
}

impl Sky {
    pub fn new(config: Config) -> Rc<Self> {
        let icon = Icon::new("", px(30));
        let now = ui::label("", "sky-now");
        now.set_ellipsize(gtk::pango::EllipsizeMode::None);
        let city = ui::label("", "sky-city");
        let text = ui::label("", "sky-text");
        let range = ui::label("", "sky-text");
        range.add_css_class("dim");
        let alarm = gtk::Box::builder().spacing(px(6)).css_classes(["alarm"]).build();
        let alarm_text = ui::label("", "sky-alarm");
        alarm.append(&Icon::new("alert", px(17)));
        alarm.append(&alarm_text);
        // Nome comprido termina em reticências, sem alargar o quadro.
        for l in [&city, &text, &range, &alarm_text] {
            l.set_max_width_chars(1);
            l.set_hexpand(true);
        }
        let hours = gtk::Box::builder().homogeneous(true).css_classes(["sky-hours"]).visible(false).build();
        let root = gtk::Button::builder().css_classes(["sky"]).focus_on_click(false).visible(false).build();

        let page = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["weather"]).build();
        let head = gtk::Box::builder().spacing(px(8)).css_classes(["weather-head"]).build();
        let back = ui::icon_button("back", px(18), tr("Voltar"), "round");
        let title = ui::label("", "page-title");
        title.set_hexpand(true);
        head.append(&back);
        head.append(&title);
        let credit = gtk::Button::builder().css_classes(["weather-credit"]).halign(gtk::Align::End).focus_on_click(false).build();
        head.append(&credit);
        page.append(&head);
        let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(8)).build();
        // A previsão normal cabe sem rolar. Em telas baixas, com texto maior ou alertas adicionais,
        // mantém-se a rolagem para não esconder informações.
        page.append(
            &gtk::ScrolledWindow::builder()
                .overlay_scrolling(false)
                .child(&body)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );

        let me = Rc::new(Sky {
            root,
            page,
            back,
            config,
            shape: Cell::new(Shape::Card),
            icon,
            now,
            city,
            text,
            range,
            alarm,
            alarm_text,
            hours,
            roomy: Cell::new(true),
            title,
            body,
            credit,
            link: Cell::new(""),
            busy: Cell::default(),
            open: Cell::default(),
            again: RefCell::default(),
            report: RefCell::default(),
        });
        let m = Rc::downgrade(&me);
        me.credit.connect_clicked(move |_| {
            if let Some(m) = m.upgrade() {
                apps::open_uri(m.link.get());
            }
        });
        me
    }

    fn choice(&self) -> Option<(Source, Place)> {
        let m = self.config.get().menu.clone();
        Some((m.source, m.place.filter(|_| m.sky != Style::Off)?))
    }

    /// O menu abriu: mostra o que já se sabe e, se estiver velho, busca de novo. Com o menu fechado nada roda.
    pub fn show(self: &Rc<Self>) {
        self.open.set(false);
        let choice = self.choice();
        self.root.set_visible(choice.is_some());
        if let Some((source, place)) = choice {
            let r = weather::known(source, &place);
            // A pausa de um erro começou antes: retoma dela.
            self.try_later(&r);
            self.set(&place, r);
            self.refresh(false);
        }
    }

    /// Os detalhes abriram.
    pub fn show_page(self: &Rc<Self>) {
        self.open.set(true);
        self.fill();
        self.refresh(true);
    }

    pub fn close_page(&self) {
        self.open.set(false);
    }

    /// O menu fechou: nada mais é tentado.
    pub fn rest(&self) {
        self.open.set(false);
        if let Some(id) = self.again.take() {
            id.remove();
        }
    }

    /// Um erro que passa sozinho é tentado de novo enquanto o menu estiver aberto.
    fn try_later(self: &Rc<Self>, r: &Report) {
        let Some(wait) = r.retry(weather::now()) else { return };
        let me = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local_once(wait, move || {
            if let Some(me) = me.upgrade() {
                me.again.take();
                me.refresh(me.open.get());
            }
        });
        if let Some(old) = self.again.replace(Some(id)) {
            old.remove();
        }
    }

    fn refresh(self: &Rc<Self>, more: bool) {
        let Some((source, place)) = self.choice() else { return };
        let r = weather::known(source, &place);
        let t = weather::now();
        // A decisão final é de quem busca; aqui é só para não abrir uma linha de trabalho à toa.
        if !(r.wants_now(t) || more) || self.busy.replace(true) {
            return;
        }
        let me = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let p = place.clone();
            let got = gio::spawn_blocking(move || weather::refresh(source, &p, more)).await;
            let Some(me) = me.upgrade() else { return };
            me.busy.set(false);
            let Ok(r) = got else { return };
            if me.root.is_mapped() || me.open.get() {
                me.try_later(&r);
            }
            me.set(&place, r);
            if me.open.get() {
                me.fill();
                // Os detalhes abriram enquanto só o resumo estava sendo buscado.
                if !more {
                    me.refresh(true);
                }
            }
        });
    }

    /// Monta o resumo no jeito pedido. As peças são as mesmas, só mudam de lugar.
    pub fn arrange(&self, shape: Shape) {
        self.shape.set(shape);
        let prefs = self.config.get().menu.clone();
        let (icon, gap, class) = match shape {
            Shape::Card => (46, 12, "sky-card"),
            Shape::Focus => (84, 14, "sky-focus"),
            Shape::Pill | Shape::Tiny => (28, 8, "sky-pill"),
        };
        self.icon.resize(px(icon));
        let parts: [&gtk::Widget; 7] = [
            self.icon.upcast_ref(),
            self.now.upcast_ref(),
            self.city.upcast_ref(),
            self.text.upcast_ref(),
            self.range.upcast_ref(),
            self.alarm.upcast_ref(),
            self.hours.upcast_ref(),
        ];
        for p in parts {
            if let Some(old) = p.parent().and_downcast::<gtk::Box>() {
                old.remove(p);
            }
        }
        let [icon, now, city, text, range, alarm, hours] = parts;
        let stack = |gap: i32, all: &[&gtk::Widget]| {
            let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(gap)).valign(gtk::Align::Center).build();
            all.iter().for_each(|w| col.append(*w));
            col
        };
        let line = gtk::Box::builder().spacing(px(gap)).valign(gtk::Align::Center).build();
        line.append(icon);
        line.append(now);
        let inside = match shape {
            Shape::Card => stack(3, &[city, line.upcast_ref(), text, range, alarm]),
            Shape::Focus => {
                let side = stack(3, &[text, range]);
                side.set_hexpand(true);
                line.append(&side);
                // A cidade e o alerta ficam em cima, porque podem ser compridos.
                let head = gtk::Box::builder().spacing(px(16)).build();
                head.append(city);
                head.append(alarm);
                let top = stack(2, &[head.upcast_ref(), line.upcast_ref()]);
                stack(10, &[top.upcast_ref(), hours])
            }
            Shape::Pill if prefs.sky_city || prefs.sky_range => {
                let side = stack(0, &[city, range]);
                side.set_hexpand(true);
                line.append(&side);
                line
            }
            Shape::Pill | Shape::Tiny => {
                line.set_halign(gtk::Align::Center);
                line
            }
        };
        self.city.set_visible(prefs.sky_city);
        // Sozinho em cima do quadro grande, o alerta vai para o canto direito.
        let corner = shape == Shape::Focus && prefs.sky_city;
        self.alarm_text.set_hexpand(!corner);
        self.alarm_text.set_max_width_chars(if corner { 24 } else { 1 });
        self.root.set_child(Some(&inside));
        self.root.set_css_classes(&["sky", class]);
        // Ao lado do relógio, o quadro nunca fica mais baixo que ele, mesmo com pouca coisa dentro.
        self.root.set_valign(if matches!(shape, Shape::Card | Shape::Focus) { gtk::Align::Fill } else { gtk::Align::Center });
        self.root.set_halign(if shape == Shape::Tiny { gtk::Align::End } else { gtk::Align::Fill });
        self.root.set_hexpand(shape != Shape::Card);
        self.root.set_size_request(if shape == Shape::Card { px(184) } else { -1 }, -1);
        self.refill();
    }

    /// Há espaço de sobra? Com muitos favoritos, o quadro grande encolhe e fica sem as horas.
    pub fn set_roomy(&self, yes: bool) {
        // Com o texto bem grande, as horas também não cabem.
        let yes = yes && self.config.get().look.text <= 110;
        self.roomy.set(yes);
        if self.shape.get() == Shape::Focus {
            self.icon.resize(px(if yes { 84 } else { 56 }));
        }
        if yes {
            self.root.add_css_class("roomy")
        } else {
            self.root.remove_css_class("roomy")
        }
        self.hours.set_visible(yes && self.hours.first_child().is_some());
    }

    /// Um recado precisa do lugar da pílula?
    pub fn make_way(&self, yes: bool) {
        if matches!(self.shape.get(), Shape::Pill | Shape::Tiny) {
            self.root.set_visible(!yes && self.choice().is_some());
        }
    }

    /// O menu mudou de arranjo com o resumo já preenchido.
    fn refill(&self) {
        let kept = self.report.take();
        if let (Some((_, place)), Some(r)) = (self.choice(), kept) {
            self.set(&place, r);
        }
    }

    /// Preenche o resumo.
    fn set(&self, place: &Place, r: Report) {
        let t = weather::now();
        let (shape, prefs) = (self.shape.get(), self.config.get().menu.clone());
        let pill = matches!(shape, Shape::Pill | Shape::Tiny);
        let (credit, link) = self.choice().map_or(Source::OpenMeteo, |c| c.0).credit();
        self.credit.set_label(credit);
        self.link.set(link);
        self.title.set_label(&place.name);
        self.city.set_label(place.city());
        let mut spoken = place.city().to_string();
        let mut range = String::new();
        // Sem internet fica o último valor, com a hora dele.
        let mut old = false;
        match &r.now {
            None => {
                self.icon.set_shape(&icon::sky("cloud"));
                self.now.set_label("");
                let state = if r.problem.is_empty() { tr("Buscando…") } else { tr("Ver o motivo") };
                self.text.set_label(state);
                if shape == Shape::Pill {
                    range = state.into();
                    old = true;
                }
            }
            Some(n) => {
                let (icon, name) = sky(n.code, n.day);
                self.icon.set_shape(&icon::sky(icon));
                self.now.set_label(&degrees(n.temp));
                self.text.set_label(name);
                let at = glib::DateTime::from_unix_local(n.at).ok().filter(|_| r.wants_now(t) || !r.problem.is_empty());
                old = at.is_some();
                range = match (at, r.today(t)) {
                    // Na pílula cabe só a hora.
                    (Some(at), _) if shape == Shape::Pill => match clock::ago(&at) {
                        ago if ago.contains(':') => tf!("Às {}", ago),
                        ago => ago,
                    },
                    (Some(at), _) => tf!("Visto {}", clock::ago(&at)),
                    (_, Some((low, high))) if shape == Shape::Pill => format!("{} / {}", degrees(low), degrees(high)),
                    (_, Some((low, high))) => format!("↑ {}   ↓ {}", degrees(high), degrees(low)),
                    _ => tf!("Sensação {}", degrees(n.feels)),
                };
                spoken = format!("{spoken}: {}, {name}", degrees(n.temp));
                if old {
                    spoken = format!(
                        "{spoken}. {}",
                        tf!("Visto {}", clock::ago(&glib::DateTime::from_unix_local(n.at).unwrap_or_else(|_| clock::now())))
                    );
                } else if let Some((low, high)) = r.today(t) {
                    spoken = format!("{spoken}, {}", tf!("{} a {}", degrees(low), degrees(high)));
                }
            }
        }
        self.now.set_visible(r.now.is_some());
        let alarm = r.alarm(t);
        if alarm {
            let event = r.alerts(t).first().map(|a| a.event.clone()).filter(|e| !e.is_empty());
            let event = event.unwrap_or_else(|| tr("Alerta do tempo").into());
            self.alarm_text.set_label(&event);
            spoken = tf!("Alerta do tempo. {}", spoken);
            self.root.add_css_class("alarmed");
            // Na pílula não cabe o nome do alerta.
            if pill {
                self.icon.set("alert");
                self.icon.add_css_class("alarm");
            }
        } else {
            self.root.remove_css_class("alarmed");
            self.icon.remove_css_class("alarm");
        }
        self.alarm.set_visible(alarm);
        self.range.set_label(&range);
        self.range.set_visible(!range.is_empty() && (prefs.sky_range || old) && !(alarm && shape == Shape::Card));
        self.root.set_tooltip_text(pill.then_some(spoken.as_str()));
        self.root.update_property(&[gtk::accessible::Property::Label(&tf!("{}. Ver detalhes", spoken))]);
        if shape == Shape::Focus {
            self.fill_next(&r, t);
        }
        *self.report.borrow_mut() = Some(r);
    }

    /// As próximas horas no quadro grande: só as que já estão guardadas, nenhum pedido sai por causa delas.
    fn fill_next(&self, r: &Report, t: i64) {
        ui::clear(&self.hours);
        // De duas em duas horas; na fonte que já vem de três em três, todas.
        let hours = r.hours_from(t);
        let step = if hours.get(1).is_some_and(|b| b.at - hours[0].at > 3600) { 1 } else { 2 };
        let next: Vec<_> = hours.into_iter().step_by(step).take(NEXT).collect();
        if r.now.is_some() && next.len() == NEXT {
            for h in next {
                self.hours.append(&hour(r, h, 28));
            }
        }
        self.hours.set_visible(self.roomy.get() && self.hours.first_child().is_some());
    }

    /// Tela de detalhes, com o que se sabe agora.
    fn fill(&self) {
        ui::clear(&self.body);
        let kept = self.report.borrow();
        let Some(r) = &*kept else { return };
        let t = weather::now();
        if !r.problem.is_empty() {
            let card = section();
            let line = gtk::Box::builder().spacing(px(12)).build();
            line.append(&Icon::new("info", px(20)));
            line.append(&wrapped(&r.problem, "weather-text"));
            if self.choice().is_some_and(|c| c.0.needs_key()) {
                let b = gtk::Button::builder().label(tr("Configurar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
                b.connect_clicked(|_| crate::settings_page("menu"));
                line.append(&b);
            }
            card.append(&line);
            self.body.append(&card);
        }
        let Some(n) = &r.now else {
            if r.problem.is_empty() {
                self.body.append(&ui::label(tr("Buscando…"), "weather-dim"));
            }
            return;
        };
        for a in r.alerts(t) {
            self.body.append(&alert(a, r, t));
        }
        let (icon, name) = sky(n.code, n.day);
        let top = section();
        top.set_orientation(gtk::Orientation::Horizontal);
        top.set_spacing(px(18));
        top.append(&drawn(icon, 64));
        top.append(&ui::label(&degrees(n.temp), "weather-now"));
        let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
        texts.append(&ui::label(name, "weather-sky"));
        texts.append(&ui::label(&tf!("Sensação {}", degrees(n.feels)), "weather-dim"));
        if let Some(rain) = r.soon(t) {
            texts.append(&ui::label(&rain, "weather-text"));
        }
        top.append(&texts);
        let facts = gtk::Grid::builder().column_spacing(px(14)).row_spacing(px(4)).valign(gtk::Align::Center).build();
        let rain = r.days_from(t).first().map(|d| d.rain);
        let all = [(tr("Chuva hoje"), rain.map(percent)), (tr("Umidade"), Some(percent(n.humidity))), (tr("Vento"), Some(speed(n.wind)))];
        for (i, (k, v)) in all.into_iter().filter_map(|(k, v)| Some((k, v?))).enumerate() {
            facts.attach(&ui::label(k, "weather-dim"), 0, i as i32, 1, 1);
            let v = ui::label(&v, "weather-text");
            v.set_xalign(1.0);
            facts.attach(&v, 1, i as i32, 1, 1);
        }
        top.append(&facts);
        self.body.append(&top);

        let hours = r.hours_from(t);
        if !hours.is_empty() {
            let card = section();
            let head = gtk::Box::builder().build();
            let name = ui::label(tr("Próximas horas"), "weather-head-text");
            name.set_hexpand(true);
            head.append(&name);
            head.append(&ui::label(tr("Chance de chuva e vento em km/h"), "weather-small"));
            card.append(&head);
            let line = gtk::Box::builder().spacing(px(4)).build();
            for h in hours {
                let col = hour(r, h, 26);
                col.append(&centered(&percent(h.rain), "weather-rain"));
                col.append(&centered(&format!("{:.0}", h.wind), "weather-dim"));
                line.append(&col);
            }
            let scroll = gtk::ScrolledWindow::builder()
                .overlay_scrolling(false)
                .child(&line)
                .vscrollbar_policy(gtk::PolicyType::Never)
                .focusable(true)
                .build();
            scroll.update_property(&[gtk::accessible::Property::Label(tr("Próximas horas"))]);
            scroll.add_controller(sideways(&scroll));
            card.append(&scroll);
            self.body.append(&card);
        }
        let days = r.days_from(t);
        if !days.is_empty() {
            let card = section();
            card.append(&ui::label(tr("Próximos dias"), "weather-head-text"));
            let grid = gtk::Grid::builder().column_spacing(px(18)).row_spacing(px(4)).build();
            for (i, d) in days.into_iter().enumerate() {
                let name = if r.is_today(d.at, t) { tr("Hoje") } else { tr(NAMES[r.local(d.at).0 as usize - 1]) };
                let (icon, sky) = sky(d.code, true);
                let sky_l = ui::label(sky, "weather-dim");
                sky_l.set_hexpand(true);
                let cells: [gtk::Widget; 6] = [
                    ui::label(name, "weather-text").upcast(),
                    drawn(icon, 24).upcast(),
                    sky_l.upcast(),
                    ui::label(&percent(d.rain), "weather-rain").upcast(),
                    ui::label(&speed(d.wind), "weather-dim").upcast(),
                    ui::label(&tf!("{} a {}", degrees(d.low), degrees(d.high)), "weather-text").upcast(),
                ];
                for (c, w) in cells.into_iter().enumerate() {
                    if c >= 3 {
                        w.downcast_ref::<gtk::Label>().inspect(|l| l.set_xalign(1.0));
                    }
                    grid.attach(&w, c as i32, i as i32, 1, 1);
                }
            }
            card.append(&grid);
            self.body.append(&card);
        } else if r.problem.is_empty() {
            self.body.append(&ui::label(tr("Buscando a previsão…"), "weather-dim"));
        }
    }
}

/// Ícone do tempo, em cores.
fn drawn(name: &str, size: i32) -> Icon {
    let i = Icon::new("", px(size));
    i.set_shape(&icon::sky(name));
    i
}

/// Coluna de uma hora: a hora, o tempo e a temperatura.
fn hour(r: &Report, h: &Hour, size: i32) -> gtk::Box {
    let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(4)).css_classes(["weather-hour"]).build();
    let (icon, name) = sky(h.code, h.day);
    let i = drawn(icon, size);
    i.set_tooltip_text(Some(name));
    col.append(&centered(&format!("{:02}h", r.local(h.at).1), "weather-dim"));
    col.append(&i);
    col.append(&centered(&degrees(h.temp), "weather-text"));
    col
}

fn section() -> gtk::Box {
    gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(7)).css_classes(["weather-card"]).build()
}

fn centered(text: &str, class: &str) -> gtk::Label {
    let l = ui::label(text, class);
    l.set_xalign(0.5);
    l
}

fn wrapped(text: &str, class: &str) -> gtk::Label {
    let l = ui::label(text, class);
    l.set_wrap(true);
    l.set_ellipsize(gtk::pango::EllipsizeMode::None);
    l.set_max_width_chars(1);
    l.set_hexpand(true);
    l
}

fn percent(v: f64) -> String {
    format!("{:.0}%", v.clamp(0.0, 100.0))
}

fn speed(v: f64) -> String {
    format!("{v:.0} km/h")
}

/// A roda do mouse, que anda para baixo, também passa as horas para o lado.
fn sideways(s: &gtk::ScrolledWindow) -> gtk::EventControllerScroll {
    let c = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    c.set_propagation_phase(gtk::PropagationPhase::Capture);
    let s = s.downgrade();
    c.connect_scroll(move |c, _, dy| {
        let Some(a) = s.upgrade().map(|s| s.hadjustment()) else { return glib::Propagation::Proceed };
        let by = if c.unit() == gtk::gdk::ScrollUnit::Wheel { dy * px(90) as f64 } else { dy };
        let before = a.value();
        a.set_value(before + by);
        // No fim da fila, a página volta a rolar.
        if a.value() == before { glib::Propagation::Proceed } else { glib::Propagation::Stop }
    });
    c
}

fn alert(a: &weather::Alert, r: &Report, t: i64) -> gtk::Box {
    let card = section();
    card.add_css_class("weather-alert");
    let head = gtk::Box::builder().spacing(px(12)).build();
    let i = Icon::new("alert", px(24));
    i.add_css_class("alarm");
    i.set_valign(gtk::Align::Start);
    head.append(&i);
    let texts = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(3)).hexpand(true).build();
    texts.append(&wrapped(&tf!("Alerta: {}", a.event), "weather-sky"));
    let when = |at: i64| {
        let (day, _) = r.local(at);
        let time = (at + r.offset).rem_euclid(86_400) / 60;
        let day = match tr(NAMES[day as usize - 1]) {
            _ if r.is_today(at, t) => tr("hoje").to_string(),
            name if crate::i18n::portuguese() => name.to_lowercase(),
            name => name.into(),
        };
        format!("{day}, {:02}:{:02}", time / 60, time % 60)
    };
    let sender = if a.sender.is_empty() { String::new() } else { format!("{}. ", a.sender) };
    texts.append(&wrapped(&(sender + &tf!("De {} até {}.", when(a.from), when(a.to))), "weather-dim"));
    if !a.text.is_empty() {
        texts.append(&wrapped(&a.text, "weather-text"));
    }
    head.append(&texts);
    card.append(&head);
    card
}
