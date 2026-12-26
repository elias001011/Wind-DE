//! Idioma da interface. O código é escrito em português, que é também a chave da tradução.
//! Em qualquer outro idioma aparece o inglês, de `idiomas/en.po`.

use std::collections::HashMap;
use std::sync::OnceLock;

/// Textos das peças comuns.
pub const ENGLISH: &str = include_str!("../idiomas/en.po");

pub type Table = HashMap<&'static str, &'static str>;

/// A tradução do programa, além da das peças comuns.
static MORE: OnceLock<&str> = OnceLock::new();

/// Junta a tradução do programa. Chame no começo, antes de qualquer texto.
pub fn load(english: &'static str) {
    let _ = MORE.set(english);
}

/// Vazio quando a pessoa usa português: nada é lido nem guardado.
fn table() -> Option<&'static Table> {
    static TABLE: OnceLock<Option<Table>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            (!portuguese()).then(|| MORE.get().into_iter().fold(read(ENGLISH), |all, more| all.into_iter().chain(read(more)).collect()))
        })
        .as_ref()
}

/// Segue o idioma da sessão. Nos testes automáticos é sempre português.
pub fn portuguese() -> bool {
    static PT: OnceLock<bool> = OnceLock::new();
    *PT.get_or_init(|| cfg!(any(test, feature = "testes")) || speaks(|k| std::env::var(k).ok()))
}

/// Um ambiente com estas variáveis está em português?
pub fn speaks(var: impl Fn(&str) -> Option<String>) -> bool {
    let get = |k| var(k).filter(|v| !v.is_empty());
    let Some(locale) = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(get) else { return false };
    // Como no gettext: LANGUAGE manda, menos quando não há idioma nenhum.
    let plain = locale == "C" || locale.starts_with("C.") || locale == "POSIX";
    let first = get("LANGUAGE").filter(|_| !plain).unwrap_or(locale);
    first.split(':').next().is_some_and(|l| l == "pt" || l.starts_with("pt_") || l.starts_with("pt."))
}

/// O texto no idioma da pessoa.
pub fn tr(text: &'static str) -> &'static str {
    table().and_then(|t| t.get(text).copied()).unwrap_or(text)
}

/// O mesmo para um texto que chegou pronto, como o motivo que o ajudante de administrador dá.
pub fn known(text: &str) -> &str {
    table().and_then(|t| t.get(text).copied()).unwrap_or(text)
}

/// Troca cada "{}" pelo próximo valor, ou "{1}", "{2}" pelo valor daquela posição.
pub fn fill(text: &str, values: &[String]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let (mut rest, mut next) = (text, 0);
    while let Some((before, after)) = rest.split_once('{') {
        let Some((at, end)) = after.split_once('}') else { break };
        out.push_str(before);
        let i = at.parse().map_or(next, |n: usize| n.saturating_sub(1));
        out.push_str(values.get(i).map_or("", |v| v));
        next += 1;
        rest = end;
    }
    out + rest
}

/// Como `format!`, com o texto traduzido antes. Só aceita "{}".
#[macro_export]
macro_rules! tf {
    ($text:literal $(, $value:expr)* $(,)?) => {
        $crate::i18n::fill($crate::i18n::tr($text), &[$($value.to_string()),*])
    };
}

/// Lê pares de `msgid` e `msgstr` de uma linha só, que é como o arquivo é escrito.
pub fn read(po: &'static str) -> Table {
    let mut out = Table::new();
    let mut id = "";
    for line in po.lines() {
        let quoted = |l: &'static str| l.trim().strip_prefix('"').and_then(|l| l.strip_suffix('"'));
        if let Some(t) = line.strip_prefix("msgid ").and_then(quoted) {
            id = clean(t);
        } else if let Some(t) = line.strip_prefix("msgstr ").and_then(quoted)
            && !id.is_empty()
            && !t.is_empty()
        {
            out.insert(id, clean(t));
        }
    }
    out
}

/// Desfaz os sinais de escape. Quase nenhum texto tem, e esses poucos ficam guardados à parte.
fn clean(t: &'static str) -> &'static str {
    if t.contains('\\') { Box::leak(t.replace("\\n", "\n").replace("\\\"", "\"").replace("\\\\", "\\").into_boxed_str()) } else { t }
}

/// Confere a tradução: todo texto marcado nos arquivos de `src` precisa estar em uma das listas, com os mesmos espaços
/// para valores. Devolve o que falta. É para o teste de cada programa, junto com `ENGLISH`, a lista das peças comuns.
pub fn untranslated(src: &std::path::Path, lists: &[&'static str]) -> Vec<String> {
    let table: Table = lists.iter().flat_map(|po| read(po)).collect();
    let uneven = table.iter().filter(|(pt, en)| pt.matches('{').count() != en.matches('{').count());
    let mut missing: Vec<String> = uneven.map(|(pt, _)| pt.to_string()).collect();
    let mut dirs = vec![src.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for f in std::fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path()) {
            if f.is_dir() {
                dirs.push(f);
                continue;
            }
            let code = std::fs::read_to_string(&f).unwrap_or_default();
            let code = code.split("#[cfg(test)]\nmod tests").next().unwrap_or_default();
            for start in ["tr(\"", "tf!(\"", "title: \""] {
                for (at, _) in code.match_indices(start) {
                    // "str(" e parecidos não são a nossa.
                    if code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let text = code[at + start.len()..].split('"').next().unwrap_or_default().replace("\\n", "\n");
                    if !table.contains_key(text.as_str()) {
                        missing.push(text);
                    }
                }
            }
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_session_language() {
        let with = |vars: &[(&str, &str)]| speaks(|k| vars.iter().find(|v| v.0 == k).map(|v| v.1.to_string()));
        assert!(
            with(&[("LANG", "pt_BR.UTF-8")])
                && with(&[("LANG", "pt_PT.UTF-8")])
                && with(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "pt_BR:en")])
        );
        assert!(!with(&[]) && !with(&[("LANG", "C.UTF-8"), ("LANGUAGE", "pt")]) && !with(&[("LANG", "es_ES.UTF-8")]));
        assert!(
            with(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "pt_BR.UTF-8")]) && !with(&[("LANG", "pt_BR.UTF-8"), ("LC_ALL", "en_US.UTF-8")])
        );
    }

    #[test]
    fn fills_in_any_order() {
        let v = ["a".to_string(), "b".to_string()];
        assert_eq!(fill("{} de {}", &v), "a de b");
        assert_eq!(fill("{2}: {1}!", &v), "b: a!");
        assert_eq!(tf!("Versão {}", 3), "Versão 3");
    }

    #[test]
    fn everything_is_translated() {
        assert_eq!(untranslated(concat!(env!("CARGO_MANIFEST_DIR"), "/src").as_ref(), &[ENGLISH]), Vec::<String>::new());
    }
}
