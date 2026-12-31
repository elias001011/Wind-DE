//! Menu do botão direito na área de trabalho, com os ícones ligados ou não.
//! O compositor avisa do clique, mas não diz onde foi. Uma janela transparente, que só existe enquanto o menu
//! está aberto, descobre onde o mouse está e recebe o clique de fora.

use crate::config::Config;
use crate::i18n::tr;
use crate::notices::Notices;
use crate::ui;
use crate::{apps, desk, settings_page};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// Como os aplicativos de arquivos dizem o que foi copiado, e se é para mover.
const FILES: [&str; 2] = ["x-special/gnome-copied-files", "text/uri-list"];

pub struct Ground {
    app: gtk::Application,
    config: Config,
    notices: Rc<Notices>,
    shoot: Box<dyn Fn()>,
    veils: RefCell<Vec<gtk::Window>>,
    shown: Cell<bool>,
    round: Cell<u64>,
}

impl Ground {
    pub fn new(app: &gtk::Application, config: Config, notices: Rc<Notices>, shoot: impl Fn() + 'static) -> Rc<Self> {
        Rc::new(Ground {
            app: app.clone(),
            config,
            notices,
            shoot: Box::new(shoot),
            veils: RefCell::default(),
            shown: Cell::new(false),
            round: Cell::new(0),
        })
    }

    pub fn open(self: &Rc<Self>) {
        self.close();
        let round = self.round.get();
        let Some(display) = gdk::Display::default() else { return };
        self.shown.set(false);
        for m in display.monitors().iter::<gdk::Monitor>().flatten() {
            let w = gtk::Window::builder().application(&self.app).css_classes(["wind-veil"]).build();
            w.init_layer_shell();
            w.set_namespace(Some("wind-fundo"));
            w.set_layer(Layer::Top);
            w.set_monitor(Some(&m));
            w.set_exclusive_zone(-1);
            w.set_keyboard_mode(KeyboardMode::Exclusive);
            for e in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
                w.set_anchor(e, true);
            }
            let area = gtk::Box::builder().build();
            w.set_child(Some(&area));
            let motion = gtk::EventControllerMotion::new();
            let me = Rc::downgrade(self);
            motion.connect_enter(move |_, x, y| {
                let Some(me) = me.upgrade().filter(|m| m.round.get() == round && !m.shown.replace(true)) else { return };
                let area = area.clone();
                glib::spawn_future_local(async move {
                    // O que foi copiado chega logo depois do foco, e só dá para ler com esta janela na frente.
                    glib::timeout_future(Duration::from_millis(40)).await;
                    let copied = if desk::takes_files(&me.config) {
                        glib::future_with_timeout(Duration::from_millis(300), read()).await.ok().flatten()
                    } else {
                        None
                    };
                    if me.round.get() == round && area.root().is_some() {
                        me.show(&area, (x, y), copied, round);
                    }
                });
            });
            w.add_controller(motion);
            w.present();
            self.veils.borrow_mut().push(w);
        }
        // Se o mouse não estiver em tela nenhuma, nada fica esperando.
        let me = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(700), move || {
            if let Some(me) = me.upgrade().filter(|m| m.round.get() == round && !m.shown.get()) {
                me.close();
            }
        });
    }

    fn close(&self) {
        self.round.set(self.round.get().wrapping_add(1));
        self.veils.take().into_iter().for_each(|w| w.destroy());
    }

    fn show(self: &Rc<Self>, area: &gtk::Box, at: (f64, f64), copied: Option<String>, round: u64) {
        let pop = ui::menu_at(area, at, self.entries(copied));
        let me = Rc::downgrade(self);
        pop.connect_closed(move |_| {
            let me = me.clone();
            // O item clicado roda antes.
            glib::idle_add_local_once(move || {
                if let Some(me) = me.upgrade().filter(|m| m.round.get() == round) {
                    me.close();
                }
            });
        });
    }

    fn entries(self: &Rc<Self>, copied: Option<String>) -> Vec<ui::Entry> {
        let mut all: Vec<ui::Entry> = Vec::new();
        let mut add = |text: &str, f: Box<dyn Fn()>| all.push((text.to_string(), f));
        if desk::takes_files(&self.config) {
            let me = self.clone();
            add(tr("Nova pasta"), Box::new(move || new_folder(me.notices.clone())));
            if let Some(text) = copied {
                let me = self.clone();
                add(tr("Colar"), Box::new(move || me.paste(text.clone())));
            }
            add("", Box::new(|| {}));
        }
        if let Some(t) = apps::terminal() {
            add(tr("Abrir terminal"), Box::new(move || apps::launch(&t)));
        }
        if let Some(m) = apps::monitor() {
            add(&m.display_name().to_string(), Box::new(move || apps::launch(&m)));
        }
        let me = self.clone();
        add(tr("Capturar tela"), Box::new(move || (me.shoot)()));
        add("", Box::new(|| {}));
        add(tr("Mudar plano de fundo"), Box::new(|| settings_page("aparencia")));
        add(tr("Tela"), Box::new(|| settings_page("tela")));
        add(tr("Configurações"), Box::new(|| settings_page("aparencia")));
        all
    }

    fn paste(self: &Rc<Self>, text: String) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            let left = gio::spawn_blocking(move || desk::paste(&text)).await.unwrap_or_default();
            if !left.is_empty() {
                me.notices.say("alert", tr("Nem tudo foi colado"), &tf!("Não consegui copiar: {}.", left.join(", ")), None);
            }
        });
    }
}

/// Os arquivos copiados em outro aplicativo, se houver.
async fn read() -> Option<String> {
    let clipboard = gdk::Display::default()?.clipboard();
    FILES.iter().find(|m| clipboard.formats().contain_mime_type(m))?;
    let (stream, _) = clipboard.read_future(&FILES, glib::Priority::DEFAULT).await.ok()?;
    // A área de transferência pertence a outro programa. Limita antes de
    // acumular bytes, mesmo se a origem escrever muito depressa.
    const LIMIT: usize = 1024 * 1024;
    let mut out = Vec::new();
    loop {
        let chunk = stream.read_bytes_future(64 * 1024, glib::Priority::DEFAULT).await.ok()?;
        if chunk.is_empty() {
            break;
        }
        if out.len() + chunk.len() > LIMIT {
            return None;
        }
        out.extend_from_slice(chunk.as_ref());
    }
    String::from_utf8(out).ok().filter(|t| t.contains("://"))
}

/// Pergunta o nome e cria a pasta.
fn new_folder(notices: Rc<Notices>) {
    glib::spawn_future_local(async move {
        let first = desk::free_name(tr("Nova pasta"));
        let name = crate::dialog::name("folder", tr("Nova pasta"), tr("Nome da pasta"), &first, tr("Criar"), desk::good_name).await;
        if let Some(name) = name
            && let Err(e) = desk::create_folder(&name)
        {
            notices.say("alert", tr("A pasta não foi criada"), &e.to_string(), None);
        }
    });
}
