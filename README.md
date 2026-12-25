# Wind

Ambiente gráfico leve para Linux, feito para jogos e simplicidade. Esta é a **fase 2**: a interface completa para o dia a dia, ainda sem app de configurações.

- **Dock** no centro, embaixo: botão iniciar e aplicativos, do tamanho exato do que tem dentro.
- **Menu iniciar**: busca, favoritos, relógio, lista de aplicativos (A a Z ou por categoria) e sessão.
- **Ilha do sistema** no canto direito, com os ícones de um lado e a hora do outro. A setinha abre a bandeja, o sino abre as notificações e o resto abre o painel de som, brilho, rede, Bluetooth e energia.
- **Notificações**: aviso em cima da ilha, lista com "Limpar" e "Não perturbe". Nada aparece sobre jogo ou vídeo em tela cheia.
- **Bandeja**: aplicativos em segundo plano, como Steam e Discord. A setinha só aparece quando há algum.
- **Tela de bloqueio** e **senha de administrador** no mesmo estilo.
- **Papel de parede** próprio: três montanhas na neve.

A interface roda em um processo só (`wind-shell`, em Rust + GTK4), por cima do compositor **labwc** oficial. A tela de bloqueio e a janela de senha rodam à parte, e só enquanto estão na tela: assim uma falha na interface não libera o computador, e a senha nunca passa pelo processo que fica aberto o tempo todo.

## Instalar

Ubuntu 26.04 e Debian Testing:

```sh
sudo apt install ./wind_0.2.0_amd64.deb
```

O GNOME (ou o que você usa) continua igual. A Wind entra como uma opção a mais.

## Testar

**Em uma janela**, sem sair do ambiente atual:

```sh
wind-janela
```

A tecla Super fica com o ambiente de fora; dentro da janela, clique no botão iniciar. Para fechar: menu iniciar, Sair (dois cliques). Nesse modo as notificações, o bloqueio e os pedidos de senha do ambiente de fora continuam com ele; bloquear ali dentro bloqueia só a janela.

**Como sessão completa:** saia da conta, escolha seu usuário na tela de login, clique na engrenagem e escolha **Wind**. A opção "labwc" que aparece ao lado é do próprio compositor, sem a interface. Para voltar, saia e escolha **Ubuntu** (ou GNOME) na mesma engrenagem.

## Remover

```sh
sudo apt purge wind && sudo apt autoremove
rm -r ~/.config/wind    # só as suas preferências da Wind
```

## Se a tela de bloqueio ou a janela de senha falhar

A tela de bloqueio confere a mesma senha da sua conta. Se ela cair, volta sozinha, e a área de trabalho continua escondida. Se mesmo assim algo prender você:

1. Aperte **Super + L**. Isso reabre a tela de bloqueio se ela tiver sumido.
2. Aperte **Ctrl + Alt + F3**, entre com seu usuário e senha nesse terminal e rode:
   ```sh
   pkill -USR1 wind-shell
   ```
   Volte com **Ctrl + Alt + F1** ou **F2** (depende da tela de login).
3. Em último caso, no mesmo terminal, `pkill -x labwc` encerra a sessão da Wind e volta para a tela de login. O que não estava salvo se perde.

Se a janela de senha de administrador não abrir, o comando com `sudo` em um terminal continua funcionando igual.

As regras da senha ficam em `/etc/pam.d/wind-bloqueio`. Sem esse arquivo a Wind não bloqueia, para não prender ninguém.

## Atalhos

| Tecla | O que faz |
|---|---|
| Super | Menu iniciar (digite para buscar) |
| Super + A | Painel do sistema |
| Super + N | Notificações |
| Super + L | Bloquear a tela |
| Super + E | Arquivos |
| Super + setas | Encaixar, maximizar e restaurar a janela |
| Super + F | Tela cheia |
| Super + Q ou Alt + F4 | Fechar a janela |
| Alt + Tab | Trocar de janela |
| Print | Capturar a tela inteira |
| Shift + Print ou Super + Shift + S | Capturar uma área |

Na dock: clique abre, minimiza ou traz de volta; botão do meio abre outra janela; botão direito fixa, tira e fecha. No painel, o botão direito em uma rede salva ou em um aparelho Bluetooth pareado o esquece.

## Preferências

Ainda não há app de configurações. O arquivo é `~/.config/wind/wind.conf`; sem ele, valem os padrões:

```ini
[aparencia]
# dark: 100% preto (padrão). escuro: grafite.
tema=dark
# tamanho de tudo: 1 é o padrão, 1.2 é 20% maior. Em telas baixas a Wind já diminui sozinha.
escala=1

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

[tela]
# minutos parado até a tela apagar; 0 nunca apaga. Não vale com jogo ou vídeo em tela cheia.
apagar_minutos=10

[notificacoes]
nao_perturbe=false
```

A Wind nunca suspende o computador por conta própria. Fechar a tampa do notebook segue a regra do sistema (`/etc/systemd/logind.conf`), que normalmente suspende.

Para valer, saia da sessão e entre de novo.

Janelas e atalhos: copie `/usr/share/wind/labwc` para `~/.config/wind/labwc` e edite `rc.xml`.

## O que roda parado

Nada além da interface. Ela dorme até chegar um evento e acorda uma vez por minuto para o relógio. O som avisa quando muda, sem ninguém perguntar; o Bluetooth só é consultado com o painel aberto e só procura aparelhos na página dele, e a busca de arquivos lê o disco só enquanto você digita, sem índice. As notificações ficam na memória e somem ao sair da sessão. As senhas dos aplicativos ficam no chaveiro do sistema (gnome-keyring), que só abre se um aplicativo pedir. O desenho da interface é feito pelo processador, então ela não ocupa a placa de vídeo.

## Compilar

Para abrir o histórico guardado: `git clone wind.bundle wind`.

```sh
sudo apt install build-essential cargo pkg-config libgtk-4-dev libgtk4-layer-shell-dev libpulse-dev libpam0g-dev libpolkit-agent-1-dev dconf-cli
./empacotar.sh        # gera dist/wind_0.2.0_amd64.deb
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
| `src/notices.rs`, `src/tray.rs`, `src/awake.rs` | Notificações, bandeja e pedidos de tela acesa |
| `src/lock.rs`, `src/pam.rs`, `src/secret.rs` | Tela de bloqueio e conferência da senha |
| `src/polkit.rs`, `src/ask.rs` | Pedidos de administrador e a janela de senha |
| `src/files.rs`, `src/apps.rs` | Busca de arquivos e aplicativos |
| `data/labwc/`, `data/themes/` | Configuração e moldura das janelas |
| `testes/` | Sessão sem monitor com Wi-Fi, Bluetooth e bateria simulados, e os testes de bloqueio, avisos e tela parada |

## O que ainda não faz

- Aplicativos antigos que só conhecem a bandeja do X11 (sem StatusNotifier) não aparecem na setinha.
- Wi-Fi de empresa (com usuário e senha) ainda precisa ser configurado por fora.

## Fases

1. Interface: dock, menu, ilha e papel de parede.
2. **Uso diário** (esta): notificações, bandeja, bloqueio, senha de administrador e as listas de som, Wi-Fi e Bluetooth completas.
3. App de configurações.
4. Tema claro (o preto e o grafite já existem), widgets, mais fontes de busca e o botão rápido.
