# Desenvolvimento da Wind

[English](development.md) · **Português**

A Wind é escrita em Rust com GTK4 e roda sobre o compositor labwc oficial. A apresentação está no [README](../README.pt-BR.md) e o manual de uso está [aqui](manual.pt-BR.md).

## Compilar

```sh
sudo apt install build-essential cargo pkg-config libgtk-4-dev libgtk4-layer-shell-dev libpulse-dev libpam0g-dev libpolkit-agent-1-dev dconf-cli
./empacotar.sh        # gera o .deb em dist/
cargo test --workspace
```

Precisa do Rust 1.93 ou mais novo.

## Onde fica cada coisa

| Arquivo | Conteúdo |
|---|---|
| `src/dock.rs`, `src/menu.rs`, `src/island.rs` | As três partes da interface |
| `wind-ui/`, `data/style.css`, `data/cores/` | Biblioteca com as peças comuns a todos os programas da Wind: linhas, chaves, perguntas, ícones, cores e tradução |
| `src/ui.rs` | O que é só da dock, da ilha e dos painéis |
| `data/cores/` | As cores, um arquivo por tema: `dark.css` (preto), `escuro.css` (grafite) e `claro.css` |
| `src/wl.rs` | Janelas abertas e papel de parede, direto com o compositor |
| `src/printers.rs` | Impressoras pelo CUPS, que só acorda quando a página abre ou algo é impresso |
| `src/vpn.rs` | VPN de WireGuard e OpenVPN pelo NetworkManager |
| `src/net.rs`, `src/bt.rs`, `src/audio.rs`, `src/power.rs` | NetworkManager, BlueZ, PipeWire, energia, brilho e sessão |
| `src/notices.rs`, `src/tray.rs`, `src/awake.rs` | Notificações, bandeja e pedidos de tela acesa |
| `src/lock.rs`, `src/pam.rs`, `src/secret.rs` | Tela de bloqueio e conferência da senha |
| `src/greeter.rs`, `src/front.rs`, `data/entrada` | Tela de entrada pelo greetd, e o que ela divide com a de bloqueio |
| `src/polkit.rs`, `src/ask.rs`, `src/dialog.rs` | Pedidos de administrador, janela de senha e perguntas antes de desligar |
| `src/settings/` | O aplicativo de configurações, uma página por arquivo |
| `src/updates.rs`, `data/atualizar/` | Atualizador e o ajudante que instala como administrador |
| `src/session.rs`, `src/portal.rs` | O que a sessão entrega ao compositor e aos aplicativos: tema, cor, teclado |
| `src/energy.rs`, `src/outputs.rs`, `src/night.rs`, `src/autostart.rs` | Energia, monitores, luz noturna e aplicativos ao iniciar |
| `src/areas.rs`, `src/shots.rs` | Áreas de trabalho, miniaturas e troca direta pelo compositor |
| `src/desk.rs` | Ícones na área de trabalho |
| `src/level.rs` | Indicador de volume, brilho e luz do teclado |
| `wind-ui/src/rise.rs`, `src/opening.rs` | O movimento do que abre e fecha, e a abertura da dock |
| `src/clips.rs`, `src/drives.rs` | Super + V e pendrives |
| `src/media.rs`, `src/player.rs` | Música: a conversa com os tocadores (MPRIS) e o cartão |
| `src/seek.rs`, `src/cover.rs` | A barra do tempo, com a luz na ponta, e a busca segura da capa |
| `src/weather.rs`, `src/weather_view.rs`, `src/keyring.rs` | Clima e a chave no chaveiro |
| `src/report.rs` | Relato de erro |
| `src/support.rs`, `src/helper.rs`, `src/pointer.rs` | Teclado na tela, leitor de tela, luz noturna e mouse pelo teclado |
| `src/accounts.rs`, `src/store.rs`, `src/system.rs` | Contas e Nextcloud, a loja do GNOME e o que é baixado sob demanda |
| `src/programs.rs`, `src/space.rs` | Aplicativos instalados e espaço em disco |
| `idiomas/`, `wind-ui/idiomas/` | Tradução |
| `src/files.rs`, `src/apps.rs` | Busca de arquivos e aplicativos |
| `data/labwc/`, `data/themes/` | Configuração e moldura das janelas |
| `publicar/` | Assinatura e releases; veja [publicar/LEIA-ME.md](../publicar/LEIA-ME.md) |
| `testes/` | Sessão sem monitor com Wi-Fi, Bluetooth e bateria simulados, e os testes de bloqueio, avisos e tela parada |

## Conferência de regressões do uso real

Em uma sessão de testes sem monitor e descartável (não na sessão de verdade):

- Inicie o notebook simulado com `WIND_TESTE_DESCARTAVEL=1 WIND_UPOWER_DELAY=15 testes/iniciar.sh notebook`. A ilha começa sem bateria e deve mostrar 76% assim que o UPower simulado entrar, sem abrir o painel nem ficar consultando. No desktop simulado, a bateria continua escondida.
- Rode `testes/tocador.py` nessa sessão e acompanhe sua saída enquanto usa o cartão da música. Segure a barra de tempo num ponto novo por mais de um segundo, arraste mais e solte. O tocador falso deve imprimir um único `foi para` ao soltar. Repita cancelando o arraste e usando o teclado.
- Feche e reabra rapidamente o menu iniciar, seus menus do botão direito e de ordenação. Repita com as animações reduzidas. Procure no registro da sessão os avisos `gdk_frame_timings_presented` e `GDK_IS_SURFACE`; não estão resolvidos só por não aparecerem na sessão sem monitor.

No notebook de verdade, confira a entrada só com papel de parede, a subida da dock e da ilha, o menu, as áreas e a dock com as animações normais e reduzidas. Compare a resposta na resolução nativa e colete as linhas dos avisos (com processo e horário) no registro da sessão ou no journal:

```sh
journalctl -b -o short-monotonic | grep -E 'gdk_frame_timings_presented|GDK_IS_SURFACE'
```

Os testes sem monitor não comprovam a resposta da GPU ou da tela do hardware real.

## Licença

Copyright (C) 2026 Elias Nunes. A Wind é software livre, sob a [GNU GPL, versão 3](../LICENSE) (GPL-3.0-only), sem nenhuma garantia.

As bibliotecas que entram dentro do programa têm licenças permissivas (MIT, Apache 2.0 e parecidas), compatíveis com a GPL 3; a lista e os textos estão em `licencas/terceiros.txt` e vão no pacote. Os ícones, a montanha de fundo e os temas de janela foram desenhados para a Wind. O labwc (GPL 2) e os outros programas são instalados pela distribuição, à parte.

## Capturas de tela

As imagens do README são reais: a Wind 0.10.0 do pacote publicado, rodando em uma sessão sem monitor no Debian Testing (`testes/iniciar.sh`), sem retoque. Nessa sessão, a bateria, o Wi-Fi e o Bluetooth são simulados, e a conta é de exemplo. As fotos que aparecem na tela são as que vêm no Wind OS. A página Jogos é do código da 0.11.0: as duas placas de vídeo dela são simuladas, e os números do exemplo do MangoHud são desenhados pela própria página.

Execute os auxiliares sem monitor apenas em uma conta descartável, sem privilégios. Defina `WIND_TESTE_DESCARTAVEL=1` e carregue com `source` o arquivo privado `env` indicado por `testes/iniciar.sh` antes dos auxiliares interativos.
