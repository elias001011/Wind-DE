//! O que a busca do menu acha nas configurações: o nome das páginas e do que há nelas, em português e em inglês.
//! São só estas palavras. Nenhuma página é montada para procurar.

use super::PAGES;
use crate::apps::fold;
use crate::i18n::tr;

/// Uma página que a busca achou. `id` é o que `wind-shell configuracoes` abre.
#[derive(Clone)]
pub struct Found {
    pub id: &'static str,
    pub icon: &'static str,
    pub title: &'static str,
}

/// Página, e o que as pessoas escrevem quando querem chegar nela. Cada item é procurado do começo de uma palavra dele.
const WORDS: [(&str, &str); 21] = [
    (
        "aparencia",
        "tema claro escuro preto, cor de destaque, fonte, letra, papel de parede, plano de fundo, animações, personalizar, \
         theme light dark black, accent color, font, wallpaper, background, animations, appearance",
    ),
    ("dock", "barra de tarefas, ocultar a dock, transparência, ilha, hide the dock, taskbar, panel, transparency"),
    ("menu", "clima, tempo, previsão, favoritos, botão da wind, tecla super, pesquisa, start menu, weather, forecast, search"),
    ("janelas", "áreas de trabalho, encaixar, sombra, ícones na área de trabalho, windows, workspaces, snap, tiling, desktop icons"),
    (
        "tela",
        "monitor, resolução, taxa de atualização, hz, luz noturna, brilho, escala, rotação, captura de tela, print, foto da tela, \
         display, screen, resolution, refresh rate, night light, scale, screenshot, print screen",
    ),
    ("som", "áudio, volume, microfone, alto-falante, fone, sound, audio, microphone, speaker, headphones"),
    ("energia", "bateria, suspender, desempenho, apagar a tela, tampa, botão de ligar, power, battery, suspend, sleep, performance, lid"),
    ("hora", "fuso horário, relógio, calendário, língua, inglês, português, time zone, clock, language, english, portuguese"),
    ("teclado", "touchpad, ponteiro, cursor, digitação, copiar e colar, histórico, keyboard, mouse, pointer, typing, clipboard, history"),
    ("atalhos", "teclas, comando, botão de atalhos, shortcuts, hotkeys, keybindings, command"),
    (
        "acessibilidade",
        "lupa, zoom, alto contraste, leitor de tela, teclado virtual, ler em voz alta, reduzir animações, \
         accessibility, magnifier, high contrast, screen reader, on-screen keyboard",
    ),
    (
        "aplicativos",
        "programas, desinstalar, remover, padrão, navegador, abrir com, iniciar com o sistema, inicialização, \
         apps, applications, uninstall, remove, default, browser, startup, autostart, permissões, privacidade, Flatpak, Flathub, camera, permissions, privacy",
    ),
    (
        "jogos",
        "mangohud, gamemode, fps, quadros por segundo, placa de vídeo, desempenho, steam, \
         games, gaming, graphics card, gpu, overlay, frame rate, performance",
    ),
    ("contas", "usuário, senha, foto, nome, nextcloud, nuvem, user, accounts, password, picture, cloud"),
    ("impressoras", "imprimir, scanner, printers, printing"),
    ("celular", "telefone, android, kde connect, phone, mobile"),
    ("seguranca", "segurança, firewall, rede, proteção, conexões, security, firewall, network, protection, connections"),
    (
        "armazenamento",
        "disco, espaço, saúde, smart, nvme, ssd, hdd, lixeira, limpar, limpeza, swap, memória virtual, storage, disk, health, space, trash, clean up, virtual memory",
    ),
    ("restauracao", "ponto de restauração, cópia do sistema, voltar, recuperar, backup, restore, snapshot, recovery"),
    ("atualizacoes", "atualizar, firmware, versão nova, updates, upgrade"),
    (
        "sobre",
        "versão, computador, processador, memória, placa de vídeo, relato de erro, licença, importar preferências, exportar preferências, about, version, hardware, report, import preferences, export preferences",
    ),
];

/// 0 quando o nome da página começa assim, 1 quando uma palavra dele começa assim e 2 quando é algo que há nela.
fn score(title: &str, words: &str, q: &str) -> Option<u8> {
    let (title, words) = (fold(title), fold(words));
    let starts = |s: &str| s.match_indices(q).any(|(i, _)| !s[..i].ends_with(char::is_alphanumeric));
    if title.starts_with(q) {
        Some(0)
    } else if starts(&title) {
        Some(1)
    } else {
        starts(&words).then_some(2)
    }
}

/// As páginas que combinam com o texto, as mais prováveis primeiro. Uma letra só ainda não diz nada.
pub fn search(query: &str, limit: usize) -> Vec<Found> {
    let q = fold(query.trim());
    if q.chars().count() < 2 {
        return Vec::new();
    }
    let page = |id: &str| match PAGES.iter().find(|p| p.id == id) {
        Some(p) => (p.icon, p.title),
        None => ("keyboard", "Atalhos"),
    };
    let mut hits: Vec<_> = WORDS
        .iter()
        .filter_map(|&(id, words)| {
            let (icon, title) = page(id);
            // Uma página em inglês também atende pelo nome em português, e o contrário está nas palavras.
            let s = score(tr(title), words, &q).or_else(|| score(title, "", &q))?;
            (id != "celular" || crate::phone::installed()).then_some((s, Found { id, icon, title: tr(title) }))
        })
        .collect();
    hits.sort_by_key(|(s, _)| *s);
    hits.into_iter().take(limit).map(|(_, f)| f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_page_by_its_name_and_by_what_is_in_it() {
        let ids = |q: &str| search(q, 3).iter().map(|f| f.id).collect::<Vec<_>>();
        assert_eq!(ids("impressora"), ["impressoras"]);
        assert_eq!(ids("Printer"), ["impressoras"]);
        assert_eq!(ids("papel de par"), ["aparencia"]);
        assert_eq!(ids("resolucao"), ["tela"]);
        assert_eq!(ids("idioma"), ["hora"]);
        assert_eq!(ids("som")[0], "som");
        assert_eq!(ids("atalho")[0], "atalhos");
        // No meio de uma palavra não vale, nem uma letra só.
        assert!(ids("pressora").is_empty() && ids("s").is_empty());
    }

    #[test]
    fn every_page_has_words() {
        assert!(PAGES.iter().all(|p| WORDS.iter().any(|w| w.0 == p.id)));
        assert_eq!(WORDS.len(), PAGES.len() + 1);
    }
}
