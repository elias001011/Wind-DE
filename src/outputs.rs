//! Resolução, taxa e escala dos monitores, pelo protocolo wlr-output-management.
//!
//! Cada chamada abre uma conexão, faz o pedido e termina: nada fica rodando. Chame fora da interface.
//! A escolha é guardada por monitor no `wind.conf` e volta quando ele é ligado.

use crate::config;
use crate::i18n::tr;
use std::collections::HashMap;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_output::Transform;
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
    /// Chave anterior quando não havia número de série. Só serve de migração
    /// se for possível identificar um único monitor com ela.
    legacy_key: Option<String>,
    pub title: String,
    pub enabled: bool,
    pub modes: Vec<Mode>,
    pub mode: Mode,
    pub scale: f64,
    pub turn: Turn,
    x: i32,
}

impl Monitor {
    /// Como ele está agora, para mudar só uma coisa.
    pub fn wish(&self) -> Wish {
        Wish { key: self.key.clone(), mode: self.mode, scale: self.scale, turn: self.turn, on: self.enabled }
    }
}

/// O monitor foi girado?
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Turn {
    #[default]
    No,
    Left,
    Right,
    Over,
}

impl Turn {
    pub const ALL: [(Turn, &str, &str); 4] = [
        (Turn::No, "normal", "Normal"),
        (Turn::Left, "esquerda", "Em pé, girado para a esquerda"),
        (Turn::Right, "direita", "Em pé, girado para a direita"),
        (Turn::Over, "invertido", "De cabeça para baixo"),
    ];

    fn from(t: Transform) -> Self {
        match t {
            Transform::_90 | Transform::Flipped90 => Turn::Left,
            Transform::_270 | Transform::Flipped270 => Turn::Right,
            Transform::_180 | Transform::Flipped180 => Turn::Over,
            _ => Turn::No,
        }
    }

    fn to(self) -> Transform {
        match self {
            Turn::No => Transform::Normal,
            Turn::Left => Transform::_90,
            Turn::Right => Transform::_270,
            Turn::Over => Transform::_180,
        }
    }

    fn sideways(self) -> bool {
        matches!(self, Turn::Left | Turn::Right)
    }
}

/// O que mudar em um monitor.
#[derive(Clone, PartialEq, Debug)]
pub struct Wish {
    pub key: String,
    pub mode: Mode,
    pub scale: f64,
    pub turn: Turn,
    pub on: bool,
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
    turn: Turn,
    scale: f64,
}

#[derive(Default)]
struct State {
    heads: Vec<(ZwlrOutputHeadV1, Head)>,
    modes: HashMap<u32, Mode>,
    /// O modo que cada monitor prefere.
    best: Vec<u32>,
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
        let manager = globals.bind(&queue.handle(), 1..=4, ()).map_err(|_| tr("este compositor não deixa mudar os monitores"))?;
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
                // Desligado, ele não tem modo em uso: vale o que ele prefere, ou o maior.
                let best = h.modes.iter().find(|m| self.state.best.contains(&m.id().protocol_id())).map(of).or(modes.first().copied());
                let old_key = old_key(&h.name, &h.make, &h.model, &h.serial);
                let stable = key(&h.name, &h.make, &h.model, &h.serial);
                Monitor {
                    name: h.name.clone(),
                    legacy_key: (stable != old_key).then_some(old_key),
                    key: stable,
                    title: title(&h.name, &h.make, &h.model, &h.description),
                    enabled: h.enabled,
                    mode: h.current.as_ref().filter(|_| h.enabled).map(of).or(best).unwrap_or_default(),
                    modes,
                    scale: if h.scale > 0.0 { h.scale } else { 1.0 },
                    x: h.x,
                    turn: h.turn,
                }
            })
            .collect();
        out.sort_by_key(|m| (!m.enabled, m.x, m.name.clone()));
        out
    }

    fn apply(&mut self, wishes: &[Wish], order: &[String]) -> Result<Answer, String> {
        let qh = self.queue.handle();
        let mut all = self.monitors();
        for w in wishes {
            if let Some(m) = all.iter_mut().find(|m| m.key == w.key) {
                (m.mode, m.scale, m.turn, m.enabled) = (w.mode, w.scale, w.turn, w.on);
            }
        }
        if !all.iter().any(|m| m.enabled) {
            return Err(tr("Pelo menos um monitor precisa ficar ligado.").into());
        }
        sort(&mut all, order);
        // Com mais de um, encosta cada um no seguinte: mudar o tamanho deixaria buraco ou sobreposição.
        let places = places(&all);
        let several = all.len() > 1;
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
            set.set_transform(m.turn.to());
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

/// Põe na ordem escolhida. Os que não estão nela ficam depois, como estavam.
fn sort(all: &mut [Monitor], order: &[String]) {
    all.sort_by_key(|m| order.iter().position(|k| *k == m.key).unwrap_or(usize::MAX));
}

/// Posição horizontal de cada monitor, da esquerda para a direita.
fn places(all: &[Monitor]) -> Vec<i32> {
    let mut x = 0;
    all.iter()
        .map(|m| {
            let here = x;
            if m.enabled {
                let w = if m.turn.sideways() { m.mode.h } else { m.mode.w };
                x += (w as f64 / m.scale).round() as i32;
            }
            here
        })
        .collect()
}

/// Nome estável do monitor para guardar no arquivo.
fn old_key(name: &str, make: &str, model: &str, serial: &str) -> String {
    let known: Vec<&str> = [make, model, serial].into_iter().map(str::trim).filter(|s| !s.is_empty() && *s != "Unknown").collect();
    let text = if known.is_empty() { name.to_string() } else { known.join(" ") };
    text.chars().map(|c| if c.is_control() || "[]".contains(c) { ' ' } else { c }).collect()
}

fn key(name: &str, make: &str, model: &str, serial: &str) -> String {
    let base = old_key(name, make, model, serial);
    let serial = serial.trim();
    let absent = serial.is_empty() || serial.eq_ignore_ascii_case("Unknown") || serial.chars().all(|c| c == '0');
    if absent && base != name { format!("{base} ({})", old_key(name, "", "", "")) } else { base }
}

fn unique_legacy<'a>(monitor: &'a Monitor, all: &[Monitor]) -> Option<&'a str> {
    let old = monitor.legacy_key.as_deref()?;
    (all.iter().filter(|m| m.legacy_key.as_deref() == Some(old)).count() == 1).then_some(old)
}

fn title(name: &str, make: &str, model: &str, description: &str) -> String {
    if ["eDP", "LVDS", "DSI"].iter().any(|k| name.starts_with(k)) {
        return tr("Tela do notebook").into();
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

/// `order` são as chaves dos monitores, da esquerda para a direita.
pub fn apply(wishes: &[Wish], order: &[String]) -> Result<(), String> {
    for _ in 0..4 {
        match Session::open()?.apply(wishes, order)? {
            Answer::Done => return Ok(()),
            Answer::Refused => return Err(tr("O monitor não aceitou.").into()),
            Answer::Stale => std::thread::sleep(std::time::Duration::from_millis(150)),
        }
    }
    Err(tr("Os monitores estão mudando. Tente de novo.").into())
}

fn group(key: &str) -> String {
    format!("monitor {key}")
}

pub fn remember(w: &Wish) {
    config::save(&group(&w.key), "modo", &format!("{}x{}@{}", w.mode.w, w.mode.h, w.mode.refresh));
    config::save(&group(&w.key), "escala", &w.scale.to_string());
    config::save(&group(&w.key), "giro", Turn::ALL.iter().find(|t| t.0 == w.turn).map_or("normal", |t| t.1));
    config::save(&group(&w.key), "ligado", if w.on { "true" } else { "false" });
}

pub fn remember_order(order: &[String]) {
    // A chave pode ter ponto e vírgula; aqui eles separam os monitores.
    config::save("monitores", "ordem", &order.iter().map(|k| k.replace(';', ",") + ";").collect::<String>());
}

fn saved_order() -> Vec<String> {
    config::text("monitores", "ordem").map(|t| t.split(';').filter(|k| !k.is_empty()).map(String::from).collect()).unwrap_or_default()
}

/// Volta para o que a pessoa escolheu em cada monitor ligado, se estiver diferente.
pub fn restore() {
    let Ok(all) = list() else { return };
    let mut wishes: Vec<Wish> = all
        .iter()
        .map(|m| {
            let text =
                |k: &str| config::text(&group(&m.key), k).or_else(|| unique_legacy(m, &all).and_then(|old| config::text(&group(old), k)));
            let mut w = m.wish();
            if let Some(mode) = text("modo").as_deref().and_then(parse).filter(|x| m.modes.contains(x)) {
                w.mode = mode;
            }
            if let Some(scale) = text("escala").and_then(|s| s.parse::<f64>().ok()).filter(|s| (0.5..=4.0).contains(s)) {
                w.scale = scale;
            }
            if let Some(turn) = text("giro").and_then(|t| Turn::ALL.iter().find(|x| x.1 == t)) {
                w.turn = turn.0;
            }
            w.on = text("ligado").map_or(m.enabled, |t| t != "false");
            w
        })
        .collect();
    // O outro monitor saiu e sobrou só o que estava desligado: ele acende.
    if !wishes.iter().any(|w| w.on) {
        wishes.iter_mut().for_each(|w| w.on = true);
    }
    let order: Vec<String> = saved_order()
        .into_iter()
        .map(|old| all.iter().find(|m| unique_legacy(m, &all) == Some(old.as_str())).map_or(old, |m| m.key.clone()))
        .collect();
    let mut sorted = all.clone();
    sort(&mut sorted, &order);
    let same = |w: &Wish, m: &Monitor| {
        let now = m.wish();
        w.on == now.on && (!w.on || (w.mode == now.mode && w.turn == now.turn && (w.scale - now.scale).abs() <= 0.01))
    };
    if (wishes.iter().zip(&all).any(|(w, m)| !same(w, m)) || sorted != all)
        && let Err(e) = apply(&wishes, &order)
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
            head::Event::Transform { transform: WEnum::Value(t) } => h.turn = Turn::from(t),
            head::Event::Scale { scale } => h.scale = scale,
            _ => {}
        }
    }
    event_created_child!(State, ZwlrOutputHeadV1, [head::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ())]);
}

impl Dispatch<ZwlrOutputModeV1, ()> for State {
    fn event(st: &mut Self, p: &ZwlrOutputModeV1, ev: mode::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let id = p.id().protocol_id();
        let m = st.modes.entry(id).or_default();
        match ev {
            mode::Event::Preferred => st.best.push(id),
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
        assert_ne!(key("DP-1", "AOC", "24G2", ""), key("DP-2", "AOC", "24G2", ""));
        assert_ne!(key("DP-1", "AOC", "24G2", "0"), key("DP-2", "AOC", "24G2", "0"));
        assert_eq!(title("eDP-1", "AUO", "0x61ED", ""), "Tela do notebook");
        assert_eq!(title("DP-1", "Samsung Electric Company", "LS24AG32x", ""), "Samsung LS24AG32x");
        assert_eq!(title("DP-1", "AOC", "AOC 24G2", ""), "AOC 24G2");
        assert_eq!(title("DP-1", "", "", ""), "DP-1");
    }

    #[test]
    fn ambiguous_old_display_preferences_are_not_reused() {
        let m = |name: &str| Monitor {
            name: name.into(),
            key: key(name, "AOC", "24G2", ""),
            legacy_key: Some("AOC 24G2".into()),
            ..Default::default()
        };
        let all = [m("DP-1"), m("DP-2")];
        assert_eq!(unique_legacy(&all[0], &all), None);
        assert_eq!(unique_legacy(&all[0], &all[..1]), Some("AOC 24G2"));
    }

    #[test]
    fn um_monitor_encosta_no_outro() {
        let m = |w, h, scale, turn| Monitor { enabled: true, mode: Mode { w, h, refresh: 60_000 }, scale, turn, ..Default::default() };
        assert_eq!(
            places(&[m(2560, 1440, 1.25, Turn::No), m(1920, 1080, 1.0, Turn::Left), m(1920, 1080, 1.0, Turn::Over)]),
            [0, 2048, 3128]
        );
    }

    #[test]
    fn ordem_escolhida() {
        let m = |k: &str| Monitor { key: k.into(), ..Default::default() };
        let mut all = [m("a"), m("b"), m("c")];
        sort(&mut all, &["c".into(), "sumiu".into(), "a".into()]);
        assert_eq!(all.map(|m| m.key), ["c", "a", "b"]);
    }

    #[test]
    fn modo_guardado() {
        assert_eq!(parse("1920x1080@143981"), Some(Mode { w: 1920, h: 1080, refresh: 143_981 }));
        assert_eq!(parse("1920x1080"), None);
    }
}
