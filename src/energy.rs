//! Regras de energia: tela e suspensão por tempo parado, tampa, botão de ligar e aviso de bateria fraca.
//! Tudo por eventos do UPower e do logind; nada fica consultando.

use crate::bus::{self, PropsExt};
use crate::config::{ByPower, Config, Energy, Lid, PowerButton};
use crate::i18n::tr;
use crate::notices::Notices;
use crate::power::{self, Action};
use crate::wl::{Command, Commands};
use crate::{dialog, lock};
use gtk::gio;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::os::fd::OwnedFd;
use std::rc::Rc;

const UPOWER: &str = "org.freedesktop.UPower";
/// Avisos de bateria, em porcentagem.
const LOW: [f64; 3] = [20.0, 10.0, 5.0];

pub struct Rules {
    config: Config,
    screen: Commands,
    notices: Rc<Notices>,
    on_battery: Cell<bool>,
    lid_closed: Cell<bool>,
    applied: RefCell<Option<Energy>>,
    applying: Cell<bool>,
    /// Enquanto existem, o logind deixa a tampa e o botão com a Wind.
    lid_hold: RefCell<Option<OwnedFd>>,
    button_hold: RefCell<Option<OwnedFd>>,
    /// Último aviso de bateria dado nesta descarga.
    warned: Cell<f64>,
    watches: RefCell<Vec<bus::Watch>>,
}

/// Dentro de uma janela, a energia do computador é com o ambiente de fora.
fn nested() -> bool {
    std::env::var_os("WIND_NESTED").is_some()
}

impl Rules {
    pub fn start(config: Config, screen: Commands, notices: Rc<Notices>) -> Rc<Self> {
        let me = Rc::new(Rules {
            config,
            screen,
            notices,
            on_battery: Cell::new(false),
            lid_closed: Cell::new(false),
            applied: RefCell::default(),
            applying: Cell::new(false),
            lid_hold: RefCell::default(),
            button_hold: RefCell::default(),
            warned: Cell::new(f64::MAX),
            watches: RefCell::default(),
        });
        let m = me.clone();
        glib::spawn_future_local(async move { m.watch().await });
        me
    }

    async fn watch(self: Rc<Self>) {
        let Some(c) = bus::system().await else { return self.count() };
        let on = |f: fn(Rc<Self>, gio::DBusConnection)| {
            let (me, c) = (Rc::downgrade(&self), c.clone());
            move || {
                if let Some(me) = me.upgrade() {
                    f(me, c.clone());
                }
            }
        };
        let source = on(|me, c| {
            glib::spawn_future_local(async move { me.read_source(&c).await });
        });
        let charge = on(|me, c| {
            glib::spawn_future_local(async move { me.read_charge(&c).await });
        });
        // Depois de suspender, as contagens começam de novo.
        let wake = on(|me, _| me.count());
        self.watches.borrow_mut().extend([
            bus::watch(&c, UPOWER, Some("/org/freedesktop/UPower"), None, source),
            power::watch_battery(&c, charge),
            power::watch_wake(&c, wake),
        ]);
        let (me, connection) = (Rc::downgrade(&self), c.clone());
        self.watches.borrow_mut().push(bus::watch_owner(&c, UPOWER, move |present| {
            if present && let Some(me) = me.upgrade() {
                let connection = connection.clone();
                glib::spawn_future_local(async move {
                    me.read_source(&connection).await;
                    me.read_charge(&connection).await;
                });
            }
        }));
        self.read_source(&c).await;
        self.read_charge(&c).await;
        self.apply().await;
    }

    /// Depois de uma mudança nas configurações.
    pub fn reload(self: &Rc<Self>) {
        let me = self.clone();
        glib::spawn_future_local(async move { me.apply().await });
    }

    async fn apply(&self) {
        // Dois pedidos de Inhibit simultâneos poderiam entregar a resposta antiga
        // depois da nova. Apenas um ajuste por vez, sempre conferindo o último pedido.
        if self.applying.replace(true) { return; }
        loop {
            let new = self.config.get().energy.clone();
            if self.applied.borrow().as_ref() == Some(&new) { break; }
            self.count();
            if !nested() {
                // Suspender ao fechar a tampa é o que o sistema já faz, inclusive cuidando de monitor externo.
                hold(&self.lid_hold, new.lid != Lid::Suspend, "handle-lid-switch", tr("Tampa do notebook")).await;
                hold(&self.button_hold, new.button != PowerButton::PowerOff, "handle-power-key", tr("Botão de ligar")).await;
                self.lid();
            }
            self.applied.replace(Some(new));
            // Se as preferências mudaram durante o D-Bus, a próxima volta corrige o estado.
        }
        self.applying.set(false);
    }

    /// Começa a contar o tempo parado.
    fn count(&self) {
        let e = self.config.get().energy.clone();
        // WIND_APAGAR_MS e WIND_SUSPENDER_MS existem para os testes não esperarem minutos.
        let ms = |v: ByPower, test: &str| {
            let minutes = if self.on_battery.get() { v.battery } else { v.plugged };
            std::env::var(test).ok().and_then(|t| t.parse().ok()).unwrap_or(minutes * 60_000)
        };
        self.screen.send(Command::Idle { blank: ms(e.blank, "WIND_APAGAR_MS"), suspend: ms(e.suspend, "WIND_SUSPENDER_MS") });
    }

    async fn read_source(&self, c: &gio::DBusConnection) {
        let Some(p) = bus::props(c, &bus::object(UPOWER, "/org/freedesktop/UPower"), UPOWER).await else { return };
        if self.on_battery.replace(p.flag("OnBattery")) != p.flag("OnBattery") {
            self.count();
        }
        if self.lid_closed.replace(p.flag("LidIsClosed")) != p.flag("LidIsClosed") {
            self.lid();
        }
    }

    fn lid(&self) {
        if nested() {
            return;
        }
        let (closed, choice) = (self.lid_closed.get(), self.config.get().energy.lid);
        self.screen.send(Command::Lid { dark: closed && choice == Lid::Blank });
        if closed
            && choice == Lid::Lock
            && let Err(e) = lock::start()
        {
            eprintln!("wind-shell: não bloqueei: {e}");
        }
    }

    async fn read_charge(&self, c: &gio::DBusConnection) {
        let Some((charge, charging)) = power::battery(c).await else { return };
        if charging || charge > LOW[0] + 3.0 {
            return self.warned.set(f64::MAX);
        }
        if let Some(level) = low(charge, self.warned.get()) {
            self.warned.set(level);
            let body =
                if level <= LOW[2] { tr("Ligue na tomada agora para não perder nada.") } else { tr("Ligue na tomada quando puder.") };
            self.notices.warn("battery-low", &tf!("Bateria em {}%", charge.round()), body);
        }
    }

    pub fn power_button(&self) {
        match self.config.get().energy.button {
            PowerButton::Nothing => {}
            // Com a tela bloqueada não há onde perguntar; segurar o botão ainda desliga.
            PowerButton::Ask if !lock::active() => dialog::confirm(Action::PowerOff),
            PowerButton::Ask => {}
            PowerButton::PowerOff => run(Action::PowerOff),
            PowerButton::Suspend => run(Action::Suspend),
        }
    }
}

pub fn run(a: Action) {
    glib::spawn_future_local(async move {
        if let Err(e) = power::run(a).await {
            eprintln!("wind-shell: energia: {e}");
        }
    });
}

/// Nível de aviso recém-atingido, uma vez por descarga.
fn low(charge: f64, warned: f64) -> Option<f64> {
    LOW.into_iter().filter(|l| charge <= *l && *l < warned).reduce(f64::min)
}

/// Pega ou solta o controle de uma tecla do logind.
async fn hold(slot: &RefCell<Option<OwnedFd>>, want: bool, what: &str, why: &str) {
    if want == slot.borrow().is_some() {
        return;
    }
    let fd = if want { power::inhibit(what, why).await } else { None };
    *slot.borrow_mut() = fd;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avisa_uma_vez_por_nivel() {
        assert_eq!(low(21.0, f64::MAX), None);
        assert_eq!(low(20.0, f64::MAX), Some(20.0));
        assert_eq!(low(18.0, 20.0), None);
        assert_eq!(low(9.0, 20.0), Some(10.0));
        // Ligou já quase sem carga: só o aviso mais grave.
        assert_eq!(low(4.0, f64::MAX), Some(5.0));
        assert_eq!(low(3.0, 5.0), None);
    }
}
