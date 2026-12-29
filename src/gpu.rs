//! Placas de vídeo do computador, com o nome de venda, e como pedir que um programa use uma delas.

use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Debug)]
pub struct Card {
    pub name: String,
    /// Endereço no barramento, como "0000:03:00.0". Vazio nas que não são PCI.
    pub bus: String,
    /// É a que liga o computador, e a que os programas usam sem ninguém pedir.
    pub main: bool,
    /// Com o driver da própria NVIDIA, que não segue o mesmo pedido das outras.
    nvidia: bool,
    /// Memória própria, onde dá para saber.
    memory: u64,
}

impl Card {
    /// A lista pública junta as placas parecidas: "Radeon RX 7600/7600 XT/7600M XT". Numa linha cabe só a primeira.
    pub fn short(&self) -> &str {
        self.name.split('/').next().unwrap_or(&self.name).trim()
    }
}

fn root() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os("WIND_PLACAS_TESTE") {
        return d.into();
    }
    "/sys/class/drm".into()
}

pub fn all() -> Vec<Card> {
    let ids = ["/usr/share/misc/pci.ids", "/usr/share/hwdata/pci.ids"].iter().find_map(|p| std::fs::read(p).ok());
    read(&root(), &ids.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default())
}

fn read(root: &Path, ids: &str) -> Vec<Card> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root).into_iter().flatten().flatten().map(|d| d.path()).collect();
    dirs.sort();
    let is_card =
        |p: &Path| p.file_name().is_some_and(|n| n.to_string_lossy().strip_prefix("card").is_some_and(|r| r.parse::<u8>().is_ok()));
    let mut out: Vec<Card> = Vec::new();
    for d in dirs.iter().filter(|p| is_card(p)).map(|p| p.join("device")) {
        let text = |f: &str| std::fs::read_to_string(d.join(f)).ok().map(|s| s.trim().trim_start_matches("0x").to_string());
        let last = |p: PathBuf| p.canonicalize().ok().and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()));
        let (Some(vendor), Some(device)) = (text("vendor"), text("device")) else { continue };
        let bus = last(d.clone()).filter(|b| is_bus(b)).unwrap_or_default();
        if !bus.is_empty() && out.iter().any(|c| c.bus == bus) {
            continue;
        }
        out.push(Card {
            name: name(ids, &vendor, &device).unwrap_or_else(|| format!("{vendor}:{device}")),
            bus,
            main: text("boot_vga").as_deref() == Some("1"),
            nvidia: last(d.join("driver")).as_deref() == Some("nvidia"),
            memory: text("mem_info_vram_total").and_then(|t| t.parse().ok()).unwrap_or(0),
        });
    }
    out
}

/// "0000:03:00.0". O valor vai para o ambiente dos jogos.
fn is_bus(b: &str) -> bool {
    b.len() == 12 && b.bytes().enumerate().all(|(i, c)| [b':', b':', b'.'].contains(&c) == [4, 7, 10].contains(&i)) && {
        b.bytes().filter(u8::is_ascii_hexdigit).count() == 9
    }
}

/// Nome da placa na lista pública de aparelhos PCI.
fn name(ids: &str, vendor: &str, device: &str) -> Option<String> {
    let mut lines = ids.lines().skip_while(|l| !l.starts_with(vendor));
    let maker = lines.next()?.split_once("  ")?.1;
    let name =
        lines.take_while(|l| l.starts_with('\t') || l.starts_with('#')).find_map(|l| l.strip_prefix('\t')?.strip_prefix(device))?.trim();
    // O nome de venda fica entre colchetes: "Navi 33 [Radeon RX 7600/7600 XT]".
    let short = |s: &str| s.rsplit_once('[').and_then(|(_, r)| r.split(']').next()).unwrap_or(s).to_string();
    let maker = short(maker);
    Some(format!("{} {}", maker.split(['/', ' ']).next().unwrap_or(&maker), short(name)))
}

/// A mais forte, quando ela não é a que os programas já usam. `None` também quando não dá para ter certeza.
pub fn strongest(all: &[Card]) -> Option<&Card> {
    let strength = |c: &Card| if c.nvidia { u64::MAX } else { c.memory };
    let main = all.iter().find(|c| c.main)?;
    let best = all.iter().max_by_key(|c| strength(c))?;
    (!best.main && !best.bus.is_empty() && strength(best) > strength(main).saturating_mul(3) / 2).then_some(best)
}

/// O que pôr no ambiente de um programa para ele usar esta placa.
pub fn env(card: &Card) -> Vec<(&'static str, String)> {
    if card.nvidia {
        return vec![
            ("__NV_PRIME_RENDER_OFFLOAD", "1".into()),
            ("__GLX_VENDOR_LIBRARY_NAME", "nvidia".into()),
            ("__VK_LAYER_NV_optimus", "NVIDIA_only".into()),
        ];
    }
    vec![("DRI_PRIME", format!("pci-{}", card.bus.replace([':', '.'], "_")))]
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDS: &str = "# x\n1001  Outra\n\t7480  Errada\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t15d8  Picasso [Radeon Vega Mobile Series]\n\t\t1002 1  Sub\n\t7480  Navi 33 [Radeon RX 7600/7600 XT]\n10de  NVIDIA Corporation\n\t1c8d  GP107M [GeForce GTX 1050 Mobile]\n8086  Intel Corporation\n";

    #[test]
    fn finds_the_name_on_the_box() {
        assert_eq!(name(IDS, "1002", "7480").unwrap(), "AMD Radeon RX 7600/7600 XT");
        assert_eq!(name(IDS, "10de", "1c8d").unwrap(), "NVIDIA GeForce GTX 1050 Mobile");
        assert_eq!(name(IDS, "1002", "ffff"), None);
        assert_eq!(name("", "1002", "7480"), None);
    }

    #[test]
    fn reads_two_cards_and_picks_the_strong_one() {
        let dir = std::env::temp_dir().join(format!("wind-placas-{}", std::process::id()));
        let make = |n: &str, bus: &str, files: &[(&str, &str)], driver: &str| {
            let real = dir.join("pci").join(bus);
            let drv = dir.join("drivers").join(driver);
            std::fs::create_dir_all(&real).unwrap();
            std::fs::create_dir_all(&drv).unwrap();
            files.iter().for_each(|(f, t)| std::fs::write(real.join(f), t).unwrap());
            std::fs::create_dir_all(dir.join("drm").join(n)).unwrap();
            std::os::unix::fs::symlink(&real, dir.join("drm").join(n).join("device")).unwrap();
            std::os::unix::fs::symlink(&drv, real.join("driver")).unwrap();
        };
        let vega = [("vendor", "0x1002\n"), ("device", "0x15d8\n"), ("boot_vga", "1\n"), ("mem_info_vram_total", "2147483648\n")];
        make("card1", "0000:05:00.0", &vega, "amdgpu");
        make("card0", "0000:01:00.0", &[("vendor", "0x10de\n"), ("device", "0x1c8d\n"), ("boot_vga", "0\n")], "nvidia");
        std::fs::create_dir_all(dir.join("drm/card1-HDMI-A-1")).unwrap();
        let all = read(&dir.join("drm"), IDS);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            all.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["NVIDIA GeForce GTX 1050 Mobile", "AMD Radeon Vega Mobile Series"]
        );
        assert_eq!(Card { name: "AMD Radeon RX 7600/7600 XT".into(), ..all[0].clone() }.short(), "AMD Radeon RX 7600");
        assert_eq!(strongest(&all), Some(&all[0]));
        assert_eq!(env(&all[1]), [("DRI_PRIME", "pci-0000_05_00_0".to_string())]);
        assert_eq!(env(&all[0])[0].0, "__NV_PRIME_RENDER_OFFLOAD");
        // Com a placa forte já no comando, ou uma placa só, não há o que trocar.
        let card = |main, memory| Card { name: String::new(), bus: "0000:01:00.0".into(), main, nvidia: false, memory };
        assert_eq!(strongest(&[card(true, 8 << 30), card(false, 512 << 20)]), None);
        assert_eq!(strongest(&[card(true, 8 << 30)]), None);
        assert!(is_bus("0000:03:00.0") && !is_bus("../../../etc") && !is_bus("0000:03:00:0x"));
    }
}
