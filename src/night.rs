//! Luz noturna: deixa a tela mais quente à noite. Quem muda a cor é o wlsunset, um programa pequeno
//! que só roda com a opção ligada e que é baixado quando ela é ligada pela primeira vez.

use crate::config::Night;

pub const PROGRAM: &str = "wlsunset";

pub fn args(n: &Night) -> Option<Vec<String>> {
    let time = |m: i32| format!("{:02}:{:02}", m / 60, m % 60);
    // Meia hora para a cor mudar aos poucos.
    n.on.then(|| ["-t", &n.warmth.to_string(), "-s", &time(n.from), "-S", &time(n.to), "-d", "1800"].map(String::from).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horarios_do_wlsunset() {
        let n = Night { on: true, warmth: 3800, from: 19 * 60 + 30, to: 7 * 60 };
        assert_eq!(args(&n).unwrap().join(" "), "-t 3800 -s 19:30 -S 07:00 -d 1800");
        assert_eq!(args(&Night { on: false, ..n }), None);
    }
}
