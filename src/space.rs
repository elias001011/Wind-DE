//! Contas com arquivos: tamanho escrito para gente e soma de pastas.

/// Tamanho como as lojas e os discos escrevem: 1 GB é um bilhão de bytes.
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    let (v, unit) = match bytes {
        0..1_000 => return format!("{bytes} bytes"),
        1_000..1_000_000 => (b / 1e3, "KB"),
        1_000_000..1_000_000_000 => (b / 1e6, "MB"),
        1_000_000_000..1_000_000_000_000 => (b / 1e9, "GB"),
        _ => (b / 1e12, "TB"),
    };
    // Uma casa só onde ela diz alguma coisa.
    let text = if v < 10.0 && unit != "KB" { format!("{v:.1}").replace(".0", "") } else { format!("{v:.0}") };
    format!("{} {unit}", text.replace('.', ","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_sizes() {
        for (b, t) in [
            (12, "12 bytes"),
            (4_200, "4 KB"),
            (3_400_000, "3,4 MB"),
            (2_000_000_000, "2 GB"),
            (62_109_253_632, "62 GB"),
            (1_500_000_000_000, "1,5 TB"),
        ] {
            assert_eq!(size(b), t);
        }
    }
}
