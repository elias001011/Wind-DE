//! Idioma da interface: os textos da Wind. As funções ficam em `wind_ui::i18n`, com os textos das peças comuns.

pub use wind_ui::i18n::*;

const OWN: &str = include_str!("../idiomas/en.po");

/// Chamado no começo do programa.
pub fn start() {
    load(OWN);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_translated() {
        assert!(read(OWN).len() > 500);
        assert_eq!(untranslated(concat!(env!("CARGO_MANIFEST_DIR"), "/src").as_ref(), &[OWN, ENGLISH]), Vec::<String>::new());
    }

    /// Os nomes dos atalhos ficam em uma tabela, longe do `tr`.
    #[test]
    fn shortcut_names_are_translated() {
        let table: Table = [OWN, ENGLISH].into_iter().flat_map(read).collect();
        let names = crate::keys::GROUPS.iter().map(|g| g.0).chain(crate::keys::all().map(|k| k.title));
        let missing: Vec<&str> = names.filter(|n| !table.contains_key(n)).collect();
        assert!(missing.is_empty(), "sem tradução: {missing:#?}");
    }

    /// O ajudante de administrador recusa em português, e a janela traduz.
    #[test]
    fn refusals_are_translated() {
        let table: Table = [OWN, ENGLISH].into_iter().flat_map(read).collect();
        let said = include_str!("../data/atualizar/wind-sistema").split("recusar \"").skip(1).filter_map(|t| t.split('"').next());
        let said = said.map(|t| t.split(": $").next().unwrap_or(t)).filter(|t| !t.is_empty() && !t.starts_with('$'));
        let missing: Vec<&str> = said.filter(|t| !table.contains_key(t)).collect();
        assert!(missing.is_empty(), "sem tradução: {missing:#?}");
    }

    /// Biblioteca nova precisa entrar na lista de licenças: `licencas/gerar.py` refaz.
    #[test]
    fn licences_are_up_to_date() {
        let list = include_str!("../licencas/terceiros.txt");
        let field = |t: &str, k: &str| Some(t.split_once(&format!("{k} = \""))?.1.split('"').next()?.to_string());
        for p in include_str!("../Cargo.lock").split("[[package]]").filter(|p| p.contains("source = ")) {
            let line = format!("\n{} {}: ", field(p, "name").unwrap(), field(p, "version").unwrap());
            assert!(list.contains(&line), "falta em terceiros.txt: {line}");
        }
    }
}
