//! Página Som: saída, microfone e o volume de cada aplicativo. Só conversa com o sistema de som enquanto está à vista.

use super::{App, Card, choice, head, page, row};
use crate::audio::{Audio, State};
use crate::i18n::tr;
use crate::ui::{self, px};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// O que está em um pedaço da página. Mudou só o volume, as barras andam sem refazer nada.
#[derive(Default)]
struct Part {
    names: RefCell<Option<Vec<String>>>,
    scales: RefCell<Vec<gtk::Scale>>,
}

impl Part {
    /// Continua igual? Se não, começa de novo com os nomes novos.
    fn is(&self, names: Vec<String>) -> bool {
        let same = self.names.borrow().as_ref() == Some(&names);
        if !same {
            *self.names.borrow_mut() = Some(names);
            self.scales.borrow_mut().clear();
        }
        same
    }

    fn follow(&self, values: &[f64], held: bool) {
        if !held {
            self.scales.borrow().iter().zip(values).for_each(|(s, v)| s.set_value(v * 100.0));
        }
    }
}

struct Page {
    audio: RefCell<Option<Rc<Audio>>>,
    out: gtk::Box,
    mic: gtk::Box,
    apps: gtk::Box,
    level: gtk::ProgressBar,
    devices: Part,
    playing: Part,
    /// Mão em uma barra: o aviso do próprio volume não mexe nela.
    held: Cell<bool>,
}

pub fn build(_: &Rc<App>) -> gtk::Widget {
    let root = page();
    let part = || gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["set-part"]).build();
    let level = gtk::ProgressBar::builder().css_classes(["set-level"]).width_request(px(180)).valign(gtk::Align::Center).build();
    let me = Rc::new(Page {
        audio: RefCell::default(),
        out: part(),
        mic: part(),
        apps: part(),
        level,
        devices: Part::default(),
        playing: Part::default(),
        held: Cell::new(false),
    });
    for b in [&me.out, &me.mic, &me.apps] {
        root.append(b);
    }
    let m = me.clone();
    root.connect_map(move |_| {
        let weak = Rc::downgrade(&m);
        let audio = Audio::new(true, move |s| {
            if let Some(me) = weak.upgrade() {
                me.show(s);
            }
        });
        audio.connect();
        *m.audio.borrow_mut() = Some(audio);
    });
    root.connect_unmap(move |_| {
        if let Some(a) = me.audio.take() {
            a.disconnect();
        }
        me.devices.names.take();
        me.playing.names.take();
    });
    root.upcast()
}

impl Page {
    fn audio(&self) -> Option<Rc<Audio>> {
        self.audio.borrow().clone()
    }

    fn show(self: &Rc<Self>, s: &State) {
        // Aparelhos e aplicativos mudam cada um na sua vez: abrir um jogo não interrompe o teste do microfone.
        let mut devices: Vec<String> = s.sinks.iter().map(|k| format!("{}{}", k.name, k.default)).collect();
        devices.extend(s.sources.iter().map(|k| format!("{}{}", k.0, k.2)));
        let apps: Vec<String> = s.playing.iter().map(|p| format!("{} {}", p.index, p.name)).collect();
        let hear = |muted: bool, v: f64| if muted { 0.0 } else { v };
        let values: Vec<f64> =
            [s.current().map(|c| hear(c.muted, c.volume)), s.mic.map(|m| hear(m, s.mic_volume))].into_iter().flatten().collect();
        if self.devices.is(devices) {
            self.devices.follow(&values, self.held.get());
        } else {
            self.show_devices(s, &values);
        }
        if self.playing.is(apps) {
            let values: Vec<f64> = s.playing.iter().map(|p| hear(p.muted, p.volume)).collect();
            self.playing.follow(&values, self.held.get());
        } else {
            self.show_apps(s);
        }
    }

    fn show_devices(self: &Rc<Self>, s: &State, values: &[f64]) {
        ui::clear(&self.out);
        ui::clear(&self.mic);
        self.out.append(&head(tr("Saída")));
        let card = Card::new();
        if let Some(now) = s.current() {
            let all: Vec<_> = s.sinks.iter().map(|k| (k.name.clone(), k.label.clone(), k.default)).collect();
            card.add(&self.device("volume", tr("Tocar em"), &now.label, all, |a, name| a.set_default(name)));
            card.add(&self.slider(&self.devices, "volume-low", tr("Volume"), values[0], |a, v| a.set_volume(v)));
            let b = gtk::Button::builder().label(tr("Tocar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
            b.update_property(&[gtk::accessible::Property::Label(tr("Tocar um som de teste"))]);
            let me = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(a) = me.upgrade().and_then(|m| m.audio()) {
                    a.test();
                }
            });
            card.add(&row(Some("music"), tr("Testar"), tr("Primeiro o lado esquerdo, depois o direito."), Some(b.upcast_ref())));
        } else {
            card.add(&row(Some("volume-mute"), tr("Nenhuma saída de som encontrada"), "", None));
        }
        self.out.append(&card.0);

        self.mic.append(&head(tr("Microfone")));
        let card = Card::new();
        if let Some((_, label, _)) = s.sources.iter().find(|k| k.2) {
            card.add(&self.device("mic", tr("Usar"), label, s.sources.clone(), |a, name| a.set_default_source(name)));
            card.add(&self.slider(
                &self.devices,
                "volume-low",
                tr("Volume"),
                if s.mic == Some(true) { 0.0 } else { s.mic_volume },
                |a, v| a.set_mic_volume(v),
            ));
            card.add(&self.listen());
        } else {
            card.add(&row(Some("mic-off"), tr("Nenhum microfone encontrado"), "", None));
        }
        self.mic.append(&card.0);
    }

    fn show_apps(self: &Rc<Self>, s: &State) {
        ui::clear(&self.apps);
        self.apps.append(&head(tr("Volume por aplicativo")));
        let card = Card::new();
        for p in &s.playing {
            let i = p.index;
            let line =
                self.slider(&self.playing, "app", &p.name, if p.muted { 0.0 } else { p.volume }, move |a, v| a.set_playing_volume(i, v));
            // O ícone do próprio aplicativo, se ele estiver instalado aqui.
            if let Some(icon) = crate::apps::for_window(&p.program).and_then(|a| a.icon())
                && let Some(old) = line.first_child()
            {
                line.remove(&old);
                line.prepend(&ui::app_image(Some(&icon), px(24)));
            }
            card.add(&line);
        }
        if s.playing.is_empty() {
            card.add(&row(Some("app"), tr("Nenhum aplicativo está tocando agora"), "", None));
        }
        self.apps.append(&card.0);
    }

    fn device(
        self: &Rc<Self>,
        icon: &str,
        title: &str,
        now: &str,
        all: Vec<(String, String, bool)>,
        set: impl Fn(&Rc<Audio>, &str) + 'static,
    ) -> gtk::Button {
        let me = Rc::downgrade(self);
        let list = all.clone();
        choice(
            Some(icon),
            title,
            now,
            move || list.iter().map(|d| (d.1.clone(), d.2)).collect(),
            move |i| {
                if let Some(a) = me.upgrade().and_then(|m| m.audio()) {
                    set(&a, &all[i].0);
                }
            },
        )
    }

    fn slider(self: &Rc<Self>, part: &Part, icon: &str, title: &str, value: f64, set: impl Fn(&Rc<Audio>, f64) + 'static) -> gtk::Box {
        let s = gtk::Scale::builder().orientation(gtk::Orientation::Horizontal).draw_value(false).width_request(px(180)).build();
        s.set_range(0.0, 100.0);
        s.set_increments(2.0, 10.0);
        s.set_value(value * 100.0);
        s.add_css_class("set-scale");
        s.update_property(&[gtk::accessible::Property::Label(title)]);
        let percent = |v: f64| format!("{v:.0}%");
        let text = gtk::Label::builder().label(percent(value * 100.0)).css_classes(["set-fact"]).width_request(px(56)).xalign(1.0).build();
        let t = text.clone();
        s.connect_value_changed(move |s| t.set_label(&percent(s.value())));
        // Só o que a pessoa faz: mudar o valor daqui não volta para o sistema.
        let (me, set, round) = (Rc::downgrade(self), Rc::new(set), Rc::new(Cell::new(0u32)));
        s.connect_change_value(move |_, _, v| {
            let Some(m) = me.upgrade() else { return gtk::glib::Propagation::Proceed };
            if let Some(a) = m.audio() {
                set(&a, v / 100.0);
            }
            m.held.set(true);
            round.set(round.get() + 1);
            let (mine, round) = (round.get(), round.clone());
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
                if round.get() == mine {
                    m.held.set(false);
                }
            });
            gtk::glib::Propagation::Proceed
        });
        part.scales.borrow_mut().push(s.clone());
        let end = gtk::Box::builder().spacing(px(8)).valign(gtk::Align::Center).build();
        end.append(&s);
        end.append(&text);
        let line = row(Some(icon), title, "", Some(end.upcast_ref()));
        line.add_css_class("slider-row");
        line
    }

    /// O microfone só é aberto quando a pessoa pede para ouvir o nível dele.
    fn listen(self: &Rc<Self>) -> gtk::Box {
        self.level.set_fraction(0.0);
        if let Some(b) = self.level.parent().and_downcast::<gtk::Box>() {
            b.remove(&self.level);
        }
        self.level.set_visible(false);
        let b = gtk::ToggleButton::builder().label(tr("Testar")).css_classes(["pill-button"]).valign(gtk::Align::Center).build();
        b.update_property(&[gtk::accessible::Property::Label(tr("Testar o microfone"))]);
        let me = Rc::downgrade(self);
        b.connect_toggled(move |b| {
            let Some(m) = me.upgrade() else { return };
            let Some(a) = m.audio() else { return };
            b.set_label(if b.is_active() { tr("Parar") } else { tr("Testar") });
            m.level.set_visible(b.is_active());
            if !b.is_active() {
                return a.quiet();
            }
            let level = m.level.clone();
            a.meter(move |v| level.set_fraction(v.sqrt()));
        });
        let end = gtk::Box::builder().spacing(px(12)).valign(gtk::Align::Center).build();
        end.append(&self.level);
        end.append(&b);
        row(Some("mic"), tr("Testar o microfone"), "", Some(end.upcast_ref()))
    }
}
