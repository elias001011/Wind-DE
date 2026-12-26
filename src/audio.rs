//! Som pelo PipeWire (interface compatível com PulseAudio).
//! A conexão fica aberta sem consultar nada: o PipeWire avisa quando algo muda.

use crate::i18n::tr;
use libpulse_binding as pulse;
use libpulse_glib_binding::Mainloop;
use pulse::callbacks::ListResult;
use pulse::context::subscribe::InterestMaskSet;
use pulse::context::{Context, FlagSet, State as Link};
use pulse::def::BufferAttr;
use pulse::proplist::{Proplist, properties};
use pulse::sample::{Format, Spec};
use pulse::stream::{FlagSet as StreamFlags, PeekResult, SeekMode, State as Flow, Stream as Pipe};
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

/// Saída de mentira que junta o som do computador e o microfone durante uma gravação.
const MIXER: &str = "wind-gravacao";
pub const MIX: &str = "wind-gravacao.monitor";

/// Uma mistura em uso. Precisa ser fechada com `close`.
pub struct Mix {
    ctx: Context,
    modules: Vec<u32>,
    // Vai embora depois da conexão.
    _main: Mainloop,
}

impl Mix {
    pub async fn new() -> Option<Self> {
        let main = Mainloop::new(None)?;
        let mut ctx = Context::new(&main, "Wind")?;
        ctx.connect(None, FlagSet::NOAUTOSPAWN, None).ok()?;
        for _ in 0..100 {
            match ctx.get_state() {
                Link::Ready => break,
                Link::Failed | Link::Terminated => return None,
                _ => gtk::glib::timeout_future(std::time::Duration::from_millis(20)).await,
            }
        }
        let mut me = Mix { ctx, modules: Vec::new(), _main: main };
        me.sweep().await;
        // A mistura não entende os apelidos dos aparelhos padrão: precisa dos nomes.
        let (tx, rx) = async_channel::bounded(1);
        me.ctx.introspect().get_server_info(move |s| {
            let name = |n: &Option<std::borrow::Cow<str>>| n.as_deref().unwrap_or_default().to_string();
            let _ = tx.try_send((name(&s.default_sink_name), name(&s.default_source_name)));
        });
        let (out, mic) = gtk::glib::future_with_timeout(std::time::Duration::from_secs(2), rx.recv()).await.ok()?.ok()?;
        let back = "latency_msec=30 source_dont_move=false";
        for (name, args) in [
            ("module-null-sink", format!("sink_name={MIXER} sink_properties=device.description=Wind")),
            ("module-loopback", format!("source={out}.monitor sink={MIXER} {back}")),
            ("module-loopback", format!("source={mic} sink={MIXER} {back}")),
        ] {
            let (tx, rx) = async_channel::bounded(1);
            me.ctx.introspect().load_module(name, &args, move |id| {
                let _ = tx.try_send(id);
            });
            // O PulseAudio responde com o maior número quando não conseguiu.
            match gtk::glib::future_with_timeout(std::time::Duration::from_secs(2), rx.recv()).await {
                Ok(Ok(id)) if id != u32::MAX => me.modules.push(id),
                _ => {
                    me.close().await;
                    return None;
                }
            }
        }
        Some(me)
    }

    /// Desfaz a mistura e espera a resposta: fechar a conexão antes perderia os pedidos.
    pub async fn close(mut self) {
        for id in std::mem::take(&mut self.modules).into_iter().rev() {
            self.unload(id).await;
        }
        self.ctx.disconnect();
    }

    async fn unload(&self, id: u32) {
        let (tx, rx) = async_channel::bounded(1);
        self.ctx.introspect().unload_module(id, move |_| {
            let _ = tx.try_send(());
        });
        let _ = gtk::glib::future_with_timeout(std::time::Duration::from_secs(1), rx.recv()).await;
    }

    /// O que sobrou de uma sessão que caiu no meio de uma gravação.
    async fn sweep(&self) {
        let (tx, rx) = async_channel::unbounded();
        self.ctx.introspect().get_module_info_list(move |r| match r {
            ListResult::Item(m) if m.argument.as_deref().is_some_and(|a| a.contains(MIXER)) => {
                let _ = tx.try_send(Some(m.index));
            }
            ListResult::Item(_) => {}
            _ => {
                let _ = tx.try_send(None);
            }
        });
        while let Ok(Ok(Some(id))) = gtk::glib::future_with_timeout(std::time::Duration::from_secs(1), rx.recv()).await {
            self.unload(id).await;
        }
    }
}

/// Um aplicativo tocando alguma coisa.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Playing {
    pub index: u32,
    pub name: String,
    /// Nome do programa, para achar o ícone.
    pub program: String,
    pub volume: f64,
    pub muted: bool,
    channels: u8,
}

#[derive(Clone, Default, Debug)]
pub struct State {
    pub sinks: Vec<Sink>,
    pub mic: Option<bool>,
    /// Microfones: nome, descrição e se é o que está em uso.
    pub sources: Vec<(String, String, bool)>,
    source: String,
    /// Volume do microfone em uso e quantos canais ele tem.
    pub mic_volume: f64,
    mic_channels: u8,
    /// Só preenchido na página Som.
    pub playing: Vec<Playing>,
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
    /// Acompanha também o volume de cada aplicativo.
    mixer: bool,
    /// Som de teste ou medidor do microfone em andamento.
    pipe: RefCell<Option<Pipe>>,
}

impl Audio {
    pub fn new(mixer: bool, changed: impl Fn(&State) + 'static) -> Rc<Self> {
        Rc::new(Audio {
            ctx: RefCell::default(),
            main: RefCell::default(),
            state: RefCell::default(),
            pending: Cell::new(false),
            tries: Cell::new(0),
            changed: Rc::new(changed),
            mixer,
            pipe: RefCell::default(),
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
        self.close_pipe();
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
                    let more = if self.mixer { InterestMaskSet::SINK_INPUT } else { InterestMaskSet::NULL };
                    c.subscribe(InterestMaskSet::SINK | InterestMaskSet::SOURCE | InterestMaskSet::SERVER | more, |_| {});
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
                        n.mic_volume = share(s.volume.avg());
                        n.mic_channels = s.volume.len();
                    }
                    n.sources.push((name.clone(), label, name == source));
                }
            });
            if me.mixer {
                let n = next.clone();
                c.introspect().get_sink_input_info_list(move |r| {
                    // Avisos curtos do sistema não têm volume próprio.
                    // O teste de som da própria página também não entra.
                    if let ListResult::Item(s) = r
                        && s.has_volume
                        && s.proplist.get_str(properties::APPLICATION_PROCESS_ID) != Some(std::process::id().to_string())
                    {
                        let of = |k: &str| s.proplist.get_str(k).filter(|t| !t.is_empty());
                        let program =
                            of(properties::APPLICATION_PROCESS_BINARY).or_else(|| of(properties::APPLICATION_ID)).unwrap_or_default();
                        let name = of(properties::APPLICATION_NAME).or_else(|| s.name.as_deref().map(String::from));
                        n.borrow_mut().playing.push(Playing {
                            index: s.index,
                            name: name.unwrap_or_else(|| tr("Aplicativo").into()),
                            program,
                            volume: share(s.volume.avg()),
                            muted: s.mute,
                            channels: s.volume.len(),
                        });
                    }
                });
            }
            let me2 = me.clone();
            c.introspect().get_sink_info_list(move |r| match r {
                ListResult::Item(s) => {
                    let name = s.name.as_deref().unwrap_or_default().to_string();
                    // Saídas de mentira: a que o PipeWire cria quando não há nenhuma, e a de uma gravação.
                    if name == "auto_null" || name == MIXER {
                        return;
                    }
                    next.borrow_mut().sinks.push(Sink {
                        label: s.description.as_deref().unwrap_or(&name).to_string(),
                        volume: share(s.volume.avg()),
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
            c.introspect().set_sink_volume_by_name(&s.name, &even(s.channels, value), None);
            if s.muted && value > 0.0 {
                c.introspect().set_sink_mute_by_name(&s.name, false, None);
            }
        }
    }

    pub fn set_mic_volume(&self, value: f64) {
        let st = self.state.borrow();
        if let Some(c) = self.ctx.borrow().as_ref() {
            c.introspect().set_source_volume_by_name(&st.source, &even(st.mic_channels, value), None);
            if st.mic == Some(true) && value > 0.0 {
                c.introspect().set_source_mute_by_name(&st.source, false, None);
            }
        }
    }

    pub fn set_playing_volume(&self, index: u32, value: f64) {
        let Some(p) = self.state.borrow().playing.iter().find(|p| p.index == index).cloned() else { return };
        if let Some(c) = self.ctx.borrow().as_ref() {
            c.introspect().set_sink_input_volume(index, &even(p.channels, value), None);
            if p.muted && value > 0.0 {
                c.introspect().set_sink_input_mute(index, false, None);
            }
        }
    }

    /// Fecha o som de teste ou o medidor.
    pub fn quiet(self: &Rc<Self>) {
        if !self.close_pipe() {
            // Ainda estava abrindo, e assim ele não aceita fechar: cai a conexão inteira, para o microfone não ficar ligado.
            self.disconnect();
            self.connect();
        }
    }

    fn close_pipe(&self) -> bool {
        let Some(mut p) = self.pipe.take() else { return true };
        p.set_state_callback(None);
        p.set_read_callback(None);
        p.disconnect().is_ok()
    }

    fn pipe(self: &Rc<Self>, name: &str, spec: &Spec) -> Option<Pipe> {
        self.quiet();
        let mut props = Proplist::new()?;
        // O sistema trata como som passageiro: não entra na lista de aplicativos nem guarda volume.
        props.set_str(properties::MEDIA_ROLE, "test").ok()?;
        Pipe::new_with_proplist(self.ctx.borrow_mut().as_mut()?, name, spec, None, &mut props)
    }

    /// Um toque curto na caixa esquerda e outro na direita.
    pub fn test(self: &Rc<Self>) {
        const RATE: u32 = 48_000;
        let Some(mut p) = self.pipe(tr("Teste de som"), &Spec { format: Format::S16le, rate: RATE, channels: 2 }) else { return };
        let me = Rc::downgrade(self);
        p.set_state_callback(Some(Box::new(move || {
            let me = me.clone();
            gtk::glib::idle_add_local_once(move || {
                let Some(me) = me.upgrade() else { return };
                if let Some(p) = me.pipe.borrow_mut().as_mut()
                    && p.get_state() == Flow::Ready
                {
                    p.set_state_callback(None);
                    let _ = p.write_copy(&chime(RATE), 0, SeekMode::Relative);
                    p.drain(None);
                }
            });
        })));
        if p.connect_playback(None, None, StreamFlags::NOFLAGS, None, None).is_ok() {
            *self.pipe.borrow_mut() = Some(p);
            let me = Rc::downgrade(self);
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(2500), move || {
                if let Some(me) = me.upgrade() {
                    me.quiet();
                }
            });
        }
    }

    /// Chama `f` com o volume que o microfone está captando, de 0 a 1, até `quiet`.
    pub fn meter(self: &Rc<Self>, f: impl Fn(f64) + 'static) {
        // O servidor manda só o pico de cada pedaço: 20 números por segundo.
        let Some(mut p) = self.pipe(tr("Nível do microfone"), &Spec { format: Format::F32le, rate: 20, channels: 1 }) else { return };
        let me = Rc::downgrade(self);
        p.set_read_callback(Some(Box::new(move |_| {
            let Some(me) = me.upgrade() else { return };
            let Ok(mut pipe) = me.pipe.try_borrow_mut() else { return };
            let Some(p) = pipe.as_mut() else { return };
            let mut top: Option<f32> = None;
            while p.readable_size().is_some_and(|n| n > 0) {
                if let Ok(PeekResult::Data(d)) = p.peek() {
                    let all = d.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]).abs());
                    top = Some(all.fold(top.unwrap_or(0.0), f32::max));
                }
                if p.discard().is_err() {
                    break;
                }
            }
            drop(pipe);
            if let Some(v) = top.filter(|v| v.is_finite()) {
                f(v.min(1.0) as f64);
            }
        })));
        let attr = BufferAttr { maxlength: u32::MAX, tlength: u32::MAX, prebuf: u32::MAX, minreq: u32::MAX, fragsize: 4 };
        let flags = StreamFlags::PEAK_DETECT | StreamFlags::ADJUST_LATENCY | StreamFlags::DONT_INHIBIT_AUTO_SUSPEND;
        if p.connect_record(None, Some(&attr), flags).is_ok() {
            *self.pipe.borrow_mut() = Some(p);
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

fn share(v: Volume) -> f64 {
    v.0 as f64 / Volume::NORMAL.0 as f64
}

/// O mesmo volume em todos os canais, até 100%.
fn even(channels: u8, value: f64) -> ChannelVolumes {
    let mut v = ChannelVolumes::default();
    v.set(channels.max(1), Volume((Volume::NORMAL.0 as f64 * value.clamp(0.0, 1.0)).round() as u32));
    v
}

/// Dois toques, um em cada lado, que começam e terminam suaves para não estalar.
fn chime(rate: u32) -> Vec<u8> {
    let n = rate as usize * 6 / 10;
    let mut out = Vec::with_capacity(n * 8);
    for (side, note) in [(0, 523.25f32), (1, 659.25)] {
        for i in 0..n {
            let t = i as f32 / rate as f32;
            let fade = (t * 80.0).min(1.0) * (-6.0 * t).exp();
            let v = ((t * note * std::f32::consts::TAU).sin() * fade * 0.35 * i16::MAX as f32) as i16;
            for s in 0..2 {
                out.extend((if s == side { v } else { 0 }).to_le_bytes());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toque_de_um_lado_por_vez() {
        let s: Vec<i16> = chime(8000).chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let (first, second) = s.split_at(s.len() / 2);
        assert!(first.iter().skip(1).step_by(2).all(|v| *v == 0) && first.iter().any(|v| *v > 5000));
        assert!(second.iter().step_by(2).all(|v| *v == 0) && second.iter().any(|v| *v > 5000));
    }
}
