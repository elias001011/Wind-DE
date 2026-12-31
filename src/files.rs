//! Busca de arquivos pelo nome na pasta pessoal.
//! Roda só enquanto a pessoa digita: não existe índice nem serviço em segundo plano.

use crate::apps::fold;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const MAX_DEPTH: u8 = 7;
const MAX_TIME: Duration = Duration::from_millis(700);
const SKIP: [&str; 6] = ["node_modules", "target", "snap", "__pycache__", "steamapps", "venv"];

#[derive(Clone)]
pub struct Found {
    pub path: PathBuf,
    pub is_dir: bool,
}

/// `ticket` muda a cada tecla; quando muda, a busca antiga para na hora.
pub fn search(home: PathBuf, query: String, limit: usize, ticket: Arc<AtomicU64>, mine: u64) -> Vec<Found> {
    let q = fold(query.trim());
    if q.is_empty() || limit == 0 { return Vec::new(); }
    let start = Instant::now();
    let mut dirs = VecDeque::from([(home, 0u8)]);
    let mut hits: Vec<(u8, u8, Found)> = Vec::new();
    'search: while let Some((dir, depth)) = dirs.pop_front() {
        if ticket.load(Ordering::Relaxed) != mine {
            return Vec::new();
        }
        if start.elapsed() > MAX_TIME {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            // Uma única pasta pode ter milhares de itens: não espere ela acabar para cancelar.
            if ticket.load(Ordering::Relaxed) != mine {
                return Vec::new();
            }
            if start.elapsed() > MAX_TIME {
                break 'search;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            // file_type não segue atalhos, então não há risco de laço infinito.
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            let key = fold(&name);
            if let Some(at) = key.find(&q) {
                let rank = if at == 0 {
                    0
                } else if !key[..at].ends_with(char::is_alphanumeric) {
                    1
                } else {
                    2
                };
                // Só guarda os melhores resultados pedidos, inclusive quando a palavra é muito comum.
                let at = hits.partition_point(|(r, d, _)| (*r, *d) <= (rank, depth));
                if at < limit {
                    hits.insert(at, (rank, depth, Found { path: e.path(), is_dir }));
                    if hits.len() > limit { hits.pop(); }
                }
            }
            if is_dir && depth < MAX_DEPTH && !SKIP.contains(&name.as_str()) {
                dirs.push_back((e.path(), depth + 1));
            }
        }
    }
    hits.into_iter().map(|(_, _, f)| f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acha_por_nome_e_pula_ocultos() {
        let dir = std::env::temp_dir().join(format!("wind-teste-{}", std::process::id()));
        for d in ["a/b", ".oculta", "node_modules"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        for f in ["a/b/Relatório.txt", "relatorio-final.md", ".oculta/relatorio", "node_modules/relatorio.js"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let ticket = Arc::new(AtomicU64::new(1));
        let hits = search(dir.clone(), "RELATORIO".into(), 10, ticket.clone(), 1);
        let names: Vec<_> = hits.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["relatorio-final.md", "Relatório.txt"]);
        let only = search(dir.clone(), "RELATORIO".into(), 1, ticket.clone(), 1);
        assert_eq!(only[0].path.file_name().unwrap(), "relatorio-final.md");
        assert!(search(dir.clone(), "".into(), 10, ticket.clone(), 1).is_empty());
        assert!(search(dir.clone(), "relatorio".into(), 0, ticket.clone(), 1).is_empty());
        // Busca trocada por outra mais nova não devolve nada.
        assert!(search(dir.clone(), "relatorio".into(), 10, ticket, 0).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
