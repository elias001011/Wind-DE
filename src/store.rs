//! A loja do GNOME continua aberta, ocupando uns 200 MB, depois que a janela fecha.
//! Quando ela termina o que estava fazendo, a Wind a encerra de verdade.

use gtk::glib;
use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::time::Duration;

pub const APP_ID: &str = "org.gnome.Software";
const STEP: u64 = 5;
/// Tempo parada até ser encerrada. Um download em andamento gasta processador e zera a conta.
const REST: u64 = 30;

/// Chame quando a última janela da loja fechar. `open` diz se ela voltou.
pub fn closed(open: impl Fn() -> bool + 'static) {
    glib::spawn_future_local(async move {
        let mut last = HashMap::new();
        let mut rest = 0;
        loop {
            glib::timeout_future(Duration::from_secs(STEP)).await;
            if open() {
                return;
            }
            let now = work();
            if !now.keys().any(|(name, _)| name == "gnome-software") {
                return;
            }
            rest = if now == last { rest + STEP } else { 0 };
            last = now;
            if rest >= REST {
                return quit(last.keys().filter(|k| k.0 == "gnome-software").map(|k| k.1).collect());
            }
        }
    });
}

/// Processador gasto até agora pela loja e por quem instala para ela.
fn work() -> HashMap<(String, i32), u64> {
    let mut out = HashMap::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let Some((name, spent)) = std::fs::read_to_string(e.path().join("stat")).ok().and_then(|s| stat(&s)) else { continue };
        if ["gnome-software", "flatpak-system-", "packagekitd", "apt-get", "dpkg"].contains(&name.as_str()) {
            out.insert((name, pid), spent);
        }
    }
    out
}

/// Nome e tempo de processador de uma linha de `/proc/<pid>/stat`. Quem já terminou não conta.
fn stat(line: &str) -> Option<(String, u64)> {
    let (before, after) = line.rsplit_once(") ")?;
    let f: Vec<&str> = after.split(' ').collect();
    if f.first() == Some(&"Z") {
        return None;
    }
    Some((before.split_once('(')?.1.into(), f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?))
}

fn quit(pids: Vec<i32>) {
    use std::os::unix::fs::MetadataExt;
    let me = std::fs::metadata("/proc/self").map(|m| m.uid()).ok();
    let own = pids.iter().filter(|p| std::fs::metadata(format!("/proc/{p}")).map(|m| m.uid()).ok() == me);
    let r = Command::new("kill").args(own.map(i32::to_string)).stdin(Stdio::null()).stderr(Stdio::null()).status();
    if let Err(e) = r {
        eprintln!("wind-shell: loja: {e}");
    }
}

#[test]
fn reads_the_processor_time() {
    let line = "12 (gnome-software) S 1 12 12 0 -1 4194304 9 0 0 0 150 25 0 0 20 0 9 0 100 0 0";
    assert_eq!(stat(line), Some(("gnome-software".into(), 175)));
    assert_eq!(stat(&line.replace(") S", ") Z")), None);
}
