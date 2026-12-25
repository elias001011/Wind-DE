//! Hora e data por extenso. O relógio acorda uma vez por minuto, na virada.

use crate::i18n::{portuguese, tr};
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const DAYS: [&str; 7] = ["Segunda-feira", "Terça-feira", "Quarta-feira", "Quinta-feira", "Sexta-feira", "Sábado", "Domingo"];
const MONTHS: [&str; 12] =
    ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];

pub fn now() -> glib::DateTime {
    glib::DateTime::now_local().expect("relógio do sistema")
}

pub fn time() -> String {
    let n = now();
    format!("{:02}:{:02}", n.hour(), n.minute())
}

pub fn date() -> String {
    let n = now();
    let day = tr(DAYS[n.day_of_week() as usize - 1]);
    tf!("{}, {} de {}", day, n.day_of_month(), tr(MONTHS[n.month() as usize - 1]))
}

/// "25 de dezembro, 07:10".
pub fn day_and_time(d: &glib::DateTime) -> String {
    let time = format!("{:02}:{:02}", d.hour(), d.minute());
    tf!("{} de {}, {}", d.day_of_month(), tr(MONTHS[d.month() as usize - 1]), time)
}

/// "agora", "5 min", "23:10", "ontem" ou "24/12".
pub fn ago(at: &glib::DateTime) -> String {
    ago_from(at, &now())
}

fn ago_from(at: &glib::DateTime, now: &glib::DateTime) -> String {
    let minutes = now.difference(at).as_minutes();
    let day = |d: &glib::DateTime| (d.year(), d.day_of_year());
    match minutes {
        ..1 => tr("agora").into(),
        1..60 => format!("{minutes} min"),
        _ if day(at) == day(now) => format!("{:02}:{:02}", at.hour(), at.minute()),
        _ if now.add_days(-1).is_ok_and(|y| day(&y) == day(at)) => tr("ontem").into(),
        _ => day_and_month(at),
    }
}

/// "25/12", ou "Dec 25" em inglês, onde a ordem dos números muda de país para país.
pub fn day_and_month(d: &glib::DateTime) -> String {
    if portuguese() {
        return format!("{:02}/{:02}", d.day_of_month(), d.month());
    }
    let month = tr(MONTHS[d.month() as usize - 1]);
    format!("{} {}", &month[..3], d.day_of_month())
}

/// "Sexta, 25 de dezembro", para lugares estreitos.
pub fn short_date() -> String {
    date().replace("-feira", "")
}

type Listeners = RefCell<Vec<Box<dyn Fn()>>>;

#[derive(Clone, Default)]
pub struct Clock {
    listeners: Rc<Listeners>,
    round: Rc<Cell<u32>>,
}

impl Clock {
    pub fn on_tick(&self, f: impl Fn() + 'static) {
        f();
        self.listeners.borrow_mut().push(Box::new(f));
    }

    /// Atualiza agora e marca a próxima virada de minuto.
    pub fn sync(&self) {
        for f in self.listeners.borrow().iter() {
            f();
        }
        self.round.set(self.round.get() + 1);
        let (mine, me) = (self.round.get(), self.clone());
        let ms = 60_000 - (now().seconds() * 1000.0) as u64;
        glib::timeout_add_local_once(std::time::Duration::from_millis(ms + 20), move || {
            if me.round.get() == mine {
                me.sync();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_relativo() {
        let t = |d, h, m| glib::DateTime::from_utc(2027, 1, d, h, m, 0.0).unwrap();
        assert_eq!(ago_from(&t(2, 10, 0), &t(2, 10, 0)), "agora");
        assert_eq!(ago_from(&t(2, 10, 0), &t(2, 10, 5)), "5 min");
        assert_eq!(ago_from(&t(2, 10, 0), &t(2, 13, 0)), "10:00");
        assert_eq!(ago_from(&t(1, 10, 0), &t(2, 13, 0)), "ontem");
        assert_eq!(ago_from(&t(1, 10, 0), &t(9, 13, 0)), "01/01");
    }
}
