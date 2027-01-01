//! Imagens que chegam de outros programas (avisos e bandeja), sempre conferidas e reduzidas.

use gtk::glib::object::Cast;
use gtk::glib::{self, Variant};
use gtk::prelude::{TextureExt, TextureExtManual};
use gtk::{cairo, gdk, gio};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// Lado máximo guardado na memória.
const KEEP: i32 = 128;
/// Lado máximo aceito de fora.
const LIMIT: i32 = 4096;
const FILE: u64 = 24 * 1024 * 1024;
const RAW: usize = FILE as usize;

/// Confere se o bloco de bytes tem mesmo o tamanho que a imagem diz ter.
fn sane(w: i32, h: i32, stride: i32, channels: i32, len: usize) -> bool {
    let ok = |n: i32| (1..=LIMIT).contains(&n);
    if !ok(w) || !ok(h) || !(channels == 3 || channels == 4) || stride < w * channels || stride > LIMIT * 8 {
        return false;
    }
    len <= RAW && stride as usize * h as usize <= RAW && len >= stride as usize * (h as usize - 1) + (w * channels) as usize
}

fn texture(w: i32, h: i32, stride: i32, format: gdk::MemoryFormat, mut data: Vec<u8>) -> Option<gdk::Texture> {
    // O GTK exige a última linha completa.
    data.resize(stride as usize * h as usize, 0);
    let t = gdk::MemoryTexture::new(w, h, format, &glib::Bytes::from_owned(data), stride as usize);
    Some(shrink(t.upcast()))
}

/// Imagem no formato dos avisos: (iiibiiay).
pub fn from_notice(v: &Variant) -> Option<gdk::Texture> {
    let (w, h, stride, alpha, bits, channels, data) = v.get::<(i32, i32, i32, bool, i32, i32, Vec<u8>)>()?;
    if bits != 8 || channels != if alpha { 4 } else { 3 } || !sane(w, h, stride, channels, data.len()) {
        return None;
    }
    texture(w, h, stride, if alpha { gdk::MemoryFormat::R8g8b8a8 } else { gdk::MemoryFormat::R8g8b8 }, data)
}

/// Ícones da bandeja: a(iiay), ARGB. Escolhe o menor que ainda cubra `size`.
pub fn from_tray(v: &Variant, size: i32) -> Option<gdk::Texture> {
    let (w, h, data) = v
        .iter()
        .take(32)
        .filter_map(|p| p.get::<(i32, i32, Vec<u8>)>())
        .filter(|(w, h, d)| sane(*w, *h, w.saturating_mul(4), 4, d.len()))
        .min_by_key(|(w, _, _)| (*w < size, (*w - size).abs()))?;
    texture(w, h, w * 4, gdk::MemoryFormat::A8r8g8b8, data)
}

/// Confere e lê o mesmo arquivo, uma vez. Uma troca entre a consulta e a abertura não nos
/// deixa presos em um FIFO nem faz o descodificador abrir um caminho diferente.
pub fn read_regular(path: &Path, cap: u64) -> Option<Vec<u8>> {
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(path).ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() || meta.len() > cap {
        return None;
    }
    let mut data = Vec::new();
    f.take(cap + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 <= cap).then_some(data)
}

/// As dimensões da única imagem de um TIFF clássico, sem confiar no descodificador para alocar memória.
fn tiff_size(data: &[u8]) -> Option<(u32, u32)> {
    let little = match data.get(..4)? {
        [b'I', b'I', 42, 0] => true,
        [b'M', b'M', 0, 42] => false,
        _ => return None,
    };
    let two = |at: usize| {
        let b = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let four = |at: usize| {
        let b = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let ifd = four(4)? as usize;
    if ifd < 8 {
        return None;
    }
    let n = two(ifd)? as usize;
    let first = ifd.checked_add(2)?;
    let end = first.checked_add(n.checked_mul(12)?)?;
    if four(end)? != 0 {
        return None; // um TIFF de várias páginas pode esconder uma imagem grande em outra página
    }
    let (mut width, mut height) = (None, None);
    for i in 0..n {
        let at = first + i * 12;
        let tag = two(at)?;
        if !matches!(tag, 256 | 257) {
            continue;
        }
        let value = match (two(at + 2)?, four(at + 4)?) {
            (3, 1) => u32::from(two(at + 8)?),
            (4, 1) => four(at + 8)?,
            _ => return None,
        };
        let slot = if tag == 256 { &mut width } else { &mut height };
        if slot.replace(value).is_some() {
            return None;
        }
    }
    Some((width?, height?))
}

fn raster_size(data: &[u8]) -> Option<(u32, u32)> {
    crate::cover::size(data).or_else(|| tiff_size(data))
}

/// Abre somente PNG, JPEG ou TIFF com dimensões e tamanho limitados, a partir dos bytes já conferidos.
pub fn from_file(path: &Path) -> Option<gdk::Texture> {
    let data = read_regular(path, FILE)?;
    let (w, h) = raster_size(&data)?;
    if !(1..=LIMIT as u32).contains(&w) || !(1..=LIMIT as u32).contains(&h) || u64::from(w) * u64::from(h) * 4 > RAW as u64 {
        return None;
    }
    let texture = gdk::Texture::from_bytes(&glib::Bytes::from_owned(data)).ok()?;
    // Também confere o resultado, caso o descodificador tenha escolhido uma imagem diferente.
    if texture.width() > LIMIT || texture.height() > LIMIT || i64::from(texture.width()) * i64::from(texture.height()) * 4 > RAW as i64 {
        return None;
    }
    Some(shrink(texture))
}

/// Desenho em SVG, em bytes limitados e sem manter o caminho fornecido pelo aplicativo.
pub fn drawing(path: &Path) -> Option<gio::Icon> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        return None;
    }
    let data = read_regular(path, 1024 * 1024)?;
    Some(gio::BytesIcon::new(&glib::Bytes::from_owned(data)).upcast())
}

/// Papel de parede pode ser a foto inteira de um celular (50 megapixels ou mais), mas não deve abrir imagens arbitrariamente
/// grandes, formatos demais ou arquivos especiais no processo da interface.
const WALL_FILE: u64 = 64 << 20;
const WALL_BYTES: u64 = 512 << 20;

fn wallpaper_size(w: u32, h: u32) -> bool {
    (1..=16384).contains(&w) && (1..=16384).contains(&h) && u64::from(w) * u64::from(h) * 4 <= WALL_BYTES
}

pub fn wallpaper_texture(path: &Path) -> Option<gdk::Texture> {
    let data = read_regular(path, WALL_FILE)?;
    let (w, h) = raster_size(&data)?;
    if !wallpaper_size(w, h) {
        return None;
    }
    let t = gdk::Texture::from_bytes(&glib::Bytes::from_owned(data)).ok()?;
    wallpaper_size(t.width().try_into().ok()?, t.height().try_into().ok()?).then_some(t)
}

/// Miniatura cortada para cobrir `w` por `h`. Demora com fotos grandes: chame fora da interface.
pub fn thumbnail(path: &Path, w: i32, h: i32) -> Option<gdk::Texture> {
    let t = wallpaper_texture(path)?;
    let (iw, ih) = (t.width(), t.height());
    let mut data = vec![0u8; iw as usize * ih as usize * 4];
    t.download(&mut data, iw as usize * 4);
    drop(t);
    let src = cairo::ImageSurface::create_for_data(data, cairo::Format::ARgb32, iw, ih, iw * 4).ok()?;
    let k = f64::max(w as f64 / iw as f64, h as f64 / ih as f64);
    draw(&src, w, h, k, ((w as f64 - iw as f64 * k) / 2.0, (h as f64 - ih as f64 * k) / 2.0))
}

fn draw(src: &cairo::ImageSurface, w: i32, h: i32, k: f64, at: (f64, f64)) -> Option<gdk::Texture> {
    let mut dst = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    {
        let cr = cairo::Context::new(&dst).ok()?;
        cr.translate(at.0, at.1);
        cr.scale(k, k);
        cr.set_source_surface(src, 0.0, 0.0).ok()?;
        cr.source().set_filter(cairo::Filter::Good);
        cr.paint().ok()?;
    }
    let stride = dst.stride() as usize;
    let bytes = glib::Bytes::from_owned(dst.data().ok()?.to_vec());
    Some(gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::B8g8r8a8Premultiplied, &bytes, stride).upcast())
}

/// Reduz uma imagem crua do compositor (BGRX) para o maior lado caber em `most`. Devolve também o tamanho original.
pub fn reduce(data: &[u8], w: i32, h: i32, most: i32) -> Option<(gdk::Texture, (i32, i32))> {
    if w <= 0
        || h <= 0
        || most <= 0
        || (w as usize).checked_mul(h as usize)?.checked_mul(4)? != data.len()
        || i64::from(w) * i64::from(h) * 4 > i64::from(i32::MAX)
    {
        return None;
    }
    let (x, y, iw, ih) = without_shadow(data, w, h);
    let k = (most as f64 / iw.max(ih) as f64).min(1.0);
    let (nw, nh) = (((iw as f64 * k) as i32).max(1), ((ih as f64 * k) as i32).max(1));
    // Só a parte cheia é copiada.
    let row = |r: i32| ((r * w + x) * 4) as usize..((r * w + x + iw) * 4) as usize;
    let part: Vec<u8> = (y..y + ih).flat_map(|r| data[row(r)].iter().copied()).collect();
    let src = cairo::ImageSurface::create_for_data(part, cairo::Format::Rgb24, iw, ih, iw * 4).ok()?;
    Some((draw(&src, nw, nh, k, (0.0, 0.0))?, (iw, ih)))
}

/// Aplicativos que desenham a própria moldura deixam em volta uma margem para a sombra, que chega toda preta.
/// Só corta se os quatro lados tiverem essa margem e ela for estreita; na dúvida, fica a imagem inteira.
fn without_shadow(data: &[u8], w: i32, h: i32) -> (i32, i32, i32, i32) {
    const MOST: i32 = 90;
    let black = |x: i32, y: i32| {
        let at = ((y * w + x) * 4) as usize;
        data[at..at + 3] == [0, 0, 0]
    };
    let run = |n: i32, f: &dyn Fn(i32) -> bool| (0..n.min(MOST + 1)).take_while(|i| f(*i)).count() as i32;
    let left = run(w, &|i| black(i, h / 2));
    let right = run(w, &|i| black(w - 1 - i, h / 2));
    let top = run(h, &|i| black(w / 2, i));
    let bottom = run(h, &|i| black(w / 2, h - 1 - i));
    let edges = (0..w).all(|x| black(x, 0) && black(x, h - 1)) && (0..h).all(|y| black(0, y) && black(w - 1, y));
    let fits = [left, right, top, bottom].iter().all(|m| (1..=MOST).contains(m)) && left + right < w && top + bottom < h;
    if edges && fits { (left, top, w - left - right, h - top - bottom) } else { (0, 0, w, h) }
}

/// Imagem para uma linha de lista, com no máximo `high` de altura.
pub fn fit_row(t: gdk::Texture, high: i32) -> gdk::Texture {
    let (w, h) = (t.width(), t.height());
    let most = if h > w { high } else { (w as i64 * high as i64 / h.max(1) as i64).min(high as i64 * 3) as i32 };
    if w.max(h) <= most { t } else { small(&t, w, h, most).unwrap_or(t) }
}

/// Reduz imagens grandes para não ocupar memória à toa.
fn shrink(t: gdk::Texture) -> gdk::Texture {
    let (w, h) = (t.width(), t.height());
    if w <= KEEP && h <= KEEP {
        return t;
    }
    small(&t, w, h, KEEP).unwrap_or(t)
}

pub fn small(t: &gdk::Texture, w: i32, h: i32, most: i32) -> Option<gdk::Texture> {
    let mut data = vec![0u8; w as usize * h as usize * 4];
    t.download(&mut data, w as usize * 4);
    let src = cairo::ImageSurface::create_for_data(data, cairo::Format::ARgb32, w, h, w * 4).ok()?;
    let k = most as f64 / w.max(h) as f64;
    let (nw, nh) = (((w as f64 * k) as i32).max(1), ((h as f64 * k) as i32).max(1));
    draw(&src, nw, nh, k, (0.0, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::glib::prelude::ToVariant;

    #[test]
    fn corta_a_margem_da_sombra() {
        // 6 x 5, com uma janela de 3 x 2 a partir de (2, 1).
        let mut d = vec![0u8; 6 * 5 * 4];
        for y in 1..3 {
            for x in 2..5 {
                d[(y * 6 + x) * 4] = 255;
            }
        }
        assert_eq!(without_shadow(&d, 6, 5), (2, 1, 3, 2));
        // Toda preta, ou com algo encostado na borda: não corta.
        assert_eq!(without_shadow(&[0; 6 * 5 * 4], 6, 5), (0, 0, 6, 5));
        d[0] = 1;
        assert_eq!(without_shadow(&d, 6, 5), (0, 0, 6, 5));
    }

    #[test]
    fn wallpaper_and_screen_capture_sizes_are_bounded() {
        assert!(wallpaper_size(7680, 4320));
        assert!(wallpaper_size(8160, 6120));
        assert!(!wallpaper_size(16384, 16384));
        assert!(!wallpaper_size(0, 100));
        assert!(reduce(&[0; 4], 2, 2, 100).is_none());
        assert!(reduce(&[], -1, 100, 100).is_none());
    }

    #[test]
    fn reads_only_bounded_regular_files() {
        let path = std::env::temp_dir().join(format!("wind-image-{}", glib::uuid_string_random()));
        std::fs::write(&path, b"12345").unwrap();
        assert_eq!(read_regular(&path, 5), Some(b"12345".to_vec()));
        assert!(read_regular(&path, 4).is_none());
        std::fs::remove_file(&path).unwrap();
        assert!(read_regular(&path, 5).is_none());
        assert!(read_regular(Path::new("/dev/zero"), 10).is_none());
    }

    #[test]
    fn checks_tiff_dimensions_before_decoding() {
        let mut data = b"II\x2a\0\x08\0\0\0\x02\0".to_vec();
        // Largura 64 e altura 32, ambas SHORT, uma por campo.
        data.extend([0, 1, 3, 0, 1, 0, 0, 0, 64, 0, 0, 0]);
        data.extend([1, 1, 3, 0, 1, 0, 0, 0, 32, 0, 0, 0]);
        data.extend([0, 0, 0, 0]);
        assert_eq!(raster_size(&data), Some((64, 32)));
        assert!(raster_size(&data[..20]).is_none());
        let end = data.len() - 4;
        data[end] = 1;
        assert!(raster_size(&data).is_none());
    }

    #[test]
    fn recusa_imagem_com_tamanho_mentiroso() {
        assert!(sane(2, 2, 8, 4, 16));
        assert!(sane(2, 2, 9, 3, 15));
        assert!(!sane(2, 2, 8, 4, 15));
        assert!(!sane(-1, 2, 8, 4, 999));
        assert!(!sane(100_000, 100_000, 400_000, 4, 16));
        assert!(!sane(10, 10, 4, 4, 4000));
        assert!(!sane(2, 2, 8, 9, 999));
        let bad = (64i32, 64i32, 256i32, true, 8i32, 4i32, vec![0u8; 10]).to_variant();
        assert!(from_notice(&bad).is_none());
        assert!(from_notice(&"texto".to_variant()).is_none());
    }
}
