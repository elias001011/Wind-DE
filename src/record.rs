//! Gravação da tela, pelo wf-recorder: ele lê a imagem direto do compositor, sem permissão especial, e o vídeo é
//! comprimido pela placa. Nada disto existe fora de uma gravação.

use crate::audio;
use crate::capture::{new_file, usual_folder};
use crate::i18n::tr;
use crate::icon::Icon;
use crate::notices::Notices;
use crate::proxy::Proxy;
use crate::ui::px;
use crate::{dialog, system};
use gtk::prelude::*;
use gtk::{cairo, gdk, gio, glib};
use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

const PROGRAM: &str = "wf-recorder";
/// Quem falha antes disto não chegou a gravar: tenta de outro jeito.
const TRIAL: Duration = Duration::from_millis(1500);

pub struct Request {
    /// x, y, largura e altura, na mesma conta do compositor.
    pub region: (i32, i32, i32, i32),
    pub monitor: Option<gdk::Monitor>,
    pub pointer: bool,
    pub sound: bool,
    pub mic: bool,
}

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
}

/// Há uma gravação em andamento? A interface não recomeça durante ela.
pub fn active() -> bool {
    ACTIVE.get()
}

struct Live {
    process: gio::Subprocess,
    stopping: Rc<Cell<bool>>,
    began: Instant,
}

/// O que fazer quando o gravador fecha.
#[derive(Debug, PartialEq)]
enum After {
    Saved,
    /// Este jeito não serve nesta máquina.
    Next,
    GiveUp,
}

/// `bytes` é o tamanho do vídeo. O gravador pode fechar sem reclamar e sem ter gravado nada: é o que acontece quando a
/// placa existe mas não comprime vídeo.
fn after(clean: bool, asked: bool, bytes: u64, lasted: Duration) -> After {
    match bytes {
        0 if asked => After::GiveUp,
        0 => After::Next,
        _ if clean || asked => After::Saved,
        _ if lasted <= TRIAL => After::Next,
        _ => After::GiveUp,
    }
}

pub struct Recorder {
    app: gtk::Application,
    notices: Rc<Notices>,
    /// O tempo e o botão de parar, que os `Bars` põem ao lado da ilha.
    pub pill: gtk::Box,
    dot: gtk::Box,
    time: gtk::Label,
    live: RefCell<Option<Live>>,
    /// Contagem antes de começar.
    count: RefCell<Option<gtk::ApplicationWindow>>,
    starting: Cell<bool>,
    cancelled: Cell<bool>,
    /// O compressor que funcionou da última vez.
    good: Cell<usize>,
}

/// Os jeitos de comprimir, do mais leve para o que sempre funciona.
fn encoders() -> Vec<Vec<String>> {
    let mut cards: Vec<PathBuf> = std::fs::read_dir("/dev/dri")
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains("renderD")).collect())
        .unwrap_or_default();
    cards.sort();
    let text = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut out: Vec<Vec<String>> = cards
        .iter()
        .map(|c| {
            let mut a = text(&["-c", "h264_vaapi", "-b", "0", "-p", "qp=24", "-r", "60"]);
            a.extend(["-F".into(), "scale_vaapi=format=nv12:out_range=tv:out_color_matrix=bt709".into()]);
            a.extend(["-d".into(), c.to_string_lossy().into_owned()]);
            a
        })
        .collect();
    // Pelo processador. Um pouco menos de quadros, para sobrar para o que está na tela.
    out.push(text(&[
        "-c",
        "libx264",
        "-p",
        "preset=veryfast",
        "-p",
        "crf=21",
        "-r",
        "30",
        "-F",
        "scale=out_range=tv:out_color_matrix=bt709,format=yuv420p",
    ]));
    out
}

/// O vídeo precisa de medidas pares.
fn even((x, y, w, h): (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    (x, y, (w & !1).max(16), (h & !1).max(16))
}

/// "0:42", "12:05" ou "1:02:09".
fn elapsed(s: u64) -> String {
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

impl Recorder {
    pub fn new(app: &gtk::Application, notices: Rc<Notices>) -> Rc<Self> {
        let pill = gtk::Box::builder().spacing(px(12)).visible(false).build();
        let dot = gtk::Box::builder().css_classes(["record-dot"]).valign(gtk::Align::Center).halign(gtk::Align::Center).build();
        let time = gtk::Label::builder().css_classes(["island-time"]).build();
        let stop = gtk::Button::builder()
            .child(&Icon::new("stop", px(20)))
            .css_classes(["record-stop"])
            .tooltip_text(tr("Parar de gravar"))
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .build();
        let me = Rc::new(Recorder {
            app: app.clone(),
            notices,
            pill,
            dot,
            time,
            live: RefCell::default(),
            count: RefCell::default(),
            starting: Cell::default(),
            cancelled: Cell::default(),
            good: Cell::default(),
        });
        let weak = Rc::downgrade(&me);
        stop.connect_clicked(move |_| {
            if let Some(me) = weak.upgrade() {
                me.stop();
            }
        });
        me.pill.append(&me.dot);
        me.pill.append(&me.time);
        me.pill.append(&stop);
        me
    }

    /// Para o que estiver em andamento. Falso quando não há nada para parar.
    pub fn stop(&self) -> bool {
        if let Some(w) = self.count.take() {
            w.destroy();
            return true;
        }
        let live = self.live.borrow();
        let Some(l) = &*live else {
            if self.starting.get() {
                self.cancelled.set(true);
                return true;
            }
            return false;
        };
        if !l.stopping.replace(true) {
            l.process.send_signal(libc::SIGINT);
        }
        true
    }

    pub fn start(self: &Rc<Self>, request: Request) {
        if self.starting.replace(true) { return; }
        self.cancelled.set(false);
        ACTIVE.set(true);
        let me = self.clone();
        glib::spawn_future_local(async move {
            if (system::has(PROGRAM) || me.download().await) && !me.cancelled.get()
                && me.count_down(&request).await && !me.cancelled.get()
            {
                me.record(request).await;
            }
            me.starting.set(false);
            ACTIVE.set(false);
        });
    }

    async fn download(&self) -> bool {
        let lines = [tr("A gravação usa um programa que ainda não está instalado. A senha é pedida uma vez.").to_string()];
        if !dialog::ask("wind-gravador", "video", tr("Baixar o gravador de tela?"), &lines, &[], tr("Baixar")).await {
            return false;
        }
        match system::run(&["instalar", "gravador"]).await {
            Ok(()) => self.say(tr("O gravador está pronto. Escolha de novo o que gravar.")),
            Err(e) if !e.is_empty() => self.say(&e),
            Err(_) => {}
        }
        // A escolha de antes pode não valer mais: a pessoa abre a barra de novo.
        false
    }

    fn say(&self, text: &str) {
        self.notices.say("video", tr("Gravação de tela"), text, None);
    }

    /// 3, 2, 1 no monitor que vai ser gravado. Falso se a pessoa desistiu.
    async fn count_down(self: &Rc<Self>, r: &Request) -> bool {
        let w = gtk::ApplicationWindow::builder().application(&self.app).css_classes(["wind-popup"]).build();
        w.init_layer_shell();
        w.set_namespace(Some("wind-contagem"));
        w.set_layer(Layer::Overlay);
        w.set_exclusive_zone(-1);
        w.set_keyboard_mode(KeyboardMode::None);
        w.set_monitor(r.monitor.as_ref());
        let l = gtk::Label::builder().css_classes(["record-count"]).build();
        l.set_size_request(px(180), px(180));
        w.set_child(Some(&l));
        // O mouse passa direto: dá para arrumar a tela enquanto conta.
        w.connect_map(|w| {
            if let Some(s) = w.surface() {
                s.set_input_region(Some(&cairo::Region::create()));
            }
        });
        *self.count.borrow_mut() = Some(w.clone());
        for n in (1..=3).rev() {
            l.set_label(&n.to_string());
            w.present();
            glib::timeout_future(Duration::from_millis(800)).await;
            if self.count.borrow().as_ref() != Some(&w) {
                return false;
            }
        }
        self.count.take();
        w.destroy();
        // Um instante para o número sair da tela.
        glib::timeout_future(Duration::from_millis(80)).await;
        true
    }

    async fn record(self: &Rc<Self>, r: Request) {
        let (folder, name) = (tr("Gravações"), tr("Gravação de %Y-%m-%d %H-%M-%S"));
        let Ok(file) = new_file(&usual_folder(glib::UserDirectory::Videos, folder), name, "mp4") else {
            return self.say(tr("Não consegui criar o arquivo do vídeo."));
        };
        // Computador e microfone juntos passam por uma mistura, que sai no fim.
        let mix = if r.sound && r.mic { audio::Mix::new().await } else { None };
        if self.cancelled.get() || (r.sound && r.mic && mix.is_none()) {
            let _ = std::fs::remove_file(&file);
            if let Some(m) = mix { m.close().await; }
            if !self.cancelled.get() { self.say(tr("A gravação parou antes da hora. Confira o espaço em disco e tente de novo.")); }
            return;
        }
        let sound = match (r.sound, r.mic) {
            (true, true) if mix.is_some() => Some(audio::MIX),
            (true, _) => Some("@DEFAULT_MONITOR@"),
            (false, true) => Some("@DEFAULT_SOURCE@"),
            _ => None,
        };
        // O gravador sempre pede o ponteiro. Sem ele, o pedido passa por nós, que mudamos só isso.
        let proxy = if r.pointer { None } else { Proxy::start().ok() };
        if !r.pointer && proxy.is_none() {
            let _ = std::fs::remove_file(&file);
            if let Some(m) = mix { m.close().await; }
            return self.say(tr("A gravação parou antes da hora. Confira o espaço em disco e tente de novo."));
        }
        let (x, y, w, h) = even(r.region);
        let all = encoders();
        let first = self.good.get().min(all.len() - 1);
        let size = || std::fs::metadata(&file).map_or(0, |m| m.len());
        let mut done = false;
        for (i, how) in all.iter().enumerate().skip(first) {
            // Se a interface cair, o gravador recebe o mesmo aviso de parar e fecha o vídeo direito.
            let mut args: Vec<OsString> =
                ["setpriv", "--pdeathsig", "INT", PROGRAM, "-y", "-D", "-g", &format!("{x},{y} {w}x{h}")].map(Into::into).to_vec();
            args.extend(how.iter().map(Into::into));
            for p in ["color_range=tv", "colorspace=bt709", "color_primaries=bt709", "color_trc=bt709"] {
                args.extend(["-p", p].map(OsString::from));
            }
            if let Some(s) = sound {
                args.push(format!("--audio={s}").into());
            }
            args.extend(["-f".into(), file.clone().into_os_string()]);
            let args: Vec<_> = args.iter().map(OsString::as_os_str).collect();
            let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE);
            if let Some(p) = &proxy {
                launcher.setenv("WAYLAND_DISPLAY", &p.name, true);
            }
            let Ok(process) = launcher.spawn(&args) else { break };
            let began = Instant::now();
            let stopping = Rc::new(Cell::new(false));
            *self.live.borrow_mut() = Some(Live { process: process.clone(), stopping: stopping.clone(), began });
            self.show();
            let ended = process.wait_future().await;
            self.live.take();
            let clean = ended.is_ok() && process.has_exited() && process.exit_status() == 0;
            match after(clean, stopping.get(), size(), began.elapsed()) {
                After::Next => continue,
                After::Saved => {
                    self.good.set(i);
                    done = true;
                }
                After::GiveUp => {}
            }
            break;
        }
        self.pill.set_visible(false);
        drop(proxy);
        if let Some(m) = mix {
            m.close().await;
        }
        if done {
            return self.notices.file(None, "video", tr("Gravação de tela"), tr("Salva em Vídeos"), &file);
        }
        if size() == 0 {
            let _ = std::fs::remove_file(&file);
        }
        self.say(tr("A gravação parou antes da hora. Confira o espaço em disco e tente de novo."));
    }

    /// Mostra o tempo, uma vez por segundo, só enquanto grava.
    fn show(self: &Rc<Self>) {
        self.time.set_label(&elapsed(0));
        if self.pill.is_visible() {
            return;
        }
        self.pill.set_visible(true);
        let me = self.clone();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            if !me.pill.is_visible() {
                return glib::ControlFlow::Break;
            }
            // Conta de quando o jeito atual começou: o que não gravou nada não entra.
            if let Some(l) = &*me.live.borrow() {
                me.time.set_label(&elapsed(l.began.elapsed().as_secs()));
            }
            glib::ControlFlow::Continue
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_and_size() {
        assert_eq!([elapsed(42), elapsed(725), elapsed(3729)], ["0:42", "12:05", "1:02:09"]);
        assert_eq!(even((3, 5, 641, 361)), (3, 5, 640, 360));
        assert_eq!(even((0, 0, 1, 1)), (0, 0, 16, 16));
        // O último jeito não depende de placa nenhuma.
        assert!(encoders().last().unwrap().contains(&"libx264".to_string()));
    }

    #[test]
    fn a_recorder_that_saves_nothing_gives_way_to_the_next() {
        let secs = Duration::from_secs;
        // Placa sem compressão: fecha "bem" depois de quase três segundos, sem arquivo.
        assert_eq!(after(true, false, 0, secs(3)), After::Next);
        assert_eq!(after(false, false, 0, secs(0)), After::Next);
        assert_eq!(after(true, true, 0, secs(1)), After::GiveUp);
        assert_eq!(after(true, true, 9000, secs(60)), After::Saved);
        // Parado por nós, ele pode não sair com zero.
        assert_eq!(after(false, true, 9000, secs(60)), After::Saved);
        // Caiu no meio: o que já foi gravado fica, sem recomeçar por cima.
        assert_eq!(after(false, false, 9000, secs(60)), After::GiveUp);
        assert_eq!(after(false, false, 48, secs(1)), After::Next);
    }
}
