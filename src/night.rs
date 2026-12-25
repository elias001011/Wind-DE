//! Luz noturna: deixa a tela mais quente à noite. Quem muda a cor é o wlsunset, um programa pequeno
//! que só roda com a opção ligada e que é baixado quando ela é ligada pela primeira vez.

use crate::config::{Config, Night};
use crate::system;
use std::cell::RefCell;
use std::process::{Child, Command, Stdio};

pub const PROGRAM: &str = "wlsunset";

#[derive(Default)]
pub struct Light {
    running: RefCell<Option<(Night, Child)>>,
}

impl Light {
    pub fn apply(&self, config: &Config) {
        let want = config.get().night;
        let mut now = self.running.borrow_mut();
        if want.on && now.as_ref().is_some_and(|(n, _)| *n == want) {
            return;
        }
        if let Some((_, mut child)) = now.take() {
            stop(child.id() as i32);
            let _ = child.wait();
        } else {
            // A interface recomeçou (outro monitor, por exemplo) e o de antes continua rodando.
            leftover().into_iter().for_each(stop);
        }
        if !want.on || !system::has(PROGRAM) {
            return;
        }
        let child = Command::new(PROGRAM).args(args(&want)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        match child {
            Ok(c) => *now = Some((want, c)),
            Err(e) => eprintln!("wind-shell: luz noturna: {e}"),
        }
    }
}

fn args(n: &Night) -> [String; 8] {
    let time = |m: i32| format!("{:02}:{:02}", m / 60, m % 60);
    // Meia hora para a cor mudar aos poucos.
    ["-t", &n.warmth.to_string(), "-s", &time(n.from), "-S", &time(n.to), "-d", "1800"].map(String::from)
}

fn stop(pid: i32) {
    unsafe { libc::kill(pid, libc::SIGTERM) };
}

/// Cópias abertas por esta mesma interface antes de recomeçar.
fn leftover() -> Vec<i32> {
    let me = std::process::id();
    let children = std::fs::read_to_string(format!("/proc/{me}/task/{me}/children")).unwrap_or_default();
    let ours = |pid: &i32| std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|n| n.trim() == PROGRAM);
    children.split_whitespace().filter_map(|p| p.parse().ok()).filter(ours).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horarios_do_wlsunset() {
        let n = Night { on: true, warmth: 3800, from: 19 * 60 + 30, to: 7 * 60 };
        assert_eq!(args(&n).join(" "), "-t 3800 -s 19:30 -S 07:00 -d 1800");
    }
}
