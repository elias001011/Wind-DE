//! Memória que transborda: a comprimida, que é do sistema, e o arquivo no disco, que a pessoa liga em Armazenamento.
//! Aqui só se lê. Quem cria, muda e tira o arquivo é o ajudante, que também decide se ele cabe no disco.

use std::path::Path;

/// Os tamanhos que o ajudante aceita, em GB.
const SIZES: [u64; 5] = [2, 4, 8, 16, 32];
const NOTE: &str = "# Swap no disco, ligado nas configurações da Wind: ";
const FILES: [&str; 2] = ["/swapfile", "/swap/swapfile"];

/// Em bytes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Use {
    pub total: u64,
    pub used: u64,
}

/// O que está em uso agora: na memória comprimida e no arquivo.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Now {
    pub zram: Option<Use>,
    pub file: Option<Use>,
}

pub fn now() -> Now {
    read(&std::fs::read_to_string("/proc/swaps").unwrap_or_default())
}

fn read(swaps: &str) -> Now {
    let mut out = Now::default();
    for l in swaps.lines().skip(1) {
        let f: Vec<&str> = l.split_whitespace().collect();
        let [name, _, total, used, ..] = f[..] else { continue };
        let kb = |t: &str| t.parse::<u64>().unwrap_or(0) * 1024;
        let slot = match name {
            n if n.starts_with("/dev/zram") => &mut out.zram,
            n if FILES.contains(&n) => &mut out.file,
            _ => continue,
        };
        let u = slot.get_or_insert_default();
        u.total += kb(total);
        u.used += kb(used);
    }
    out
}

/// O tamanho escolhido, em GB. Depois de voltar a uma cópia do sistema, quem sabe é a marca, que não volta no tempo.
pub fn chosen() -> Option<u64> {
    let mark = std::fs::read_to_string("/var/cache/wind/swap").ok().and_then(|t| t.trim().parse().ok());
    mark.or_else(|| written(&std::fs::read_to_string("/etc/fstab").unwrap_or_default()))
}

fn written(fstab: &str) -> Option<u64> {
    fstab.lines().find_map(|l| l.strip_prefix(NOTE)?.strip_suffix(" GB")?.parse().ok())
}

/// O disco do sistema aceita? O arquivo de outro programa fica com quem o fez.
pub fn possible() -> bool {
    let info = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let kind = info.lines().filter(|l| l.split(' ').nth(4) == Some("/")).filter_map(|l| l.split_once(" - ")?.1.split(' ').next()).last();
    let kind_ok = matches!(kind, Some("btrfs" | "ext4" | "xfs"));
    chosen().is_some() || kind_ok && !Path::new("/swap").exists() && !Path::new("/swapfile").exists()
}

/// Os tamanhos que cabem, com a mesma folga que o ajudante exige, e o de agora.
pub fn sizes(free: u64, total: u64, now: Option<u64>) -> Vec<u64> {
    let keep = (total / 10).clamp(5_000_000_000, 20_000_000_000);
    let free = free + (now.unwrap_or(0) << 30);
    SIZES.into_iter().filter(|s| now == Some(*s) || free >= keep + (s << 30)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_is_in_use() {
        let text = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n\
                    /dev/zram0                              partition\t8388604\t\t1024\t\t100\n\
                    /swap/swapfile                          file\t\t4194300\t\t0\t\t10\n\
                    /dev/sda3                               partition\t99\t\t9\t\t-2\n";
        let n = read(text);
        assert_eq!(n.zram, Some(Use { total: 8388604 * 1024, used: 1024 * 1024 }));
        assert_eq!(n.file, Some(Use { total: 4194300 * 1024, used: 0 }));
        assert_eq!(read(""), Now::default());
    }

    #[test]
    fn reads_the_choice() {
        assert_eq!(written(&format!("UUID=a / ext4 noatime 0 1\n{NOTE}8 GB\n/swapfile none swap nofail,pri=10 0 0\n")), Some(8));
        assert_eq!(written("/swapfile none swap sw 0 0\n"), None);
        // O texto que se procura é o que o ajudante escreve.
        let helper = include_str!("../data/atualizar/wind-sistema");
        assert!(helper.contains(&format!("AVISO_SWAP='{}'", NOTE.trim_end_matches(": "))));
        assert!(helper.contains("2 | 4 | 8 | 16 | 32 | nao)"));
    }

    #[test]
    fn offers_only_what_fits() {
        let gb = 1_000_000_000;
        assert_eq!(sizes(400 * gb, 500 * gb, None), SIZES);
        assert_eq!(sizes(30 * gb, 100 * gb, None), [2, 4, 8, 16]);
        assert_eq!(sizes(6 * gb, 100 * gb, None), [] as [u64; 0]);
        // O arquivo de agora conta como espaço livre, e o tamanho dele aparece sempre.
        assert_eq!(sizes(6 * gb, 100 * gb, Some(8)), [2, 4, 8]);
        assert_eq!(sizes(0, 100 * gb, Some(32)), [2, 4, 8, 16, 32]);
    }
}
