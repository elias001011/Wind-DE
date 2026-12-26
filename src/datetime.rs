//! Data, hora e fuso, pelo serviço de tempo do sistema (`systemd-timedated`), que só abre quando é chamado.
//! Quem pede a senha é ele, quando a pessoa muda alguma coisa.

use crate::apps::fold;
use crate::bus::{self, Object, Props, PropsExt};
use crate::i18n::portuguese;
use gtk::gio::{self, prelude::*};
use gtk::glib::{self, Variant};
use std::collections::HashMap;

const NAMES: &str = include_str!("../idiomas/fusos.tsv");
const IFACE: &str = "org.freedesktop.timedate1";

fn service() -> Object {
    bus::object("org.freedesktop.timedate1", "/org/freedesktop/timedate1")
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub zone: String,
    /// Acertar a hora pela internet: ligado, e se o sistema tem com o quê.
    pub auto: bool,
    pub can_auto: bool,
}

async fn call(iface: &str, method: &str, args: Variant) -> Result<Variant, String> {
    let c = bus::system().await.ok_or_else(String::new)?;
    let o = service();
    // Espera a pessoa digitar a senha.
    let done = c.call_future(Some(o.bus), &o.path, iface, method, Some(&args), None, gio::DBusCallFlags::NONE, 180_000).await;
    done.map_err(|e| explain(&e))
}

/// Vazio quando a pessoa cancelou a senha.
fn explain(e: &glib::Error) -> String {
    match gio::DBusError::remote_error(e).as_deref() {
        Some("org.freedesktop.DBus.Error.AccessDenied" | "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired") => String::new(),
        _ => bus::explain(e),
    }
}

pub async fn state() -> Option<State> {
    let v = call("org.freedesktop.DBus.Properties", "GetAll", (IFACE,).to_variant()).await.ok()?;
    let p = v.child_value(0).get::<Props>()?;
    Some(State { zone: p.text("Timezone"), auto: p.flag("NTP"), can_auto: p.flag("CanNTP") })
}

pub async fn set_auto(on: bool) -> Result<(), String> {
    call(IFACE, "SetNTP", (on, true).to_variant()).await.map(drop)
}

pub async fn set_zone(zone: &str) -> Result<(), String> {
    call(IFACE, "SetTimezone", (zone, true).to_variant()).await.map(drop)
}

pub async fn set_time(at: &glib::DateTime) -> Result<(), String> {
    call(IFACE, "SetTime", (at.to_unix() * 1_000_000, false, true).to_variant()).await.map(drop)
}

/// Um fuso para escolher.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub id: String,
    pub city: String,
    pub country: String,
    /// Tudo pelo que ele pode ser achado, já sem acentos.
    words: String,
}

impl Zone {
    /// "GMT-3", com o horário de verão de agora, se houver.
    pub fn offset(&self) -> String {
        zone_offset(&self.id)
    }
}

pub fn zone_offset(id: &str) -> String {
    glib::DateTime::now(&glib::TimeZone::new(Some(id))).map(|d| offset(d.utc_offset().as_minutes())).unwrap_or_default()
}

fn offset(minutes: i64) -> String {
    let (h, m) = (minutes.abs() / 60, minutes.abs() % 60);
    match (minutes, m) {
        (0, _) => "GMT".into(),
        (_, 0) => format!("GMT{}{h}", if minutes < 0 { '-' } else { '+' }),
        _ => format!("GMT{}{h}:{m:02}", if minutes < 0 { '-' } else { '+' }),
    }
}

/// Os fusos que o sistema conhece, com cidade e país no idioma da pessoa.
pub fn zones() -> Vec<Zone> {
    let read = |name: &str| std::fs::read_to_string(format!("/usr/share/zoneinfo/{name}")).unwrap_or_default();
    list(&read("zone.tab"), &read("iso3166.tab"), portuguese())
}

fn list(zones: &str, countries: &str, pt: bool) -> Vec<Zone> {
    let lines = |t: &'static str| t.lines().filter(|l| !l.starts_with('#')).map(|l| l.split('\t').collect::<Vec<_>>());
    let mut own: HashMap<&str, Vec<&str>> = lines(NAMES).map(|f| (f[0], f[1..].to_vec())).collect();
    let english: HashMap<&str, &str> = countries.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once('\t')).collect();
    let mut out: Vec<Zone> = zones
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let (code, id) = (*f.first()?, *f.get(2)?);
            let native = own.get(code).map_or("", |n| n[0]);
            let foreign = english.get(code).copied().unwrap_or(code);
            let plain = id.rsplit('/').next()?.replace('_', " ");
            let names = own.remove(id).unwrap_or_default();
            let name = |i: usize| names.get(i).copied().filter(|n| !n.is_empty());
            let en = name(1).map_or(plain.clone(), str::to_string);
            let city = if pt { name(0).map_or(en.clone(), str::to_string) } else { en.clone() };
            let country = if pt && !native.is_empty() { native } else { foreign };
            let words = fold(&[&city, &en, &plain, native, foreign, name(2).unwrap_or(""), id].join(" "));
            Some(Zone { id: id.into(), city, country: country.into(), words })
        })
        .collect();
    out.push(Zone { id: "UTC".into(), city: "UTC".into(), country: String::new(), words: "utc gmt".into() });
    out.sort_by_cached_key(|z| fold(&z.city));
    out
}

/// Os que têm todas as palavras digitadas, com os que começam por elas na frente.
pub fn search<'a>(all: &'a [Zone], text: &str, most: usize) -> Vec<&'a Zone> {
    let text = fold(text.trim());
    let parts: Vec<&str> = text.split_whitespace().collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<&Zone> =
        all.iter().filter(|z| parts.iter().all(|p| z.words.split([' ', '/', ',']).any(|w| w.starts_with(p)))).collect();
    out.sort_by_key(|z| !fold(&z.city).starts_with(&text));
    out.truncate(most);
    out
}

/// Uma data e uma hora digitadas. Em português o dia vem primeiro; em inglês, o ano.
pub fn typed(date: &str, time: &str) -> Option<glib::DateTime> {
    let numbers = |s: &str| -> Option<Vec<i32>> { s.trim().split(['/', '-', '.', ':', 'h']).map(|n| n.trim().parse().ok()).collect() };
    let (d, t) = (numbers(date)?, numbers(time)?);
    let (&[a, b, c], &[h, m]) = (d.as_slice(), t.as_slice()) else { return None };
    let (day, month, year) = if a > 31 { (c, b, a) } else { (a, b, c) };
    (2000..2100).contains(&year).then_some(())?;
    glib::DateTime::from_local(year, month, day, h, m, 0.0).ok()
}

/// A data de agora como ela é digitada aqui.
pub fn written(d: &glib::DateTime) -> (String, String) {
    let (y, m, day) = d.ymd();
    let date = if portuguese() { format!("{day:02}/{m:02}/{y}") } else { format!("{y}-{m:02}-{day:02}") };
    (date, format!("{:02}:{:02}", d.hour(), d.minute()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONES: &str = "# x\nBR\t-2332-04637\tAmerica/Sao_Paulo\tBrazil (southeast)\nBR\t-0308-06001\tAmerica/Manaus\tAmazonas (east)\n\
                         GB\t+513030-0000731\tEurope/London\nUS\t+404251-0740023\tAmerica/New_York\tEastern\n";
    const COUNTRIES: &str = "# x\nBR\tBrazil\nGB\tBritain (UK)\nUS\tUnited States\n";

    #[test]
    fn acha_por_cidade_pais_e_apelido() {
        let all = list(ZONES, COUNTRIES, true);
        let first = |t: &str| search(&all, t, 5).first().map(|z| z.id.clone()).unwrap_or_default();
        assert_eq!(first("são"), "America/Sao_Paulo");
        assert_eq!(first("porto alegre"), "America/Sao_Paulo");
        assert_eq!(first("LONDRES"), "Europe/London");
        assert_eq!(first("reino"), "Europe/London");
        assert_eq!(first("nova york"), "America/New_York");
        assert_eq!(search(&all, "brasil", 5).len(), 2);
        assert!(search(&all, "  ", 5).is_empty());
        let z = &search(&all, "sao paulo", 5)[0];
        assert_eq!((z.city.as_str(), z.country.as_str()), ("São Paulo", "Brasil"));
        let all = list(ZONES, COUNTRIES, false);
        assert_eq!(search(&all, "london", 5)[0].country, "Britain (UK)");
    }

    #[test]
    fn diferenca_do_fuso() {
        assert_eq!([0, -180, 330, 60].map(offset), ["GMT", "GMT-3", "GMT+5:30", "GMT+1"]);
    }

    #[test]
    fn data_digitada() {
        let show = |d: &str, t: &str| typed(d, t).map(|d| d.format("%Y-%m-%d %H:%M").unwrap().to_string());
        assert_eq!(show("26/12/2026", "04:05").as_deref(), Some("2026-12-26 04:05"));
        assert_eq!(show("2026-12-26", "4h05").as_deref(), Some("2026-12-26 04:05"));
        for (d, t) in [("31/02/2026", "10:00"), ("26/12/26", "10:00"), ("26/12/2026", "25:00"), ("", ""), ("26/12", "10:00")] {
            assert_eq!(show(d, t), None, "{d} {t}");
        }
    }
}
