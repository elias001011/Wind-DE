//! A capa da música: de um arquivo, escrita no próprio aviso ou num endereço da internet, como o Spotify manda.
//!
//! Quem diz onde ela está é o tocador, então nada é aceito sem conferir. Da internet: só https, nunca a rede de casa,
//! sem seguir desvios, com limite de tempo e de tamanho. Vale para todos: só PNG e JPEG, e o tamanho da imagem é lido
//! antes de abri-la. Tudo aqui demora: chame fora da interface.

use crate::images;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::io::{Read, Write};
use std::net::{IpAddr, ToSocketAddrs};
use std::process::{Command, Stdio};

/// O maior arquivo aceito, do computador e da internet.
const FILE: u64 = 24 << 20;
const WEB: u64 = 6 << 20;
/// O maior lado aceito.
const SIDE: u32 = 6000;

pub fn on_web(uri: &str) -> bool {
    uri.starts_with("https://")
}

/// A capa, já reduzida para caber em `most`.
pub fn read(uri: &str, most: i32) -> Option<gdk::Texture> {
    let data = if let Some(d) = uri.strip_prefix("data:") {
        glib::base64_decode(d.split_once(";base64,")?.1)
    } else if on_web(uri) {
        fetch(uri)?
    } else {
        let path = gio::File::for_uri(uri).path()?;
        images::read_regular(&path, FILE)?
    };
    let (w, h) = size(&data)?;
    if !(1..=SIDE).contains(&w) || !(1..=SIDE).contains(&h) {
        return None;
    }
    let t = gdk::Texture::from_bytes(&glib::Bytes::from_owned(data)).ok()?;
    let (w, h) = (t.width(), t.height());
    if w.max(h) > most { images::small(&t, w, h, most) } else { Some(t) }
}

/// O tamanho que um PNG ou um JPEG diz ter. Outros formatos são recusados: abririam um programa ajudante.
pub(crate) fn size(d: &[u8]) -> Option<(u32, u32)> {
    let two = |at: usize| Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?) as u32);
    if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        if d.get(8..16)? != b"\0\0\0\rIHDR" {
            return None;
        }
        let four = |at: usize| Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?));
        return Some((four(16)?, four(20)?));
    }
    if !d.starts_with(&[0xff, 0xd8, 0xff]) {
        return None;
    }
    let mut at = 2;
    loop {
        if *d.get(at)? != 0xff {
            return None;
        }
        match *d.get(at + 1)? {
            0xff => at += 1,
            0x01 | 0xd0..=0xd8 => at += 2,
            0xc4 | 0xc8 | 0xcc => at += 2 + two(at + 2)? as usize,
            0xc0..=0xcf => return Some((two(at + 7)?, two(at + 5)?)),
            0xd9 | 0xda => return None,
            _ => at += 2 + two(at + 2)? as usize,
        }
    }
}

/// O nome do servidor, se o endereço for dos que podemos abrir: https, na porta de sempre, sem usuário nem número.
fn host(uri: &str) -> Option<&str> {
    let rest = uri.strip_prefix("https://")?;
    let clean = uri.len() <= 2048 && uri.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\\' | b'<' | b'>'));
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let named = host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        && host.rsplit('.').next().is_some_and(|l| l.len() >= 2 && l.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-'));
    (clean && named && host.contains('.') && !host.starts_with(['-', '.'])).then_some(host)
}

/// Fica na internet de todos, e não nesta máquina nem na rede dela?
fn public(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_documentation()
                || v.is_multicast()
                || o[0] == 0
                || o[0] >= 240
                || (o[0] == 100 && o[1] & 0xc0 == 64)
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && o[1] & 0xfe == 18))
        }
        // Só a faixa comum. De fora ficam os que carregam um endereço antigo por dentro (Teredo e 6to4).
        IpAddr::V6(v) => {
            let s = v.segments();
            s[0] & 0xe000 == 0x2000 && s[0] != 0x2002 && !(s[0] == 0x2001 && (s[1] == 0 || s[1] == 0xdb8))
        }
    }
}

fn fetch(uri: &str) -> Option<Vec<u8>> {
    let host = host(uri)?;
    let mut config = String::new();
    // Nos testes, a pasta de um servidor daqui faz o papel da internet.
    let url = match std::env::var("WIND_CAPA_TESTE") {
        Ok(base) => format!("{base}{}", &uri["https://".len() + host.len()..]),
        Err(_) => {
            let all: Vec<IpAddr> = (host, 443).to_socket_addrs().ok()?.map(|a| a.ip()).collect();
            if all.is_empty() || !all.iter().all(public) {
                return None;
            }
            // O endereço conferido é o usado: perguntar de novo poderia trazer outro.
            let ips: Vec<String> = all.iter().map(|ip| if ip.is_ipv6() { format!("[{ip}]") } else { ip.to_string() }).collect();
            config += &format!("resolve = \"{host}:443:{}\"\nproto = \"=https\"\n", ips.join(","));
            uri.to_string()
        }
    };
    config += &format!("url = \"{url}\"\n");
    let mut child = Command::new("curl")
        .args(["--disable", "--silent", "--fail", "--globoff", "--noproxy", "*", "--connect-timeout", "4", "--max-time", "10"])
        .args(["--max-filesize", &WEB.to_string(), "--user-agent", "Wind", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let _ = child.stdin.take()?.write_all(config.as_bytes());
    let mut data = Vec::new();
    // Quem não diz o tamanho antes também para no limite.
    let read = child.stdout.take()?.take(WEB + 1).read_to_end(&mut data);
    if data.len() as u64 > WEB {
        let _ = child.kill();
    }
    let ok = child.wait().ok()?.success();
    (ok && read.is_ok() && data.len() as u64 <= WEB).then_some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_plain_https_addresses() {
        assert_eq!(host("https://i.scdn.co/image/ab67616d"), Some("i.scdn.co"));
        for bad in [
            "http://i.scdn.co/a",
            "https://eu@i.scdn.co/a",
            "https://i.scdn.co:8080/a",
            "https://127.0.0.1/a",
            "https://2130706433/a",
            "https://0x7f.1/a",
            "https://[::1]/a",
            "https://localhost/a",
            "https://-x.co/a",
            "https://i.scdn.co/a\"\noutput = \"/tmp/x",
            "https://i.scdn.co/a b",
        ] {
            assert_eq!(host(bad), None, "{bad}");
        }
    }

    #[test]
    fn never_reaches_the_local_network() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.0.1",
            "172.20.0.1",
            "169.254.169.254",
            "100.100.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
            "2002:a00:1::",
        ] {
            assert!(!public(&ip.parse().unwrap()), "{ip}");
        }
        assert!(["151.101.2.248", "2a04:4e42::760"].iter().all(|ip| public(&ip.parse().unwrap())));
    }

    #[test]
    fn reads_the_size_before_opening() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 1, 0, 0, 0, 0, 0, 9]);
        assert_eq!(size(&png), Some((65536, 9)));
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc2, 0, 17, 8, 2, 128, 1, 224, 3];
        assert_eq!(size(&jpeg), Some((480, 640)));
        assert!([&jpeg[..9], b"GIF89a", b"<svg", b"", &[0xff, 0xd8, 0xff, 0xda]].iter().all(|d| size(d).is_none()));
    }
}
