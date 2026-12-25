//! Resolução, taxa e escala dos monitores, pelo protocolo wlr-output-management.
//!
//! Cada chamada abre uma conexão, faz o pedido e termina: nada fica rodando. Chame fora da interface.
//! A escolha é guardada por monitor no `wind.conf` e volta quando ele é ligado.

use crate::config;
use std::collections::HashMap;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1,
    zwlr_output_configuration_v1::{self as configuration, ZwlrOutputConfigurationV1},
    zwlr_output_head_v1::{self as head, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self as manager, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::{self as mode, ZwlrOutputModeV1},
};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Mode {
    pub w: i32,
    pub h: i32,
    /// Em milésimos de Hz.
    pub refresh: i32,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Monitor {
    /// Conector: DP-1, eDP-1...
    pub name: String,
    /// Marca, modelo e número de série, ou o conector quando o monitor não diz.
    pub key: String,
    pub title: String,
    pub enabled: bool,
    pub modes: Vec<Mode>,
    pub mode: Mode,
    pub scale: f64,
    x: i32,
    turned: bool,
}

/// O que mudar em um monitor.
#[derive(Clone, PartialEq, Debug)]
pub struct Wish {
    pub key: String,
    pub mode: Mode,
    pub scale: f64,
}

#[derive(Default)]
struct Head {
    name: String,
    description: String,
    make: String,
    model: String,
    serial: String,
    enabled: bool,
    modes: Vec<ZwlrOutputModeV1>,
    current: Option<ZwlrOutputModeV1>,
    x: i32,
    turned: bool,
    scale: f64,
}

#[derive(Default)]
struct State {
    heads: Vec<(ZwlrOutputHeadV1, Head)>,
    modes: HashMap<u32, Mode>,
    serial: Option<u32>,
    answer: Option<Answer>,
}

#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Done,
    Refused,
    /// Os monitores mudaram no meio do pedido.
    Stale,
}

struct Session {
    queue: EventQueue<State>,
    state: State,
    manager: ZwlrOutputManagerV1,
}

impl Session {
    fn open() -> Result<Self, String> {
        let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let manager = globals.bind(&queue.handle(), 1..=4, ()).map_err(|_| "este compositor não deixa mudar os monitores")?;
        let mut state = State::default();
        while state.serial.is_none() {
            queue.blocking_dispatch(&mut state).map_err(|e| e.to_string())?;
        }
        Ok(Session { queue, state, manager })
    }

    fn monitors(&self) -> Vec<Monitor> {
        let of = |m: &ZwlrOutputModeV1| self.state.modes.get(&m.id().protocol_id()).copied().unwrap_or_default();
        let mut out: Vec<Monitor> = self
            .state
            .heads
            .iter()
            .map(|(_, h)| {
                let mut modes: Vec<Mode> = h.modes.iter().map(of).filter(|m| m.w > 0).collect();
                modes.sort_by_key(|m| std::cmp::Reverse((m.w as i64 * m.h as i64, m.w, m.refresh)));
                modes.dedup();
                Monitor {
                    name: h.name.clone(),
                    key: key(&h.name, &h.make, &h.model, &h.serial),
                    title: title(&h.name, &h.make, &h.model, &h.description),
                    enabled: h.enabled,
                    mode: h.current.as_ref().map(of).unwrap_or_default(),
                    modes,
                    scale: if h.scale > 0.0 { h.scale } else { 1.0 },
                    x: h.x,
                    turned: h.turned,
                }
            })
            .collect();
        out.sort_by_key(|m| (m.x, m.name.clone()));
        out
    }

    fn apply(&mut self, wishes: &[Wish]) -> Result<Answer, String> {
        let qh = self.queue.handle();
        let mut all = self.monitors();
        for w in wishes {
            if let Some(m) = all.iter_mut().find(|m| m.key == w.key && m.enabled) {
                (m.mode, m.scale) = (w.mode, w.scale);
            }
        }
        // Com mais de um, encosta cada um no seguinte: mudar o tamanho deixaria buraco ou sobreposição.
        let places = places(&all);
        let several = all.iter().filter(|m| m.enabled).count() > 1;
        let c = self.manager.create_configuration(self.state.serial.unwrap_or(0), &qh, ());
        for (proxy, h) in &self.state.heads {
            let Some((m, x)) = all.iter().zip(&places).find(|(m, _)| m.name == h.name) else { continue };
            if !m.enabled {
                c.disable_head(proxy);
                continue;
            }
            let set = c.enable_head(proxy, &qh, ());
            if let Some(p) = h.modes.iter().find(|p| self.state.modes.get(&p.id().protocol_id()) == Some(&m.mode)) {
                set.set_mode(p);
            }
            set.set_scale(m.scale);
            if several {
                set.set_position(*x, 0);
            }
        }
        c.apply();
        self.state.answer = None;
        while self.state.answer.is_none() {
            self.queue.blocking_dispatch(&mut self.state).map_err(|e| e.to_string())?;
        }
        c.destroy();
        Ok(self.state.answer.unwrap_or(Answer::Refused))
    }
}

/// Posição horizontal de cada monitor, da esquerda para a direita.
fn places(all: &[Monitor]) -> Vec<i32> {
    let mut x = 0;
    all.iter()
        .map(|m| {
            let here = x;
            if m.enabled {
                let w = if m.turned { m.mode.h } else { m.mode.w };
                x += (w as f64 / m.scale).round() as i32;
            }
            here
        })
        .collect()
}

/// Nome estável do monitor para guardar no arquivo.
fn key(name: &str, make: &str, model: &str, serial: &str) -> String {
    let known: Vec<&str> = [make, model, serial].into_iter().map(str::trim).filter(|s| !s.is_empty() && *s != "Unknown").collect();
    let text = if known.is_empty() { name.to_string() } else { known.join(" ") };
    text.chars().map(|c| if c.is_control() || "[]".contains(c) { ' ' } else { c }).collect()
}

fn title(name: &str, make: &str, model: &str, description: &str) -> String {
    if ["eDP", "LVDS", "DSI"].iter().any(|k| name.starts_with(k)) {
        return "Tela do notebook".into();
    }
    // "Samsung Electric Company" é só "Samsung" para quem lê.
    let maker = make.split_whitespace().next().unwrap_or_default();
    match model.trim() {
        "" if description.is_empty() => name.into(),
        "" => description.into(),
        m if maker.is_empty() || maker == "Unknown" || m.to_lowercase().starts_with(&maker.to_lowercase()) => m.into(),
        m => format!("{maker} {m}"),
    }
}

pub fn list() -> Result<Vec<Monitor>, String> {
    Ok(Session::open()?.monitors())
}

pub fn apply(wishes: &[Wish]) -> Result<(), String> {
    for _ in 0..4 {
        match Session::open()?.apply(wishes)? {
            Answer::Done => return Ok(()),
            Answer::Refused => return Err("O monitor não aceitou.".into()),
            Answer::Stale => std::thread::sleep(std::time::Duration::from_millis(150)),
        }
    }
    Err("Os monitores estão mudando. Tente de novo.".into())
}

fn group(key: &str) -> String {
    format!("monitor {key}")
}

pub fn remember(w: &Wish) {
    config::save(&group(&w.key), "modo", &format!("{}x{}@{}", w.mode.w, w.mode.h, w.mode.refresh));
    config::save(&group(&w.key), "escala", &w.scale.to_string());
}

/// Volta para o que a pessoa escolheu em cada monitor ligado, se estiver diferente.
pub fn restore() {
    let saved = |k: &str| {
        let (mode, scale) = (config::text(&group(k), "modo"), config::text(&group(k), "escala"));
        (mode.as_deref().and_then(parse), scale.and_then(|s| s.parse::<f64>().ok()).filter(|s| (0.5..=4.0).contains(s)))
    };
    let Ok(all) = list() else { return };
    let wishes: Vec<Wish> = all
        .iter()
        .filter(|m| m.enabled)
        .filter_map(|m| {
            let (mode, scale) = saved(&m.key);
            let mode = mode.filter(|x| m.modes.contains(x)).unwrap_or(m.mode);
            let w = Wish { key: m.key.clone(), mode, scale: scale.unwrap_or(m.scale) };
            (w.mode != m.mode || (w.scale - m.scale).abs() > 0.01).then_some(w)
        })
        .collect();
    if !wishes.is_empty()
        && let Err(e) = apply(&wishes)
    {
        eprintln!("wind-shell: monitores: {e}");
    }
}

/// "1920x1080@143981".
fn parse(s: &str) -> Option<Mode> {
    let (size, refresh) = s.split_once('@')?;
    let (w, h) = size.split_once('x')?;
    Some(Mode { w: w.parse().ok()?, h: h.parse().ok()?, refresh: refresh.parse().ok()? })
}

impl Dispatch<ZwlrOutputManagerV1, ()> for State {
    fn event(st: &mut Self, _: &ZwlrOutputManagerV1, ev: manager::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            manager::Event::Head { head } => st.heads.push((head, Head::default())),
            manager::Event::Done { serial } => st.serial = Some(serial),
            _ => {}
        }
    }
    event_created_child!(State, ZwlrOutputManagerV1, [manager::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ())]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for State {
    fn event(st: &mut Self, p: &ZwlrOutputHeadV1, ev: head::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let head::Event::Finished = ev {
            return st.heads.retain(|(h, _)| h != p);
        }
        let Some((_, h)) = st.heads.iter_mut().find(|(h, _)| h == p) else { return };
        match ev {
            head::Event::Name { name } => h.name = name,
            head::Event::Description { description } => h.description = description,
            head::Event::Make { make } => h.make = make,
            head::Event::Model { model } => h.model = model,
            head::Event::SerialNumber { serial_number } => h.serial = serial_number,
            head::Event::Enabled { enabled } => h.enabled = enabled != 0,
            head::Event::Mode { mode } => h.modes.push(mode),
            head::Event::CurrentMode { mode } => h.current = Some(mode),
            head::Event::Position { x, .. } => h.x = x,
            head::Event::Transform { transform: WEnum::Value(t) } => {
                use wayland_client::protocol::wl_output::Transform as T;
                h.turned = matches!(t, T::_90 | T::_270 | T::Flipped90 | T::Flipped270);
            }
            head::Event::Scale { scale } => h.scale = scale,
            _ => {}
        }
    }
    event_created_child!(State, ZwlrOutputHeadV1, [head::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ())]);
}

impl Dispatch<ZwlrOutputModeV1, ()> for State {
    fn event(st: &mut Self, p: &ZwlrOutputModeV1, ev: mode::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let m = st.modes.entry(p.id().protocol_id()).or_default();
        match ev {
            mode::Event::Size { width, height } => (m.w, m.h) = (width, height),
            mode::Event::Refresh { refresh } => m.refresh = refresh,
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for State {
    fn event(st: &mut Self, _: &ZwlrOutputConfigurationV1, ev: configuration::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        st.answer = Some(match ev {
            configuration::Event::Succeeded => Answer::Done,
            configuration::Event::Failed => Answer::Refused,
            _ => Answer::Stale,
        });
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ZwlrOutputConfigurationHeadV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomes_dos_monitores() {
        assert_eq!(key("DP-1", "Samsung Electric Company", "LS24", "H4ZR"), "Samsung Electric Company LS24 H4ZR");
        assert_eq!(key("HDMI-A-1", "Unknown", "", ""), "HDMI-A-1");
        assert_eq!(title("eDP-1", "AUO", "0x61ED", ""), "Tela do notebook");
        assert_eq!(title("DP-1", "Samsung Electric Company", "LS24AG32x", ""), "Samsung LS24AG32x");
        assert_eq!(title("DP-1", "AOC", "AOC 24G2", ""), "AOC 24G2");
        assert_eq!(title("DP-1", "", "", ""), "DP-1");
    }

    #[test]
    fn um_monitor_encosta_no_outro() {
        let m = |w, h, scale, turned| Monitor { enabled: true, mode: Mode { w, h, refresh: 60_000 }, scale, turned, ..Default::default() };
        assert_eq!(places(&[m(2560, 1440, 1.25, false), m(1920, 1080, 1.0, true), m(1920, 1080, 1.0, false)]), [0, 2048, 3128]);
    }

    #[test]
    fn modo_guardado() {
        assert_eq!(parse("1920x1080@143981"), Some(Mode { w: 1920, h: 1080, refresh: 143_981 }));
        assert_eq!(parse("1920x1080"), None);
    }
}
