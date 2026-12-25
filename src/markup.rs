//! Limpa o texto que vem nos avisos: aceita negrito, itálico e sublinhado, e mostra o resto como texto.

/// Tamanho máximo lido de um aviso.
const LIMIT: usize = 4000;

pub fn escape(s: &str) -> String {
    gtk::glib::markup_escape_text(s).to_string()
}

/// Corta sem quebrar uma letra no meio e tira caracteres de controle.
pub fn cut(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect()
}

/// Reconhece uma entidade no começo do texto e devolve o tamanho dela.
fn entity(s: &str) -> Option<usize> {
    let end = s[1..].find(';').filter(|e| *e <= 8)? + 1;
    let name = &s[1..end];
    let known = matches!(name, "amp" | "lt" | "gt" | "quot" | "apos");
    let number = |d: &str, base| u32::from_str_radix(d, base).ok().and_then(char::from_u32).is_some_and(|c| !c.is_control());
    let coded = match name.strip_prefix('#') {
        Some(d) => match d.strip_prefix(['x', 'X']) {
            Some(h) => number(h, 16),
            None => number(d, 10),
        },
        None => false,
    };
    (known || coded).then_some(end + 1)
}

/// Texto pronto para o Pango, sempre bem formado.
pub fn clean(raw: &str) -> String {
    let raw = cut(raw.trim(), LIMIT);
    let mut out = String::with_capacity(raw.len() + 16);
    let mut open: Vec<&'static str> = Vec::new();
    let mut rest = raw.as_str();
    while let Some(c) = rest.chars().next() {
        if c == '&' {
            let n = entity(rest);
            out.push_str(if let Some(n) = n { &rest[..n] } else { "&amp;" });
            rest = &rest[n.unwrap_or(1)..];
            continue;
        }
        if c == '<'
            && let Some(end) = rest.find('>')
        {
            let tag = rest[1..end].trim().trim_end_matches('/').trim();
            let closing = tag.starts_with('/');
            let name = tag.trim_start_matches('/').split_whitespace().next().unwrap_or("").to_ascii_lowercase();
            let kept = ["b", "i", "u"].into_iter().find(|k| *k == name);
            // Links e imagens somem, mas o texto de dentro fica.
            let ignored = matches!(name.as_str(), "a" | "img" | "p" | "span" | "font" | "strong" | "em");
            let line = name == "br";
            if kept.is_some() || ignored || line {
                match kept {
                    Some(k) if !closing => {
                        out.push_str(&format!("<{k}>"));
                        open.push(k);
                    }
                    Some(k) if open.last() == Some(&k) => {
                        out.push_str(&format!("</{k}>"));
                        open.pop();
                    }
                    _ if line => out.push('\n'),
                    _ => {}
                }
                rest = &rest[end + 1..];
                continue;
            }
        }
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
    while let Some(k) = open.pop() {
        out.push_str(&format!("</{k}>"));
    }
    if gtk::pango::parse_markup(&out, '\0').is_ok() { out } else { escape(&raw) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mantem_so_o_que_e_seguro() {
        assert_eq!(clean("Oi <b>Ana</b> &amp; Zé"), "Oi <b>Ana</b> &amp; Zé");
        assert_eq!(clean("1 < 2 & 3 > 2"), "1 &lt; 2 &amp; 3 &gt; 2");
        assert_eq!(clean("<a href=\"http://x\">link</a> <img src='y'/>fim"), "link fim");
        assert_eq!(clean("a<br/>b"), "a\nb");
        assert_eq!(clean("<script>x</script>"), "&lt;script&gt;x&lt;/script&gt;");
    }

    #[test]
    fn conserta_marcas_abertas_ou_trocadas() {
        assert_eq!(clean("<b>aberto"), "<b>aberto</b>");
        assert_eq!(clean("<b><i>x</b></i>"), "<b><i>x</i></b>");
        assert_eq!(clean("solto</b>"), "solto");
        assert_eq!(clean("&naoexiste; &#0; &#65;"), "&amp;naoexiste; &amp;#0; &#65;");
        assert_eq!(clean("&"), "&amp;");
        assert_eq!(clean("fim é&"), "fim é&amp;");
    }

    #[test]
    fn texto_enorme_e_cortado() {
        assert!(clean(&"á".repeat(100_000)).chars().count() <= LIMIT);
        assert_eq!(cut("ab\u{7}c\nd", 4), "abc\n");
    }
}
