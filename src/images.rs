//! Imagens que chegam de outros programas (avisos e bandeja), sempre conferidas e reduzidas.

use gtk::glib::object::Cast;
use gtk::glib::{self, Variant};
use gtk::prelude::{TextureExt, TextureExtManual};
use gtk::{cairo, gdk, gio};
use std::io::Read;
use std::path::Path;

/// Lado máximo guardado na memória.
const KEEP: i32 = 128;
/// Lado máximo aceito de fora.
const LIMIT: i32 = 4096;

/// Confere se o bloco de bytes tem mesmo o tamanho que a imagem diz ter.
fn sane(w: i32, h: i32, stride: i32, channels: i32, len: usize) -> bool {
    let ok = |n: i32| (1..=LIMIT).contains(&n);
    if !ok(w) || !ok(h) || !(channels == 3 || channels == 4) || stride < w * channels || stride > LIMIT * 8 {
        return false;
    }
    len >= stride as usize * (h as usize - 1) + (w * channels) as usize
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
    let mut all: Vec<(i32, i32, Vec<u8>)> = v.iter().take(32).filter_map(|p| p.get()).collect();
    all.retain(|(w, h, d)| sane(*w, *h, w.saturating_mul(4), 4, d.len()));
    all.sort_by_key(|(w, _, _)| (*w < size, (*w - size).abs()));
    let (w, h, data) = all.into_iter().next()?;
    texture(w, h, w * 4, gdk::MemoryFormat::A8r8g8b8, data)
}

/// Abre um arquivo de imagem indicado por outro programa.
/// Só os formatos que o GTK lê por conta própria; outros fariam abrir um programa ajudante.
pub fn from_file(path: &Path) -> Option<gdk::Texture> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 24 * 1024 * 1024 {
        return None;
    }
    let mut start = [0u8; 4];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut start)).ok()?;
    if !matches!(start, [0x89, b'P', b'N', b'G'] | [0xff, 0xd8, 0xff, _] | [b'I', b'I', 42, 0] | [b'M', b'M', 0, 42]) {
        return None;
    }
    gdk::Texture::from_filename(path).ok().map(shrink)
}

/// Desenho em SVG, que o próprio GTK pinta no tamanho certo.
pub fn drawing(path: &Path) -> Option<gio::Icon> {
    let svg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) && path.is_file();
    svg.then(|| gio::FileIcon::new(&gio::File::for_path(path)).upcast())
}

/// Miniatura cortada para cobrir `w` por `h`. Demora com fotos grandes: chame fora da interface.
pub fn thumbnail(path: &Path, w: i32, h: i32) -> Option<gdk::Texture> {
    let t = gdk::Texture::from_filename(path).ok()?;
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

/// Reduz imagens grandes para não ocupar memória à toa.
fn shrink(t: gdk::Texture) -> gdk::Texture {
    let (w, h) = (t.width(), t.height());
    if w <= KEEP && h <= KEEP {
        return t;
    }
    small(&t, w, h).unwrap_or(t)
}

fn small(t: &gdk::Texture, w: i32, h: i32) -> Option<gdk::Texture> {
    let mut data = vec![0u8; w as usize * h as usize * 4];
    t.download(&mut data, w as usize * 4);
    let src = cairo::ImageSurface::create_for_data(data, cairo::Format::ARgb32, w, h, w * 4).ok()?;
    let k = KEEP as f64 / w.max(h) as f64;
    let (nw, nh) = (((w as f64 * k) as i32).max(1), ((h as f64 * k) as i32).max(1));
    draw(&src, nw, nh, k, (0.0, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::glib::prelude::ToVariant;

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
