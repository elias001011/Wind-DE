//! Clima no menu iniciar: o resumo ao lado do relógio e a tela de detalhes, dentro do próprio menu.

use crate::apps;
use crate::clock;
use crate::config::Config;
use crate::i18n::tr;
use crate::icon::Icon;
use crate::ui::{self, px};
use crate::weather::{self, Place, Report, Source, degrees, sky};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const NAMES: [&str; 7] = ["Segunda", "Terça", "Quarta", "Quinta", "Sexta", "Sábado", "Domingo"];

pub struct Sky {
    /// Resumo ao lado do relógio. O clique abre os detalhes.
    pub root: gtk::Button,
    /// Tela de detalhes.
    pub page: gtk::Box,
    pub back: gtk::Button,
    config: Config,
    icon: Icon,
    now: gtk::Label,
    alarm: Icon,
    text: gtk::Label,
    range: gtk::Label,
    title: gtk::Label,
    body: gtk::Box,
    credit: gtk::Button,
    link: Cell<&'static str>,
    busy: Cell<bool>,
    /// Os detalhes estão à vista.
    open: Cell<bool>,
    report: RefCell<Option<Report>>,
}

impl Sky {
    pub fn new(config: Config) -> Rc<Self> {
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        let top = gtk::Box::builder().spacing(px(8)).halign(gtk::Align::End).build();
        let alarm = Icon::new("alert", px(24));
        alarm.add_css_class("alarm");
        alarm.set_visible(false);
        let icon = Icon::new("cloud", px(34));
        let now = ui::label("", "sky-now");
        top.append(&alarm);
        top.append(&icon);
        top.append(&now);
        let text = ui::label("", "sky-text");
        let range = ui::label("", "sky-text");
        for l in [&text, &range] {
            l.set_xalign(1.0);
            l.set_max_width_chars(20);
        }
        col.append(&top);
        col.append(&text);
        col.append(&range);
        let root = gtk::Button::builder().child(&col).css_classes(["sky"]).build();
        root.set_focus_on_click(false);
        root.set_valign(gtk::Align::Center);
        root.set_visible(false);

        let page = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["weather"]).build();
        let head = gtk::Box::builder().spacing(px(8)).css_classes(["weather-head"]).build();
        let back = ui::icon_button("back", px(18), tr("Voltar"), "round");
        let title = ui::label("", "page-title");
        title.set_hexpand(true);
        head.append(&back);
        head.append(&title);
        page.append(&head);
        let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(12)).build();
        page.append(&gtk::ScrolledWindow::builder().child(&body).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());
        let credit = gtk::Button::builder().css_classes(["weather-credit"]).halign(gtk::Align::End).focus_on_click(false).build();
        page.append(&credit);

        let me = Rc::new(Sky {
            root,
            page,
            back,
            config,
            icon,
            now,
            alarm,
            text,
            range,
            title,
            body,
            credit,
            link: Cell::new(""),
            busy: Cell::default(),
            open: Cell::default(),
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
        Some((m.source, m.place.filter(|_| m.weather)?))
    }

    /// O menu abriu: mostra o que já se sabe e, se estiver velho, busca de novo. Com o menu fechado nada roda.
    pub fn show(self: &Rc<Self>) {
        self.open.set(false);
        let choice = self.choice();
        self.root.set_visible(choice.is_some());
        if let Some((source, place)) = choice {
            self.set(&place, weather::known(source, &place));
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

    /// Resumo ao lado do relógio.
    fn set(&self, place: &Place, r: Report) {
        let t = weather::now();
        self.credit.set_label(self.choice().map_or(Source::OpenMeteo, |c| c.0).credit().0);
        self.link.set(self.choice().map_or(Source::OpenMeteo, |c| c.0).credit().1);
        self.title.set_label(&place.name);
        let alarm = r.alarm(t);
        self.alarm.set_visible(alarm);
        let mut spoken = place.city().to_string();
        match &r.now {
            None => {
                self.icon.set("cloud");
                self.now.set_label("");
                self.text.set_label(place.city());
                self.range.set_label(if r.problem.is_empty() { tr("Buscando…") } else { tr("Ver o motivo") });
            }
            Some(n) => {
                let (icon, name) = sky(n.code, n.day);
                self.icon.set(icon);
                self.now.set_label(&degrees(n.temp));
                self.text.set_label(&format!("{}, {}", place.city(), name.to_lowercase()));
                // Sem internet fica o último valor, com a hora dele.
                let old = glib::DateTime::from_unix_local(n.at).ok().filter(|_| r.wants_now(t) || !r.problem.is_empty());
                self.range.set_label(&match (alarm, old, r.today(t)) {
                    (true, ..) => tr("Alerta do tempo").into(),
                    (_, Some(at), _) => tf!("Visto {}", clock::ago(&at)),
                    (_, _, Some((low, high))) => tf!("{} a {}", degrees(low), degrees(high)),
                    _ => tf!("Sensação {}", degrees(n.feels)),
                });
                spoken = format!("{spoken}: {}, {name}", degrees(n.temp));
            }
        }
        if alarm {
            self.range.add_css_class("alarm");
            spoken = tf!("Alerta do tempo. {}", spoken);
        } else {
            self.range.remove_css_class("alarm");
        }
        self.root.update_property(&[gtk::accessible::Property::Label(&tf!("{}. Ver detalhes", spoken))]);
        *self.report.borrow_mut() = Some(r);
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
        top.append(&Icon::new(icon, px(64)));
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
                let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(6)).css_classes(["weather-hour"]).build();
                let (icon, name) = sky(h.code, h.day);
                let i = Icon::new(icon, px(24));
                i.set_halign(gtk::Align::Center);
                i.set_tooltip_text(Some(name));
                for w in [
                    centered(&format!("{:02}h", r.local(h.at).1), "weather-dim").upcast_ref::<gtk::Widget>(),
                    i.upcast_ref(),
                    centered(&degrees(h.temp), "weather-text").upcast_ref(),
                    centered(&percent(h.rain), "weather-rain").upcast_ref(),
                    centered(&format!("{:.0}", h.wind), "weather-dim").upcast_ref(),
                ] {
                    col.append(w);
                }
                line.append(&col);
            }
            let scroll = gtk::ScrolledWindow::builder().child(&line).vscrollbar_policy(gtk::PolicyType::Never).focusable(true).build();
            scroll.update_property(&[gtk::accessible::Property::Label(tr("Próximas horas"))]);
            scroll.add_controller(sideways(&scroll));
            card.append(&scroll);
            self.body.append(&card);
        }
        let days = r.days_from(t);
        if !days.is_empty() {
            let card = section();
            card.append(&ui::label(tr("Próximos dias"), "weather-head-text"));
            let grid = gtk::Grid::builder().column_spacing(px(18)).row_spacing(px(7)).build();
            for (i, d) in days.into_iter().enumerate() {
                let name = if r.is_today(d.at, t) { tr("Hoje") } else { tr(NAMES[r.local(d.at).0 as usize - 1]) };
                let (icon, sky) = sky(d.code, true);
                let sky_l = ui::label(sky, "weather-dim");
                sky_l.set_hexpand(true);
                let cells: [gtk::Widget; 6] = [
                    ui::label(name, "weather-text").upcast(),
                    Icon::new(icon, px(22)).upcast(),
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

fn section() -> gtk::Box {
    gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(px(10)).css_classes(["weather-card"]).build()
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
