//! Programas prontos que a Wind liga e desliga junto com uma opção: a luz noturna, o teclado na tela e
//! o leitor de tela. Com a opção desligada nenhum deles roda.

use crate::system;
use gtk::glib;
use std::cell::RefCell;
use std::process::{Child, Command, Stdio};

pub struct Helper {
    program: &'static str,
    running: RefCell<Option<(Vec<String>, Child)>>,
}

impl Helper {
    pub fn new(program: &'static str) -> Self {
        Helper { program, running: RefCell::default() }
    }

    /// Deixa rodando com estes argumentos, ou parado com `None`. Não faz nada se já estiver assim.
    pub fn set(&self, args: Option<Vec<String>>) {
        let mut now = self.running.borrow_mut();
        if let (Some(args), Some((old, child))) = (&args, now.as_mut())
            && args == old
            && matches!(child.try_wait(), Ok(None))
        {
            return;
        }
        if let Some((_, mut child)) = now.take() {
            signal(child.id() as i32, libc::SIGTERM);
            // O leitor se despede antes de sair, e a interface não pode ficar parada por isso.
            std::thread::spawn(move || child.wait());
        } else {
            // A interface recomeçou (outro monitor, por exemplo) e o de antes continua rodando.
            for pid in leftover(self.program) {
                signal(pid, libc::SIGTERM);
                // Sem isto ele ficaria na lista de processos até a sessão acabar.
                std::thread::spawn(move || unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) });
            }
        }
        let Some(args) = args.filter(|_| system::has(self.program)) else { return };
        match Command::new(self.program).args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            Ok(c) => *now = Some((args, c)),
            Err(e) => eprintln!("wind-shell: {}: {e}", self.program),
        }
    }

    pub fn running(&self) -> bool {
        self.running.borrow_mut().as_mut().is_some_and(|(_, c)| matches!(c.try_wait(), Ok(None)))
    }

    /// Um programa que acabou de abrir ainda não escuta sinais, e o sinal o encerraria.
    pub fn signal_soon(&self, number: i32) {
        if let Some((_, child)) = &*self.running.borrow() {
            let pid = child.id() as i32;
            glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || signal(pid, number));
        }
    }

    pub fn signal(&self, number: i32) {
        if let Some((_, child)) = &*self.running.borrow() {
            signal(child.id() as i32, number);
        }
    }
}

fn signal(pid: i32, number: i32) {
    unsafe { libc::kill(pid, number) };
}

/// Cópias abertas por esta mesma interface antes de recomeçar.
fn leftover(program: &str) -> Vec<i32> {
    let me = std::process::id();
    let children = std::fs::read_to_string(format!("/proc/{me}/task/{me}/children")).unwrap_or_default();
    // O sistema só guarda os 15 primeiros caracteres do nome.
    let short = &program[..program.len().min(15)];
    let ours = |pid: &i32| std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|n| n.trim() == short);
    children.split_whitespace().filter_map(|p| p.parse().ok()).filter(ours).collect()
}
