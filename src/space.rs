//! Tamanhos escritos para gente.

/// Como as lojas e os discos escrevem: 1 GB é um bilhão de bytes. Zero fica vazio.
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    let (v, unit) = match bytes {
        0 => return String::new(),
        ..1_000_000 => ((b / 1e3).max(1.0), "kB"),
        ..1_000_000_000 => (b / 1e6, "MB"),
        ..1_000_000_000_000 => (b / 1e9, "GB"),
        _ => (b / 1e12, "TB"),
    };
    // Uma casa só onde ela diz alguma coisa.
    let small = v < 10.0 && matches!(unit, "GB" | "TB");
    format!("{} {unit}", if small { format!("{v:.1}") } else { format!("{v:.0}") }.replace('.', ","))
}

/// "412.5 MB", como os programas escrevem.
pub fn parse(text: &str) -> u64 {
    let text = text.replace('\u{a0}', " ");
    let mut parts = text.split_whitespace();
    let n: f64 = parts.next().and_then(|n| n.replace(',', ".").parse().ok()).unwrap_or(0.0);
    let k = match parts.next().and_then(|u| u.chars().next()) {
        Some('k' | 'K') => 1e3,
        Some('M') => 1e6,
        Some('G') => 1e9,
        Some('T') => 1e12,
        _ => 1.0,
    };
    (n * k) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_sizes() {
        for (b, t) in [
            (0, ""),
            (120, "1 kB"),
            (3_400_000, "3 MB"),
            (2_000_000_000, "2,0 GB"),
            (62_109_253_632, "62 GB"),
            (1_500_000_000_000, "1,5 TB"),
        ] {
            assert_eq!(size(b), t);
        }
        assert_eq!(parse("412.5 MB"), 412_500_000);
        assert_eq!(parse("1,3\u{a0}GB"), 1_300_000_000);
    }
}
