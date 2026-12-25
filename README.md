# Wind

Ambiente gráfico leve para Linux, feito para jogos e simplicidade. Esta é a **fase 1**: só a interface.

- **Dock** no centro, embaixo: botão iniciar e aplicativos, do tamanho exato do que tem dentro.
- **Menu iniciar**: busca, favoritos, relógio, lista de aplicativos (A a Z ou por categoria) e sessão.
- **Ilha do sistema** no canto direito: rede, bateria (se houver) e hora. Ao abrir: som, brilho e botões rápidos.
- **Papel de parede** próprio: três montanhas na neve.

Tudo roda em um processo só (`wind-shell`, em Rust + GTK4), por cima do compositor **labwc** oficial.

## Instalar

Ubuntu 26.04 e Debian Testing:

```sh
sudo apt install ./wind_0.1.1_amd64.deb
```

O GNOME (ou o que você usa) continua igual. A Wind entra como uma opção a mais.

## Testar

**Em uma janela**, sem sair do ambiente atual:

```sh
wind-janela
```

A tecla Super fica com o ambiente de fora; dentro da janela, clique no botão iniciar. Para fechar: menu iniciar, Sair (dois cliques).

**Como sessão completa:** saia da conta, escolha seu usuário na tela de login, clique na engrenagem e escolha **Wind**. A opção "labwc" que aparece ao lado é do próprio compositor, sem a interface. Para voltar, saia e escolha **Ubuntu** (ou GNOME) na mesma engrenagem.

## Remover

```sh
sudo apt purge wind && sudo apt autoremove
rm -r ~/.config/wind    # só as suas preferências da Wind
```

## Atalhos

| Tecla | O que faz |
|---|---|
| Super | Menu iniciar (digite para buscar) |
| Super + A | Painel do sistema |
| Super + E | Arquivos |
| Super + setas | Encaixar, maximizar e restaurar a janela |
| Super + F | Tela cheia |
| Super + Q ou Alt + F4 | Fechar a janela |
| Alt + Tab | Trocar de janela |
| Print | Capturar a tela inteira |
| Shift + Print ou Super + Shift + S | Capturar uma área |

Na dock: clique abre, minimiza ou traz de volta; botão do meio abre outra janela; botão direito fixa, tira e fecha.

## Preferências

Ainda não há app de configurações. O arquivo é `~/.config/wind/wind.conf`; sem ele, valem os padrões:

```ini
[aparencia]
# dark: 100% preto (padrão). escuro: grafite.
tema=dark

[dock]
fixados=org.gnome.Ptyxis.desktop;firefox.desktop;org.gnome.Nautilus.desktop;

[menu]
favoritos=org.gnome.Ptyxis.desktop;steam.desktop;
# alfabetica ou categoria
ordem=alfabetica
# false esconde o lado dos favoritos e do relógio
painel_favoritos=true

[busca]
web=https://www.google.com/search?q=%s

[fundo]
imagem=/caminho/da/imagem.png
```

Para valer, saia da sessão e entre de novo.

Janelas e atalhos: copie `/usr/share/wind/labwc` para `~/.config/wind/labwc` e edite `rc.xml`.

## O que roda parado

Nada além da interface. Ela dorme até chegar um evento e acorda uma vez por minuto para o relógio. O som avisa quando muda, sem ninguém perguntar; o Bluetooth só é consultado com o painel aberto, e a busca de arquivos lê o disco só enquanto você digita, sem índice. O desenho da interface é feito pelo processador, então ela não ocupa a placa de vídeo.

## Compilar

Para abrir o histórico guardado: `git clone wind.bundle wind`.

```sh
sudo apt install build-essential cargo pkg-config libgtk-4-dev libgtk4-layer-shell-dev libpulse-dev dconf-cli
./empacotar.sh        # gera dist/wind_0.1.1_amd64.deb
cargo test
```

Precisa do Rust 1.93 ou mais novo.

## Onde fica cada coisa

| Arquivo | Conteúdo |
|---|---|
| `src/dock.rs`, `src/menu.rs`, `src/island.rs` | As três partes da interface |
| `src/ui.rs`, `src/icon.rs`, `data/style.css` | Peças comuns, ícones próprios, formas e tamanhos |
| `data/cores/` | As cores, um arquivo por tema: `dark.css` (preto) e `escuro.css` (grafite) |
| `src/wl.rs` | Janelas abertas e papel de parede, direto com o compositor |
| `src/net.rs`, `src/bt.rs`, `src/audio.rs`, `src/power.rs` | NetworkManager, BlueZ, PipeWire, energia, brilho e sessão |
| `src/files.rs`, `src/apps.rs` | Busca de arquivos e aplicativos |
| `data/labwc/`, `data/themes/` | Configuração e moldura das janelas |
| `testes/` | Sessão sem monitor com Wi-Fi, Bluetooth e bateria simulados |

## Fases

1. **Interface** (esta): dock, menu, ilha e papel de parede.
2. Notificações, tela de bloqueio e as listas de som, Wi-Fi e Bluetooth completas.
3. App de configurações.
4. Tema claro (o preto e o grafite já existem), widgets, mais fontes de busca e o botão rápido.
