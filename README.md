# Wind

Ambiente gráfico leve para Linux, feito para jogos e simplicidade. Esta é a **fase 3**: a interface completa e o aplicativo de configurações, com o atualizador do sistema.

- **Dock** no centro, embaixo: botão iniciar e aplicativos, do tamanho exato do que tem dentro.
- **Menu iniciar**: busca, favoritos, relógio, lista de aplicativos (A a Z ou por categoria) e sessão.
- **Ilha do sistema** no canto direito, com os ícones de um lado e a hora do outro. A setinha abre a bandeja, o sino abre as notificações e o resto abre o painel de som, brilho, rede, Bluetooth e energia.
- **Notificações**: aviso em cima da ilha, lista com "Limpar" e "Não perturbe". Nada aparece sobre jogo ou vídeo em tela cheia.
- **Bandeja**: aplicativos em segundo plano, como Steam e Discord. A setinha só aparece quando há algum.
- **Tela de bloqueio** e **senha de administrador** no mesmo estilo.
- **Configurações**: tema claro ou escuro, cor de destaque, plano de fundo, tela, energia, teclado e mouse, o que abre ao iniciar e atualizações. Fecha de verdade: não fica nada rodando.
- **Atualizador único**: apt e Flatpak na mesma lista. Só procura quando você pede, ou uma vez por dia se você ligar a chave, e nunca instala sozinho.
- **Papel de parede** próprio: três montanhas na neve.

A interface roda em um processo só (`wind-shell`, em Rust + GTK4), por cima do compositor **labwc** oficial. A tela de bloqueio e a janela de senha rodam à parte, e só enquanto estão na tela: assim uma falha na interface não libera o computador, e a senha nunca passa pelo processo que fica aberto o tempo todo.

## Instalar

Feita para o Debian Testing. Também roda no Ubuntu 26.04, onde os testes são feitos hoje:

```sh
sudo apt install ./wind_0.3.0_amd64.deb
```

O GNOME (ou o que você usa) continua igual. A Wind entra como uma opção a mais.

## Testar

**Em uma janela**, sem sair do ambiente atual:

```sh
wind-janela
```

A tecla Super fica com o ambiente de fora; dentro da janela, clique no botão iniciar. Para fechar: menu iniciar, Sair. Nesse modo as notificações, o bloqueio e os pedidos de senha do ambiente de fora continuam com ele; bloquear ali dentro bloqueia só a janela.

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
| Super + I | Configurações |
| Super + 1 a 9 | Abrir ou trazer o aplicativo daquele lugar da dock |
| Super + T | Usar a dock pelo teclado |
| Super + B | Usar a ilha e a bandeja pelo teclado |
| Super + L | Bloquear a tela |
| Super + E | Arquivos |
| Super + setas | Encaixar, maximizar e restaurar a janela |
| Super + F | Tela cheia |
| Super + Q ou Alt + F4 | Fechar a janela |
| Alt + Tab | Trocar de janela |
| Print | Capturar a tela inteira |
| Shift + Print ou Super + Shift + S | Capturar uma área |

Na dock e na ilha pelo teclado: setas andam, Enter abre, a tecla Menu mostra as opções e Esc sai. As teclas de brilho, volume e o botão de ligar também funcionam.

Na dock: clique abre, minimiza ou traz de volta; botão do meio abre outra janela; botão direito fixa, tira e fecha. No painel, o botão direito em uma rede salva ou em um aparelho Bluetooth pareado o esquece.

## Preferências

Quase tudo está no aplicativo **Configurações** (Super + I) e vale na hora. Por baixo fica o arquivo `~/.config/wind/wind.conf`, com só o que você mudou:

```ini
[aparencia]
# claro ou escuro
tema=escuro
# no escuro: true é 100% preto, false é grafite
preto_absoluto=true
# neutro, vermelho, laranja, amarelo, verde, turquesa, azul, roxo ou rosa
destaque=azul
# tamanho só da interface da Wind: 1 é o padrão. Em telas baixas ela já diminui sozinha.
escala=1

[fundo]
imagem=/caminho/da/imagem.png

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

[tela]
# minutos parado até a tela apagar; 0 nunca apaga. Não vale com jogo ou vídeo em tela cheia.
apagar_minutos=10
apagar_minutos_bateria=5

[energia]
# minutos parado até suspender; 0, o padrão, nunca suspende
suspender_minutos=0
suspender_minutos_bateria=0

[atualizacoes]
# procurar sozinho, uma vez por dia
procurar=false
```

Se você editar o arquivo à mão, `wind-shell recarregar` aplica. Janelas e atalhos: copie `/usr/share/wind/labwc` para `~/.config/wind/labwc`, edite `rc.xml` e use o mesmo comando.

A Wind não muda as preferências do GNOME nem de outro ambiente: o tema, a cor e o teclado escolhidos aqui só valem na sessão da Wind.

## O que roda parado

Nada além da interface. Ela dorme até chegar um evento e acorda uma vez por minuto para o relógio. O som avisa quando muda, sem ninguém perguntar; o Bluetooth só é consultado com o painel aberto e só procura aparelhos na página dele, e a busca de arquivos lê o disco só enquanto você digita, sem índice. As notificações ficam na memória e somem ao sair da sessão. As senhas dos aplicativos ficam no chaveiro do sistema (gnome-keyring), que só abre se um aplicativo pedir. O desenho da interface é feito pelo processador, então ela não ocupa a placa de vídeo.

## Atualizações

"Verificar" lê as listas do apt em uma cópia só sua, sem senha, e pergunta ao Flatpak. "Atualizar tudo" pede a senha de administrador se houver algo do apt e faz o mesmo que `apt upgrade`: nunca remove um pacote. Se uma atualização precisar remover algo, a tela diz quantos pacotes estão esperando. Arquivos de configuração que você mudou ficam como estão. Fechar a janela não interrompe a instalação.

Repositórios de terceiros já configurados no apt (navegador, Steam e outros) entram na mesma lista. Se um deles estiver fora do ar, os outros continuam, e a tela avisa.

Com a chave desligada, a Wind não procura nada. O próprio sistema pode ter o serviço dele (`apt-daily`), que não é da Wind.

## Compilar

Para abrir o histórico guardado: `git clone wind.bundle wind`.

```sh
sudo apt install build-essential cargo pkg-config libgtk-4-dev libgtk4-layer-shell-dev libpulse-dev libpam0g-dev libpolkit-agent-1-dev dconf-cli
./empacotar.sh        # gera dist/wind_0.3.0_amd64.deb
cargo test
```

Precisa do Rust 1.93 ou mais novo.

## Onde fica cada coisa

| Arquivo | Conteúdo |
|---|---|
| `src/dock.rs`, `src/menu.rs`, `src/island.rs` | As três partes da interface |
| `src/ui.rs`, `src/icon.rs`, `data/style.css` | Peças comuns, ícones próprios, formas e tamanhos |
| `data/cores/` | As cores, um arquivo por tema: `dark.css` (preto), `escuro.css` (grafite) e `claro.css` |
| `src/wl.rs` | Janelas abertas e papel de parede, direto com o compositor |
| `src/net.rs`, `src/bt.rs`, `src/audio.rs`, `src/power.rs` | NetworkManager, BlueZ, PipeWire, energia, brilho e sessão |
| `src/notices.rs`, `src/tray.rs`, `src/awake.rs` | Notificações, bandeja e pedidos de tela acesa |
| `src/lock.rs`, `src/pam.rs`, `src/secret.rs` | Tela de bloqueio e conferência da senha |
| `src/polkit.rs`, `src/ask.rs`, `src/dialog.rs` | Pedidos de administrador, janela de senha e confirmações |
| `src/settings/` | O aplicativo de configurações, uma página por arquivo |
| `src/updates.rs`, `data/atualizar/` | Atualizador e o ajudante que instala como administrador |
| `src/session.rs`, `src/portal.rs` | O que a sessão entrega ao compositor e aos aplicativos: tema, cor, teclado |
| `src/energy.rs`, `src/outputs.rs`, `src/autostart.rs` | Energia, monitores e aplicativos ao iniciar |
| `src/files.rs`, `src/apps.rs` | Busca de arquivos e aplicativos |
| `data/labwc/`, `data/themes/` | Configuração e moldura das janelas |
| `testes/` | Sessão sem monitor com Wi-Fi, Bluetooth e bateria simulados, e os testes de bloqueio, avisos e tela parada |

## O que ainda não faz

- Aplicativos antigos que só conhecem a bandeja do X11 (sem StatusNotifier) não aparecem na setinha.
- Wi-Fi de empresa (com usuário e senha) ainda precisa ser configurado por fora.

## Fases

1. Interface: dock, menu, ilha e papel de parede.
2. Uso diário: notificações, bandeja, bloqueio, senha de administrador e as listas de som, Wi-Fi e Bluetooth completas.
3. **Configurações** (esta): aplicativo, atualizador, tema claro, cor de destaque, energia e uso só com o teclado.
4. Personalização e o que falta do dia a dia: dock, menu, janelas, áreas de trabalho, som, contas, armazenamento, restauração e clima.
5. Versão 1.0: polimento, inglês e acessibilidade.
