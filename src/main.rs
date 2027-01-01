//! Wind: dock, menu iniciar, ilha do sistema, avisos, bandeja e papel de parede em um processo só.
//! A tela de bloqueio e a janela de senha rodam à parte, e só enquanto estão na tela.

#[macro_use]
extern crate wind_ui;

mod account;
mod accounts;
mod apps;
mod areas;
mod ask;
mod audio;
mod autostart;
mod awake;
mod bars;
mod bt;
mod bus;
mod capture;
mod clean;
mod clips;
mod clock;
mod config;
mod cover;
mod datetime;
mod desk;
mod development;
mod dialog;
mod dock;
mod drives;
mod energy;
mod files;
mod front;
mod games;
mod gpu;
mod greeter;
mod ground;
mod helper;
mod i18n;
mod images;
mod island;
mod keyring;
mod keys;
mod language;
mod layouts;
mod level;
mod lock;
mod markup;
mod media;
mod menu;
mod net;
mod night;
mod notices;
mod opening;
mod outputs;
mod pam;
mod phone;
mod player;
mod pointer;
mod polkit;
mod portal;
mod power;
mod preferences;
mod printers;
mod programs;
mod projects;
mod proxy;
mod quick;
mod record;
mod report;
mod secret;
mod seek;
mod session;
mod settings;
mod share;
mod shots;
mod space;
mod store;
mod support;
mod swap;
mod system;
mod tray;
mod ui;
mod uninstall;
mod updates;
mod usage;
mod vpn;
mod weather;
mod weather_view;
mod wl;

use crate::i18n::tr;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::rc::Rc;
use wind_ui::{colors, icon, icons};

const ID: &str = "io.github.elias001011.Wind";
const OPEN: &str = "abrir";
/// Comandos que a interface aberta atende.
const COMMANDS: [&str; 54] = [
    "menu",
    "layouts",
    "fundo",
    "areas",
    "area-anterior",
    "area-proxima",
    "levar-anterior",
    "levar-proxima",
    "copiar",
    "monitor",
    "terminal",
    "teclado",
    "mouse",
    "leitor",
    "super",
    "painel",
    "notificacoes",
    "captura",
    "captura-area",
    "captura-agora",
    "desligar",
    "reiniciar",
    "sair",
    "botao-ligar",
    "som-mais",
    "som-menos",
    "som-mudo",
    "microfone",
    "brilho-mais",
    "brilho-menos",
    "luz-teclado-mais",
    "luz-teclado-menos",
    "luz-teclado",
    "tocar",
    "proxima",
    "anterior",
    "arquivos",
    "recarregar",
    "atalhos-parar",
    "atalhos-voltar",
    share::ON,
    share::OFF,
    "dock",
    "ilha",
    "rapidos",
    "app1",
    "app2",
    "app3",
    "app4",
    "app5",
    "app6",
    "app7",
    "app8",
    "app9",
];
const HELP: &str = "Uso: wind-shell [comando]

Sem comando, inicia a interface. Com a interface aberta:
  menu           abre ou fecha o menu iniciar
  areas          mostra as áreas de trabalho e as janelas abertas
  area-anterior, area-proxima
                 vai para a área de trabalho ao lado
  levar-anterior, levar-proxima
                 vai para ela levando a janela em uso
  layouts        mostra como dividir a tela, para a janela em uso
  copiar         abre o histórico do copiar e colar
  super          faz o que estiver escolhido para a tecla Super
  painel         abre ou fecha o painel do sistema
  notificacoes   abre ou fecha a lista de notificações
  dock, ilha     leva o teclado para a dock ou para a ilha
  rapidos        abre a lista do botão de atalhos, se ele estiver ligado
  app1 a app9    abre ou troca para o aplicativo daquele lugar da dock
  captura        abre a barra de foto e vídeo da tela, ou para a gravação em andamento
  captura-area   abre a mesma barra já com uma área
  captura-agora  salva uma imagem da tela inteira, sem perguntar nada
  desligar, reiniciar, sair
                 pergunta antes de cada um
  botao-ligar    faz o que estiver escolhido para o botão de ligar
  som-mais, som-menos, som-mudo, microfone
                 muda o volume em 5%, tira e devolve o som, liga e desliga o microfone
  brilho-mais, brilho-menos
                 muda o brilho da tela em 5%
  tocar, proxima, anterior
                 controla a música que está tocando, ou a última que parou
  luz-teclado-mais, luz-teclado-menos, luz-teclado
                 muda, liga e desliga a luz do teclado
  recarregar     lê de novo o wind.conf e aplica o que mudou
  atalhos-parar, atalhos-voltar
                 deixa os atalhos passarem para as janelas por um minuto

Funciona mesmo com a interface fechada:
  terminal       abre o terminal
  arquivos       abre a pasta pessoal no gerenciador de arquivos
  monitor        abre o monitor do sistema
  abrir ARQUIVO  abre um aplicativo pelo nome do arquivo .desktop
  configuracoes [página]
                 abre as configurações: aparencia, dock, menu, janelas, tela, som, energia, hora, teclado,
                 acessibilidade, aplicativos, jogos, contas, impressoras, celular, seguranca, armazenamento,
                 restauracao, atualizacoes, sobre
  projeto codigo|terminal PASTA
                 abre uma pasta como projeto no VS Code ou no terminal
  ambientes      abre os ambientes de programação
  vpn [ARQUIVO]  adiciona uma VPN de WireGuard ou de OpenVPN
  bloquear       bloqueia a tela até a senha da conta ser digitada
  entrada        tela de entrada do computador, chamada pelo greetd (veja wind-entrada)";

fn main() -> glib::ExitCode {
    i18n::start();
    let arg = std::env::args().nth(1);
    let command = match arg.as_deref() {
        None => None,
        Some(c) if COMMANDS.contains(&c) => Some(c),
        Some("configuracoes") => return settings::run(std::env::args().nth(2)),
        Some(development::COMMAND) => return development::run(),
        Some(development::TERMINAL) => return std::env::args().nth(2).map_or(glib::ExitCode::FAILURE, |id| development::terminal(&id)),
        Some(updates::INSTALL) => {
            let only = match std::env::args().nth(2) {
                None => None,
                Some(g) => match updates::Group::from_key(&g) {
                    Some(group) => Some(group),
                    None => return glib::ExitCode::FAILURE,
                },
            };
            return updates::install_now(only);
        }
        Some(updates::CHECK) => {
            return match updates::check() {
                Ok(_) => glib::ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("wind-shell: atualizações: {e}");
                    glib::ExitCode::FAILURE
                }
            };
        }
        Some(OPEN) => {
            let Some(id) = std::env::args().nth(2) else { return glib::ExitCode::FAILURE };
            // A interface espera o aplicativo que abre por mensagem; este programa sairia antes de ela chegar.
            if send_to(OPEN, vec![id.to_variant()]).is_ok() {
                return glib::ExitCode::SUCCESS;
            }
            return match apps::find(&id).map(|a| a.launch(&[], gio::AppLaunchContext::NONE)) {
                Some(Ok(())) => glib::ExitCode::SUCCESS,
                _ => glib::ExitCode::FAILURE,
            };
        }
        Some("preparar") => return session::prepare(),
        Some(vpn::COMMAND) => return vpn::run(std::env::args().skip(2).collect()),
        Some(projects::COMMAND) => return projects::cli(std::env::args_os().skip(2).collect()),
        Some("bloquear") => return lock::supervise(),
        Some(greeter::COMMAND) => {
            greeter::adopt_locale();
            return greeter::run();
        }
        Some(lock::SCREEN) => return lock::screen(std::env::args().nth(2).is_some()),
        Some(ask::WINDOW) => return ask::window(),
        Some(share::ASK) => return share::window(),
        Some("--version") => {
            println!("wind-shell {}", env!("CARGO_PKG_VERSION"));
            return glib::ExitCode::SUCCESS;
        }
        Some(o) => {
            println!("{HELP}");
            return if o == "--help" || o == "-h" { glib::ExitCode::SUCCESS } else { glib::ExitCode::FAILURE };
        }
    };
    if let Some(c) = command {
        return send(c);
    }

    // Blocos grandes de memória (imagens) voltam ao sistema assim que são soltos.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 256 * 1024);
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }

    // O pedido de liberar a tela (`pkill -USR1 wind-shell`) é só para a tela de bloqueio.
    unsafe { libc::signal(libc::SIGUSR1, libc::SIG_IGN) };
    ui::own_env();
    glib::set_prgname(Some("wind-shell"));

    let app = gtk::Application::builder().application_id(ID).build();
    app.connect_startup(start);
    app.connect_activate(|_| {});
    app.run_with_args::<&str>(&[])
}

/// Entrega o comando para a interface que já está rodando, sem abrir o GTK de novo.
fn send(command: &str) -> glib::ExitCode {
    match send_to(command, Vec::new()) {
        Ok(_) => glib::ExitCode::SUCCESS,
        Err(e) => {
            // Se a interface não existe, preserve os atalhos que ajudam a recuperar a sessão.
            // Um timeout pode acontecer com a interface ainda aberta: não repita nessa situação.
            if e.matches(gio::DBusError::NameHasNoOwner) || e.matches(gio::DBusError::ServiceUnknown) {
                let opened = match command {
                    "terminal" => apps::terminal().map(|a| a.launch(&[], gio::AppLaunchContext::NONE)),
                    "monitor" => apps::monitor().map(|a| a.launch(&[], gio::AppLaunchContext::NONE)),
                    "arquivos" => Some(gio::AppInfo::launch_default_for_uri(
                        &gio::File::for_path(glib::home_dir()).uri(),
                        gio::AppLaunchContext::NONE,
                    )),
                    _ => None,
                };
                if let Some(result) = opened {
                    return match result {
                        Ok(()) => glib::ExitCode::SUCCESS,
                        Err(e) => {
                            eprintln!("wind-shell: não consegui abrir: {e}");
                            glib::ExitCode::FAILURE
                        }
                    };
                }
            }
            eprintln!("wind-shell: a interface não está aberta ({e})");
            glib::ExitCode::FAILURE
        }
    }
}

fn send_to(command: &str, args: Vec<glib::Variant>) -> Result<glib::Variant, glib::Error> {
    gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).and_then(|c| {
        let (path, args) = order(command, args);
        c.call_sync(
            Some(ID),
            &path,
            "org.gtk.Actions",
            "Activate",
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            2000,
            gio::Cancellable::NONE,
        )
    })
}

fn order(command: &str, args: Vec<glib::Variant>) -> (String, glib::Variant) {
    let args = (command, args, std::collections::HashMap::<String, glib::Variant>::new()).to_variant();
    (format!("/{}", ID.replace('.', "/")), args)
}

/// O mesmo que `send`, para as configurações: não espera a resposta.
pub fn tell(command: &'static str) {
    glib::spawn_future_local(async move {
        if let Some(c) = bus::session().await {
            let (path, args) = order(command, Vec::new());
            let _ = bus::call(&c, &bus::object(ID, path), "org.gtk.Actions", "Activate", Some(&args)).await;
        }
    });
}

/// Abre as configurações em uma página.
pub fn settings_page(page: &str) {
    if let Err(e) = std::process::Command::new(lock::own_program()).args(["configuracoes", page]).env_remove("GSK_RENDERER").spawn() {
        eprintln!("wind-shell: não consegui abrir as configurações: {e}");
    }
}

/// Super + Alt + S liga e desliga o leitor de tela. Se ele ainda não foi baixado, abre a página onde isso é feito.
fn toggle_reader() {
    if !system::has(support::READER) {
        return settings_page("acessibilidade");
    }
    let on = config::text("acessibilidade", "leitor").as_deref() == Some("true");
    config::save("acessibilidade", "leitor", if on { "false" } else { "true" });
    if let Some(app) = gio::Application::default() {
        app.activate_action("recarregar", None);
    }
}

/// `loginctl lock-session` e programas que pedem o bloqueio pelo sistema.
async fn listen_lock() {
    // Dentro de uma janela, esse pedido é para o ambiente de fora.
    if std::env::var_os("WIND_NESTED").is_some() {
        return;
    }
    if let Some(c) = bus::system().await
        && let Some(s) = power::session(&c).await
    {
        std::mem::forget(power::watch_session(&c, &s, "Lock", || {
            if let Err(e) = lock::start() {
                eprintln!("wind-shell: não bloqueei: {e}");
            }
        }));
    }
}

/// Resolução e escala escolhidas para os monitores ligados.
fn restore_monitors() {
    if std::env::var_os("WIND_NESTED").is_none() {
        glib::spawn_future_local(async { gio::spawn_blocking(outputs::restore).await });
    }
}

/// Quando o tamanho certo da interface muda (outro monitor, outra resolução), ela recomeça com ele.
/// Só a interface reinicia; as janelas abertas ficam como estão.
fn follow_size(display: &gdk::Display, wish: f64) {
    let round = Rc::new(std::cell::Cell::new(0u32));
    let check = Rc::new(move || {
        round.set(round.get() + 1);
        let (mine, round) = (round.get(), round.clone());
        // Espera a troca assentar, porque os avisos chegam em pedaços.
        glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
            if round.get() == mine && !record::active() && ui::screen().is_some_and(|s| ui::fit(s, wish) != ui::scale()) {
                use std::os::unix::process::CommandExt;
                let e = std::process::Command::new(lock::own_program()).exec();
                eprintln!("wind-shell: não consegui recomeçar: {e}");
            }
        });
    });
    let watch = move |m: gdk::Monitor| {
        let c = check.clone();
        m.connect_geometry_notify(move |_| c());
        check();
    };
    let monitors = display.monitors();
    monitors.iter::<gdk::Monitor>().flatten().for_each(&watch);
    monitors.connect_items_changed(move |all, at, _, added| {
        (at..at + added).filter_map(|i| all.item(i).and_downcast()).for_each(&watch);
    });
}

fn start(app: &gtk::Application) {
    let Some(display) = gdk::Display::default() else {
        eprintln!("wind-shell: nenhuma tela Wayland encontrada");
        std::process::exit(1);
    };
    if !gtk4_layer_shell::is_supported() {
        eprintln!("wind-shell: este compositor não aceita barras (layer-shell); use dentro do labwc");
        std::process::exit(1);
    }
    let config = config::Config::load();
    ui::set_look(config.get().bar);
    ui::set_main_monitor(&config.get().main_monitor);
    ui::style(&display, &config.get().look);
    follow_size(&display, config.get().look.scale);
    let icons = {
        let c = config.clone();
        icons::follow(move || c.get().look.clone())
    };

    let clock = clock::Clock::default();
    let awake = std::sync::Arc::default();
    let (events, screen) = wl::start(config.get().look.wallpaper.clone(), std::sync::Arc::clone(&awake));
    let busy = awake::serve(awake);
    let portal = portal::Portal::serve(config.clone());
    let dock = dock::Dock::new(app, config.clone());
    dock.listen(events);
    let apps_watch = dock::watch_apps(&dock);
    let notices = notices::Notices::new(app, config.clone(), dock.clone(), &clock);
    let n = notices.clone();
    dock.on_windows(move || n.windows_changed());
    let d = Rc::downgrade(&dock);
    dock.on_windows(move || {
        if let Some(d) = d.upgrade() {
            busy.fullscreen(d.fullscreen_open());
        }
    });
    if space::was_full() {
        let text = tr("Abra o Armazenamento e libere espaço, para nada deixar de ser salvo.");
        let open = [("abrir", tr("Abrir o Armazenamento"))];
        notices.ask("disk", tr("O disco está cheio"), text, &open, |_| settings_page("armazenamento"));
    }
    let schedule = updates::Schedule::new(config.clone(), notices.clone(), dock.clone());
    let rules = energy::Rules::start(config.clone(), screen.clone(), notices.clone());
    let island = island::Island::new(app, &clock, config.clone(), notices.clone(), tray::Tray::new(app), drives::Drives::new(notices.clone()));
    let recorder = record::Recorder::new(app, notices.clone());
    let quick = quick::QuickKeys::new(app, config.clone());
    let bars = bars::Bars::new(app, dock.clone(), island.clone(), quick.clone(), recorder.pill.clone(), screen.clone());
    glib::spawn_future_local(polkit::serve());
    glib::spawn_future_local(listen_lock());
    clock.sync();

    let ticking = clock.clone();
    // O menu nasce no primeiro uso, para a sessão começar mais leve.
    let menu: Rc<RefCell<Option<Rc<menu::Menu>>>> = Rc::default();
    let get_menu = {
        let (menu, app, dock, config, notices) = (menu.clone(), app.clone(), dock.clone(), config.clone(), notices.clone());
        Rc::new(move || {
            let existing = menu.borrow().clone();
            existing.unwrap_or_else(|| {
                let m = menu::Menu::new(&app, config.clone(), dock.clone(), notices.clone(), &clock);
                let start = dock.start.clone();
                m.popup.on_change(move |open| start.set_active(open));
                *menu.borrow_mut() = Some(m.clone());
                m
            })
        })
    };
    let toggle_menu = {
        let menu = get_menu.clone();
        Rc::new(move || menu().popup.toggle())
    };
    // A tela de áreas também nasce no primeiro uso.
    let steps = areas::Steps::new(dock.clone(), screen.clone());
    let i = island.clone();
    dock.places.on_change(move |now, all| {
        // A tela de áreas já mostra.
        if !ui::screen_busy() {
            i.show_area(now, all);
        }
    });
    let toggle_areas = {
        let (app, dock, config, bars, steps) = (app.clone(), dock.clone(), config.clone(), bars.clone(), steps.clone());
        let made = std::cell::OnceCell::<Rc<areas::Areas>>::new();
        Rc::new(move || {
            made.get_or_init(|| {
                let menu = get_menu.clone();
                let a = areas::Areas::new(&app, config.clone(), dock.clone(), steps.clone(), move |text| menu().search_for(text));
                let (bars, button) = (bars.clone(), dock.areas.clone());
                a.popup.on_change(move |open| {
                    bars.above(open);
                    button.set_active(open);
                });
                a
            })
            .toggle()
        })
    };
    let toggle_panel = {
        let i = island.clone();
        Rc::new(move || i.toggle())
    };

    // O botão da Wind e a tecla Super abrem o que a pessoa escolheu.
    let open = {
        let (menu, areas) = (toggle_menu.clone(), toggle_areas.clone());
        Rc::new(move |what: config::Opens| match what {
            config::Opens::Menu => menu(),
            config::Opens::Areas => areas(),
            config::Opens::Nothing => {}
        })
    };
    let (o, c) = (open.clone(), config.clone());
    dock.start.connect_clicked(move |b| {
        b.set_active(false);
        let what = c.get().menu.button;
        o(what);
    });
    let t = toggle_areas.clone();
    dock.areas.connect_clicked(move |b| {
        b.set_active(false);
        t();
    });
    let t = toggle_panel.clone();
    island.button.connect_clicked(move |b| {
        b.set_active(false);
        t();
    });

    let layouts = {
        let (app, dock, config, screen) = (app.clone(), dock.clone(), config.clone(), screen.clone());
        let made = std::cell::OnceCell::<Rc<layouts::Layouts>>::new();
        Rc::new(move || made.get_or_init(|| layouts::Layouts::new(&app, config.clone(), dock.clone(), screen.clone())).toggle())
    };
    let l = layouts.clone();
    let offer = layouts::Offer::new(app, config.clone(), dock.clone(), move || l());

    let clips = clips::Clips::new(app, config.clone());
    let capture = capture::Capture::new(app, notices.clone(), clips.clone(), recorder, config.clone());
    let c = capture.clone();
    *island.shoot.borrow_mut() = Some(Box::new(move || c.toggle_soon()));
    let c = capture.clone();
    let ground = ground::Ground::new(app, config.clone(), notices.clone(), move || c.toggle_soon());
    let g = ground.clone();
    let desk = desk::Desk::new(app, config.clone(), notices.clone(), move || g.open());
    desk.apply();
    let copies = clips.clone();
    let support = Rc::new(support::Support::new(config.clone()));
    let pointer = pointer::Pointer::new(app, screen.clone());
    island.show_keys(support.keyboard());
    let (d, help, isle, point) = (desk.clone(), support.clone(), island.clone(), pointer.clone());
    let reload = {
        let (config, rules, bars, menu, icons) = (config.clone(), rules.clone(), bars.clone(), menu.clone(), icons.clone());
        move || {
            let (before, bar, always) = (config.get().look.clone(), config.get().bar, config.get().open_always);
            let (main_before, quick_before) = (config.get().main_monitor.clone(), config.get().quick);
            let menu_before = (config.get().menu.clone(), config.get().by_category, config.get().favorites.clone());
            config.reload();
            // O fuso ou a hora podem ter mudado nas configurações.
            ticking.sync();
            let look = config.get().look.clone();
            let new_bar = config.get().bar;
            if new_bar != bar {
                ui::set_look(new_bar);
            }
            if let Some(s) = icons.as_ref().filter(|_| (look.accent, look.still) != (before.accent, before.still)) {
                icons::apply(s, &config.get().look);
            }
            let letters = (&look.font, look.text) != (&before.font, before.text);
            let colors = letters
                || (look.theme, look.accent, look.contrast, look.still) != (before.theme, before.accent, before.contrast, before.still);
            if colors || (new_bar.size, new_bar.clear) != (bar.size, bar.clear) {
                ui::recolor(&look);
            }
            if colors {
                portal.update(&look);
            }
            // A transparência é só cor: não precisa montar de novo.
            let main = config.get().main_monitor.clone();
            if new_bar != (config::Bar { clear: new_bar.clear, ..bar }) || main != main_before || config.get().quick != quick_before {
                ui::set_main_monitor(&main);
                bars.arrange(new_bar);
            } else {
                bars.refresh_quick();
            }
            // Ligou a abertura: mostra como ela é.
            if config.get().open_always && !always && !look.still {
                bars.open();
            }
            // O menu é montado de novo, com o que mudou, na próxima vez que abrir.
            let menu_now = (config.get().menu.clone(), config.get().by_category, config.get().favorites.clone());
            if menu_now != menu_before
                && let Some(m) = menu.take()
            {
                m.popup.destroy();
            }
            if look.wallpaper != before.wallpaper {
                screen.send(wl::Command::Wallpaper(look.wallpaper));
            }
            rules.reload();
            schedule.reload();
            session::update(&config);
            d.apply();
            help.apply();
            isle.show_keys(help.keyboard());
            isle.preferences_changed();
            if !config.get().mouse_keys {
                point.close();
            }
            copies.apply();
        }
    };

    let shot = {
        let c = capture.clone();
        move |what: capture::What| {
            let c = c.clone();
            move || c.toggle(what)
        }
    };
    let s = steps.clone();
    let walk = move |forward: bool| {
        let s = s.clone();
        move || s.go(forward)
    };
    let carry = move |forward: bool| {
        let s = steps.clone();
        move || s.take(forward)
    };
    let (i, mic) = (island.clone(), island.clone());
    let sound = move |step: Option<f64>| {
        let i = i.clone();
        move || i.step_sound(step)
    };
    let i = island.clone();
    let light = move |step: f64| {
        let i = i.clone();
        move || i.step_light(step)
    };
    let i = island.clone();
    let music = move |method: &'static str| {
        let i = i.clone();
        move || i.music(method)
    };
    let i = island.clone();
    let glow = move |turn: power::Turn| {
        let i = i.clone();
        move || i.turn_glow(turn)
    };
    let (d, i, c, c2, tell) = (dock.clone(), island.clone(), config.clone(), config.clone(), notices.clone());
    let tell2 = notices.clone();
    for (name, f) in [
        ("menu", Box::new(move || toggle_menu()) as Box<dyn Fn()>),
        ("fundo", Box::new(move || ground.open())),
        ("areas", Box::new(move || toggle_areas())),
        ("area-anterior", Box::new(walk(false))),
        ("area-proxima", Box::new(walk(true))),
        ("levar-anterior", Box::new(carry(false))),
        ("levar-proxima", Box::new(carry(true))),
        ("layouts", Box::new(move || layouts())),
        ("copiar", Box::new(move || clips.toggle())),
        (
            "super",
            Box::new(move || {
                let what = c.get().menu.super_key;
                open(what);
            }),
        ),
        ("teclado", Box::new(move || support.toggle_keyboard())),
        (
            "mouse",
            Box::new(move || {
                if c2.get().mouse_keys {
                    pointer.toggle();
                }
            }),
        ),
        ("leitor", Box::new(toggle_reader)),
        ("painel", Box::new(move || toggle_panel())),
        ("notificacoes", Box::new(move || notices.popup.toggle())),
        (
            "terminal",
            Box::new(move || match apps::terminal() {
                Some(a) => apps::launch(&a),
                None => tell2.say("info", tr("Nenhum terminal instalado"), tr("Instale um pela loja e este atalho abre ele."), None),
            }),
        ),
        (
            "monitor",
            Box::new(move || match apps::monitor() {
                Some(a) => apps::launch(&a),
                None => tell.say(
                    "info",
                    tr("Nenhum monitor do sistema"),
                    tr("Instale um pela loja, como o Recursos, e este atalho abre ele."),
                    None,
                ),
            }),
        ),
        ("captura", Box::new(shot(capture::What::Screen))),
        ("captura-area", Box::new(shot(capture::What::Area))),
        ("captura-agora", Box::new(move || capture.now())),
        ("arquivos", Box::new(|| apps::open_uri(&gio::File::for_path(glib::home_dir()).uri()))),
        ("recarregar", Box::new(reload)),
        ("rapidos", Box::new(move || quick.toggle())),
        ("dock", Box::new(move || d.focus())),
        ("ilha", Box::new(move || i.focus())),
        ("desligar", Box::new(|| dialog::confirm(power::Action::PowerOff))),
        ("reiniciar", Box::new(|| dialog::confirm(power::Action::Restart))),
        ("sair", Box::new(|| dialog::confirm(power::Action::Exit))),
        ("botao-ligar", Box::new(move || rules.power_button())),
        ("som-mais", Box::new(sound(Some(0.05)))),
        ("som-menos", Box::new(sound(Some(-0.05)))),
        ("som-mudo", Box::new(sound(None))),
        ("microfone", Box::new(move || mic.turn_mic())),
        ("brilho-mais", Box::new(light(0.05))),
        ("brilho-menos", Box::new(light(-0.05))),
        ("tocar", Box::new(music("PlayPause"))),
        ("proxima", Box::new(music("Next"))),
        ("anterior", Box::new(music("Previous"))),
        ("luz-teclado-mais", Box::new(glow(power::Turn::Up))),
        ("luz-teclado-menos", Box::new(glow(power::Turn::Down))),
        ("luz-teclado", Box::new(glow(power::Turn::Toggle))),
    ] {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        app.add_action(&a);
    }

    for n in 0..9 {
        let a = gio::SimpleAction::new(&format!("app{}", n + 1), None);
        let d = dock.clone();
        a.connect_activate(move |_, _| d.press(n));
        app.add_action(&a);
    }

    let open = gio::SimpleAction::new(OPEN, Some(glib::VariantTy::STRING));
    open.connect_activate(|_, id| {
        if let Some(app) = id.and_then(|v| v.str()).and_then(apps::find) {
            apps::launch(&app);
        }
    });
    app.add_action(&open);

    for (name, on) in [(share::ON, true), (share::OFF, false)] {
        let (a, isle) = (gio::SimpleAction::new(name, None), island.clone());
        a.connect_activate(move |_, _| isle.show_share(on));
        app.add_action(&a);
    }

    // Se as configurações caírem no meio da escolha de um atalho, os outros voltam sozinhos.
    let round = Rc::new(std::cell::Cell::new(0u32));
    for (name, on) in [("atalhos-parar", true), ("atalhos-voltar", false)] {
        let (c, round) = (config.clone(), round.clone());
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| {
            round.set(round.get() + 1);
            session::pause(on, &c);
            let (c, round, mine) = (c.clone(), round.clone(), round.get());
            if on {
                glib::timeout_add_local_once(std::time::Duration::from_secs(60), move || {
                    if round.get() == mine {
                        session::pause(false, &c);
                    }
                });
            }
        });
        app.add_action(&a);
    }

    bars.arrange(config.get().bar);
    let opens = opening::wanted(config.get().open_always, config.get().look.still);
    if opens {
        bars.open();
    }
    restore_monitors();
    // Se o monitor desliga e volta, as barras são recolocadas.
    let b = bars.clone();
    display.monitors().connect_items_changed(move |_, _, _, added| {
        if added > 0 {
            restore_monitors();
        }
        b.present();
        b.watch_again();
        desk.apply();
    });

    // O que abre sozinho, como o tour da primeira vez, espera a barra terminar.
    glib::timeout_add_local_once(std::time::Duration::from_millis(if opens { opening::WHOLE } else { 0 }), move || autostart::run(&config));

    // Vive enquanto a sessão existir, mesmo sem nenhuma janela visível.
    std::mem::forget(app.hold());
    std::mem::forget((bars, apps_watch, icons, offer));
}
