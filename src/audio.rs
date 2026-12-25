//! Som pelo PipeWire (interface compatível com PulseAudio).
//! A conexão fica aberta sem consultar nada: o PipeWire avisa quando algo muda.

use libpulse_binding as pulse;
use libpulse_glib_binding::Mainloop;
use pulse::callbacks::ListResult;
use pulse::context::subscribe::InterestMaskSet;
use pulse::context::{Context, FlagSet, State as Link};
use pulse::volume::{ChannelVolumes, Volume};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Sink {
    pub name: String,
    pub label: String,
    pub volume: f64,
    pub muted: bool,
    pub default: bool,
    channels: u8,
}

#[derive(Clone, Default, Debug)]
pub struct State {
    pub sinks: Vec<Sink>,
    pub mic: Option<bool>,
    /// Microfones: nome, descrição e se é o que está em uso.
    pub sources: Vec<(String, String, bool)>,
    source: String,
}

impl State {
    pub fn current(&self) -> Option<&Sink> {
        self.sinks.iter().find(|s| s.default)
    }
}

type Callback = Rc<dyn Fn(&State)>;

pub struct Audio {
    ctx: RefCell<Option<Context>>,
    // O laço de eventos precisa viver tanto quanto a conexão.
    main: RefCell<Option<Mainloop>>,
    state: RefCell<State>,
    pending: Cell<bool>,
    tries: Cell<u32>,
    changed: Callback,
}

impl Audio {
    pub fn new(changed: impl Fn(&State) + 'static) -> Rc<Self> {
        Rc::new(Audio {
            ctx: RefCell::default(),
            main: RefCell::default(),
            state: RefCell::default(),
            pending: Cell::new(false),
            tries: Cell::new(0),
            changed: Rc::new(changed),
        })
    }

    pub fn state(&self) -> State {
        self.state.borrow().clone()
    }

    /// Tenta de novo quando o som ainda não estava pronto (começo da sessão) ou foi reiniciado.
    fn retry(self: &Rc<Self>) {
        let n = self.tries.get();
        if n >= 5 {
            return;
        }
        self.tries.set(n + 1);
        let me = self.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(1 << n), move || me.connect());
    }

    pub fn connect(self: &Rc<Self>) {
        if self.ctx.borrow().is_some() {
            return;
        }
        let Some(main) = Mainloop::new(None) else { return };
        let Some(mut ctx) = Context::new(&main, "Wind") else { return };
        let me = Rc::downgrade(self);
        ctx.set_state_callback(Some(Box::new(move || {
            let me = me.clone();
            // Fora do retorno da biblioteca, para poder usar a conexão com segurança.
            gtk::glib::idle_add_local_once(move || {
                if let Some(me) = me.upgrade() {
                    me.link_changed();
                }
            });
        })));
        if ctx.connect(None, FlagSet::NOAUTOSPAWN, None).is_ok() {
            *self.main.borrow_mut() = Some(main);
            *self.ctx.borrow_mut() = Some(ctx);
        }
    }

    pub fn disconnect(&self) {
        if let Some(mut c) = self.ctx.borrow_mut().take() {
            c.set_state_callback(None);
            c.set_subscribe_callback(None);
            c.disconnect();
        }
        self.main.borrow_mut().take();
    }

    fn link_changed(self: &Rc<Self>) {
        let link = self.ctx.borrow().as_ref().map(|c| c.get_state());
        match link {
            Some(Link::Ready) => {
                self.tries.set(0);
                if let Some(c) = self.ctx.borrow_mut().as_mut() {
                    let me = Rc::downgrade(self);
                    c.set_subscribe_callback(Some(Box::new(move |_, _, _| {
                        if let Some(me) = me.upgrade() {
                            me.refresh_soon();
                        }
                    })));
                    c.subscribe(InterestMaskSet::SINK | InterestMaskSet::SOURCE | InterestMaskSet::SERVER, |_| {});
                }
                self.refresh();
            }
            Some(Link::Failed | Link::Terminated) => {
                self.disconnect();
                *self.state.borrow_mut() = State::default();
                (self.changed)(&State::default());
                self.retry();
            }
            _ => {}
        }
    }

    /// Junta vários avisos seguidos em uma leitura só.
    fn refresh_soon(self: &Rc<Self>) {
        if self.pending.replace(true) {
            return;
        }
        let me = self.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(40), move || {
            me.pending.set(false);
            me.refresh();
        });
    }

    fn refresh(self: &Rc<Self>) {
        let ctx = self.ctx.borrow();
        let Some(c) = ctx.as_ref() else { return };
        let intro = c.introspect();
        let me = self.clone();
        // Três perguntas em sequência: padrões, microfones e saídas.
        intro.get_server_info(move |srv| {
            let sink = srv.default_sink_name.as_deref().unwrap_or_default().to_string();
            let source = srv.default_source_name.as_deref().unwrap_or_default().to_string();
            let ctx = me.ctx.borrow();
            let Some(c) = ctx.as_ref() else { return };
            let next = Rc::new(RefCell::new(State { source: source.clone(), ..Default::default() }));
            let n = next.clone();
            c.introspect().get_source_info_list(move |r| {
                // "Monitor" é a cópia do som que sai, não um microfone.
                if let ListResult::Item(s) = r
                    && s.monitor_of_sink.is_none()
                {
                    let name = s.name.as_deref().unwrap_or_default().to_string();
                    let label = s.description.as_deref().unwrap_or(&name).to_string();
                    let mut n = n.borrow_mut();
                    if name == source {
                        n.mic = Some(s.mute);
                    }
                    n.sources.push((name.clone(), label, name == source));
                }
            });
            let me2 = me.clone();
            c.introspect().get_sink_info_list(move |r| match r {
                ListResult::Item(s) => {
                    let name = s.name.as_deref().unwrap_or_default().to_string();
                    next.borrow_mut().sinks.push(Sink {
                        label: s.description.as_deref().unwrap_or(&name).to_string(),
                        volume: s.volume.avg().0 as f64 / Volume::NORMAL.0 as f64,
                        muted: s.mute,
                        default: name == sink,
                        channels: s.volume.len(),
                        name,
                    });
                }
                _ => {
                    *me2.state.borrow_mut() = next.borrow().clone();
                    (me2.changed)(&next.borrow());
                }
            });
        });
    }

    pub fn set_volume(&self, value: f64) {
        let Some(s) = self.state.borrow().current().cloned() else { return };
        if let Some(c) = self.ctx.borrow().as_ref() {
            let mut v = ChannelVolumes::default();
            v.set(s.channels.max(1), Volume((Volume::NORMAL.0 as f64 * value.clamp(0.0, 1.0)).round() as u32));
            c.introspect().set_sink_volume_by_name(&s.name, &v, None);
            if s.muted && value > 0.0 {
                c.introspect().set_sink_mute_by_name(&s.name, false, None);
            }
        }
    }

    pub fn toggle_mute(&self) {
        let Some(s) = self.state.borrow().current().cloned() else { return };
        if let Some(c) = self.ctx.borrow().as_ref() {
            c.introspect().set_sink_mute_by_name(&s.name, !s.muted, None);
        }
    }

    pub fn toggle_mic(&self) {
        let st = self.state.borrow();
        if let (Some(m), Some(c)) = (st.mic, self.ctx.borrow().as_ref()) {
            c.introspect().set_source_mute_by_name(&st.source, !m, None);
        }
    }

    pub fn set_default(self: &Rc<Self>, name: &str) {
        if let Some(c) = self.ctx.borrow_mut().as_mut() {
            let me = Rc::downgrade(self);
            c.set_default_sink(name, move |_| {
                if let Some(me) = me.upgrade() {
                    me.refresh_soon();
                }
            });
        }
    }

    pub fn set_default_source(self: &Rc<Self>, name: &str) {
        if let Some(c) = self.ctx.borrow_mut().as_mut() {
            let me = Rc::downgrade(self);
            c.set_default_source(name, move |_| {
                if let Some(me) = me.upgrade() {
                    me.refresh_soon();
                }
            });
        }
    }
}
