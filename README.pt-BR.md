<p align="center">
  <img src="docs/banner.pt-BR.png" alt="Wind — o ambiente gráfico do Wind OS" width="100%">
</p>

<p align="center">
  <a href="https://github.com/elias001011/Wind-DE/releases/latest"><img alt="Versão mais nova" src="https://img.shields.io/github/v/release/elias001011/Wind-DE?label=vers%C3%A3o&color=2ea44f"></a>
  <img alt="Rust + GTK4" src="https://img.shields.io/badge/Rust%20%2B%20GTK4-000000">
  <img alt="Wayland sobre labwc" src="https://img.shields.io/badge/Wayland-labwc-111111">
  <img alt="Feita para o Debian Testing" src="https://img.shields.io/badge/para-Debian%20Testing-a80030">
  <img alt="Licença GPL-3.0" src="https://img.shields.io/badge/licen%C3%A7a-GPL--3.0-blue">
</p>

<p align="center"><a href="README.md">English</a> · <strong>Português</strong></p>

<h3 align="center">O ambiente gráfico do <a href="https://github.com/elias001011/Wind-OS">Wind OS</a>.<br>Leve, bonito e sem nada rodando sem você pedir.</h3>

<p align="center"><em>The Wind OS desktop: a light, beautiful Wayland environment in Rust + GTK4. One process, nothing running in the background, updates only when you ask.</em></p>

> [!WARNING]
> **Ainda não chegou à versão 1.0.** A Wind já é o ambiente do dia a dia de quem faz, mas tem dias de vida e falta testar em hardware variado. Estamos chamando uma **rebelião** de desenvolvedores e testers: instale, quebre, conte o que aconteceu e ajude a construir.

## Por que ela se destaca

| | |
|---|---|
| 🪶 **Um processo só** | A interface inteira — dock, menu, ilha, configurações — é um programa em Rust + GTK4 sobre o compositor **labwc** oficial. Dorme até chegar um evento e acorda uma vez por minuto para o relógio. |
| 🎨 **Bonita sem custar a placa de vídeo** | O desenho é feito pelo processador: a interface não ocupa a GPU, que fica livre para o jogo. Tema claro, grafite ou preto absoluto, cor de destaque e movimento em tudo que abre e fecha. |
| 🏝️ **Ilha do sistema** | Som, brilho, rede, VPN, Bluetooth, energia, bandeja, notificações e o tocador de música num lugar só, no canto da tela. |
| 🗂️ **Áreas que nascem conforme o uso** | Começa com uma; ao usar a última, nasce outra vazia depois dela, até nove. Miniatura das janelas, busca e arrastar janela entre áreas. |
| ⚙️ **Configurações de verdade** | Aparência, monitores, som, energia, contas, impressoras, celular, armazenamento, restauração e atualizações — tudo num aplicativo só, que fecha de verdade: não fica nada rodando. |
| 🔄 **Atualizador único e educado** | apt e Flatpak na mesma lista, separados em Wind DE, Wind OS, sistema e aplicativos. Só procura quando você pede e **nunca instala sozinho**. |
| 🤫 **Desligado não existe** | Clima, histórico de cópias, luz noturna, busca na nuvem, teclado na tela: o que vem desligado não roda, não procura e não aparece até você ligar. |
| 🔒 **Senha fora do processo principal** | Tela de bloqueio e janela de senha rodam à parte, só enquanto estão na tela. Uma falha na interface não libera o computador. |
| 🎮 **Feita pensando em jogo** | Nada aparece sobre jogo ou vídeo em tela cheia, a tela não apaga no meio, e a limpeza do sistema espera o jogo fechar. |
| 🧩 **Não sequestra seu computador** | Entra como uma sessão a mais na tela de login. O GNOME (ou o que você usa) continua igual, e tirar a Wind é um comando. |

## Capturas de tela

<p align="center">
  <img src="docs/desktop.jpg" alt="Área de trabalho da Wind, com dock, ilha do sistema e tocador de música" width="100%">
  <br><em>Dock embaixo, ilha do sistema e tocador de música à direita. O papel de parede é o da casa: três montanhas na neve.</em>
</p>

## O que tem

- **Dock** no centro, embaixo: botão iniciar e aplicativos, do tamanho exato do que tem dentro. Pode ir para outro lado da tela, ocupar a largura toda, ficar transparente e se ocultar.
- **Menu iniciar**: busca, favoritos, relógio, lista de aplicativos (A a Z ou por categoria) e sessão. O clima, se você ligar, fica em um quadro ao lado do relógio ou em uma pílula junto dos botões, com previsão e alertas ao clicar.
- **Áreas de trabalho** com miniatura das janelas e busca. Começa com uma; ao usar a última nasce outra vazia depois dela, até nove, e a que fica vazia some quando se sai dela. Arrastar uma janela até uma miniatura leva ela para lá. As miniaturas precisam do labwc 0.20 ou mais novo; nos anteriores aparece o ícone.
- **Ilha do sistema** no canto direito, com os ícones de um lado e a hora do outro. A setinha abre a bandeja, o sino abre as notificações e o resto abre o painel de som, brilho, luz do teclado, rede, VPN, Bluetooth e energia. O tocador de música fica num cartão solto, junto do painel, e a nota da ilha abre só ele.
- **Notificações**: aviso em cima da ilha, lista com "Limpar" e "Não perturbe". Nada aparece sobre jogo ou vídeo em tela cheia.
- **Bandeja**: aplicativos em segundo plano, como Steam e Discord. A setinha só aparece quando há algum.
- **Tela de bloqueio** e **senha de administrador** no mesmo estilo.
- **Configurações**: aparência, dock, menu, janelas, monitores e luz noturna, som, energia, data e hora, teclado e mouse, acessibilidade, aplicativos, contas (o seu nome e a sua senha, e as da internet), impressoras, celular, armazenamento, restauração e atualizações. Fecha de verdade: não fica nada rodando.
- **Atualizador único**: apt e Flatpak na mesma lista. Só procura quando você pede, ou uma vez por dia se você ligar a chave, e nunca instala sozinho.
- **Aplicativos de fora** no mesmo visual: os do GNOME, os antigos em GTK 3 e os do KDE seguem o tema, a letra e a cor.
- **Papel de parede** próprio: três montanhas na neve.

A interface roda em um processo só (`wind-shell`, em Rust + GTK4), por cima do compositor **labwc** oficial. A tela de bloqueio e a janela de senha rodam à parte, e só enquanto estão na tela: assim uma falha na interface não libera o computador, e a senha nunca passa pelo processo que fica aberto o tempo todo.

## Instalar

Feita para o Debian Testing. Baixe o `.deb` da [versão mais nova](https://github.com/elias001011/Wind-DE/releases/latest) e instale:

```sh
sudo apt install ./wind_*_amd64.deb
```

As versões seguintes chegam pela página Atualizações, junto com as do sistema.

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

1. Aperte **Super + L**, ou o atalho de bloquear que você escolheu. Isso reabre a tela de bloqueio se ela tiver sumido.
2. Aperte **Ctrl + Alt + F3**, entre com seu usuário e senha nesse terminal e rode:
   ```sh
   pkill -USR1 wind-shell
   ```
   Volte com **Ctrl + Alt + F1** ou **F2** (depende da tela de login).
3. Em último caso, no mesmo terminal, `pkill -x labwc` encerra a sessão da Wind e volta para a tela de login. O que não estava salvo se perde.

Depois, em Configurações, **Sobre**, "Relato de erro" junta em um arquivo de texto as versões, as preferências e os avisos da Wind e do labwc. Nada é enviado. O nome do usuário, o do computador, a cidade do clima, os monitores e os comandos dos seus atalhos ficam de fora. Na mesma página, "Restaurar padrões" desfaz as mudanças de aparência e de uso, e dá para voltar atrás.

Se a janela de senha de administrador não abrir, o comando com `sudo` em um terminal continua funcionando igual.

As regras da senha ficam em `/etc/pam.d/wind-bloqueio`. Sem esse arquivo a Wind não bloqueia, para não prender ninguém.

## Trocar ou tirar

Dá para instalar outro ambiente e tirar a Wind quando quiser. Antes de tirar um pacote sem o qual o computador ficaria sem ambiente gráfico, tela de entrada, rede, kernel ou o programa que liga o sistema, o `apt` mostra o que vai acontecer e pede para escrever "sim". Com outro ambiente instalado ele nem pergunta. Sem um terminal para perguntar, a remoção não segue. Quem monta sistemas por roteiro desliga isso criando `/etc/wind/sem-aviso`.

## Tela de entrada

Quem quiser pode trocar a tela de entrada do computador pela da Wind, que tem o mesmo visual do bloqueio. Ela é opcional, não é ligada pelo pacote e usa o **greetd**, que confere a senha e abre a sessão. Em `/etc/greetd/config.toml`:

```toml
[default_session]
command = "wind-entrada"
user = "_greetd"
```

Com uma conta só, ela pede direto a senha. Com mais de uma, começa pela última usada. A escolha de ambiente só aparece se houver outro instalado, inclusive os que ainda usam o X11, como o Cinnamon e o Xfce (esses precisam do pacote `xinit`). Nenhuma senha é guardada: em disco ficam só o último usuário e o ambiente dele, em `~_greetd/.cache/wind-entrada`.

## Atalhos

Estes são os de fábrica. Em Configurações, **Teclado e mouse**, **Atalhos**, quase todos podem ser trocados ou tirados, e dá para criar outros para um aplicativo ou um comando.

| Tecla | O que faz |
|---|---|
| Super | Menu iniciar (digite para buscar) |
| Super + A | Painel do sistema |
| Super + N | Notificações |
| Super + V | Histórico do copiar e colar (vem desligado; a chave fica em Teclado e mouse) |
| Super + Z | Layouts: dividir a tela entre as janelas (também com o botão direito no maximizar) |
| Super + Tab | Áreas de trabalho e janelas |
| Ctrl + Super + setas | Ir para a área ao lado |
| Shift + Super + setas | Levar a janela para a área ao lado |
| Ctrl + Alt + T | Terminal |
| Ctrl + Shift + Esc | Monitor do sistema, se houver um instalado |
| Super + I | Configurações |
| Super + 1 a 9 | Abrir ou trazer o aplicativo daquele lugar da dock |
| Super + T | Usar a dock pelo teclado |
| Super + B | Usar a ilha e a bandeja pelo teclado |
| Super + S | Lista do botão de atalhos (o botão vem desligado; a escolha fica em Teclado e mouse) |
| Super + L | Bloquear a tela |
| Super + E | Arquivos |
| Super + setas | Encaixar, maximizar e restaurar a janela |
| Super + F | Tela cheia |
| Super + Q ou Alt + F4 | Fechar a janela |
| Alt + Tab | Trocar de janela |
| Super + (+), (-) e 0 | Lupa, com a chave em Acessibilidade |
| Super + M | Mover o ponteiro pelo teclado, com a chave em Acessibilidade |
| Super + Alt + S | Ligar e desligar o leitor de tela |
| Print | Foto ou vídeo da tela; durante uma gravação, para |
| Shift + Print ou Super + Shift + S | O mesmo, já com uma área |
| Ctrl + Print | Foto da tela inteira, na hora |

Na dock e na ilha pelo teclado: setas andam, Enter abre, a tecla Menu mostra as opções e Esc sai. As teclas de brilho, volume, luz do teclado e o botão de ligar também funcionam.

Na dock: clique abre, minimiza ou traz de volta; botão do meio abre outra janela; botão direito mostra as ações do aplicativo, fixa, tira e fecha. No menu iniciar e na busca, o botão direito também cria um atalho na área de trabalho e desinstala: a janela mostra o que sai junto, o que só ele usava e as pastas de configuração, e recusa tirar algo de que a Wind ou o sistema precisa. No painel, o botão direito em uma rede salva ou em um aparelho Bluetooth pareado o esquece.

Um programa baixado entra no "Abrir local do arquivo" e no "Desinstalar" se o atalho dele em `~/.local/share/applications` tiver `X-Wind-Caminho` (o arquivo ou a pasta), `X-Wind-Remover` (o comando que tira sem perguntar) e, se houver, `X-Wind-Dados` (as pastas que são só dele, separadas por `;`, apagadas quando o comando recebe `--dados`).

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
# flutuante ou largura
estilo=flutuante
# embaixo, em-cima, esquerda ou direita
posicao=embaixo
tamanho=68
# em porcentagem
transparencia=0
ocultar=false
# botão que abre as áreas de trabalho
botao_areas=false

[menu]
favoritos=org.gnome.Ptyxis.desktop;steam.desktop;
# alfabetica ou categoria
ordem=alfabetica
# false só esconde: a lista de favoritos continua guardada
mostrar_favoritos=true
relogio=true
# menu, areas ou nada
botao=menu
tecla_super=menu

[sistema]
# sistema, pt ou en; vale na próxima entrada
idioma=sistema

[busca]
aplicativos=true
configuracoes=true
arquivos=true
internet=true
# pergunta às contas do Nextcloud
nuvem=false
web=https://www.google.com/search?q=%s

[janelas]
encaixar=true
maximizar=true
espaco=8
botoes_a_esquerda=false
foco_segue_o_mouse=false

[teclado e mouse]
# nomes do XKB; vazio segue o sistema
teclado=br
segundo_teclado=us(intl)
# super_espaco, alt_shift ou caps_lock
trocar_teclado=super_espaco
# letras por segundo e milésimos de espera
repeticao_velocidade=25
repeticao_espera=600
clique_duplo=500
# 24, 32, 48 ou 64
ponteiro_tamanho=24
colar_botao_do_meio=true
touchpad_para_ao_digitar=true
touchpad_para_com_mouse=false
touchpad_dois_dedos=false
# em porcentagem
touchpad_rolagem_velocidade=100

[atalhos]
# W é Super, C é Ctrl, A é Alt e S é Shift; "nenhum" tira o atalho
painel=W-j

[atalho 1]
teclas=W-Return
# ou comando=…
aplicativo=org.gnome.Ptyxis.desktop

[clima]
# nao, quadro ou compacto
estilo=nao
mostrar_cidade=true
mostrar_maxima_minima=true

[areas]
usar=true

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

[acessibilidade]
lupa=false
contraste=false
sem_animacoes=false
leitor=false
teclado_na_tela=false
mouse_pelo_teclado=false
```

Se você editar o arquivo à mão, `wind-shell recarregar` aplica. Para ir além do que as Configurações mudam nas janelas e nos atalhos, copie `/usr/share/wind/labwc` para `~/.config/wind/labwc`, edite `rc.xml` e use o mesmo comando. A partir daí, os atalhos da Wind mudam só por esse arquivo.

A Wind não muda as preferências do GNOME nem de outro ambiente: o tema, a cor e o teclado escolhidos aqui só valem na sessão da Wind.

## Licença

Copyright (C) 2026 Elias Nunes. A Wind é software livre, sob a [GNU GPL, versão 3](LICENSE) (GPL-3.0-only), sem nenhuma garantia.

As bibliotecas que entram dentro do programa têm licenças permissivas (MIT, Apache 2.0 e parecidas), compatíveis com a GPL 3; a lista e os textos estão em `licencas/terceiros.txt` e vão no pacote. Os ícones, a montanha de fundo e os temas de janela foram desenhados para a Wind. O labwc (GPL 2) e os outros programas são instalados pela distribuição, à parte.

## Idiomas

Português e inglês, conforme o idioma do sistema. Quem usa outro idioma vê o inglês. Os textos em inglês ficam em `idiomas/en.po`, e um dos testes avisa quando falta algum.

## O que depende do computador

Bluetooth, modo avião, bateria, tampa, touchpad, brilho da tela, luz do teclado, microfone, som, suspender e modos de desempenho só aparecem quando o computador tem. Sem Wi-Fi, o botão vira "Internet", da rede por cabo. O que é ligado depois, como um adaptador USB, aparece na hora em que o serviço dele avisa ou quando o painel ou a página abre de novo.

A luz do teclado usa os aparelhos `kbd_backlight` do Linux. Quando o próprio notebook já muda a luz com a tecla, a Wind percebe e não muda de novo.

## O que roda parado

Nada além da interface. Ela dorme até chegar um evento e acorda uma vez por minuto para o relógio. O som avisa quando muda, sem ninguém perguntar; o Bluetooth só é consultado com o painel aberto e só procura aparelhos na página dele, e a busca de arquivos lê o disco só enquanto você digita, sem índice. As notificações ficam na memória e somem ao sair da sessão. As senhas dos aplicativos ficam no chaveiro do sistema (gnome-keyring), que só abre se um aplicativo pedir. O desenho da interface é feito pelo processador, então ela não ocupa a placa de vídeo.

O que vem desligado não existe para o sistema até você ligar: o histórico de cópias, a luz noturna, o clima, a busca na nuvem, os pontos de restauração, o teclado na tela, o leitor de tela e a procura por atualizações. O clima só pergunta à internet quando o menu abre e a resposta guardada passou de 30 minutos.

## O que é baixado só quando você usa

| Onde | O que baixa |
|---|---|
| Tela, Luz noturna | `wlsunset` |
| Captura, Vídeo | `wf-recorder` |
| Contas, Adicionar | `gnome-online-accounts-gtk` e `gvfs` |
| Restauração | `timeshift` |
| Acessibilidade, Teclado na tela | `wvkbd` |
| Acessibilidade, Leitor de tela | `orca` e a voz `espeak-ng` |

Pede a senha uma vez. Nenhum desses é da Wind: ela usa os prontos.

**Captura.** Print abre a barra: foto ou vídeo da tela, de uma janela (só foto) ou de uma área. As fotos vão para Imagens/Capturas de tela e ficam prontas para colar; os vídeos, para Vídeos/Gravações. O vídeo é comprimido pela placa (H.264 por VA-API) e, sem ela, pelo processador. O `wf-recorder` lê a tela pelo compositor, sem permissão especial, e só existe enquanto grava.

**Celular.** Com o pacote `kdeconnect` instalado aparece a página Celular, que liga o serviço dele, pareia, envia arquivos e faz o aparelho tocar. Ele vem desligado, e desligar encerra tudo na hora.

**Ao iniciar.** Em Aplicativos dá para pôr um aplicativo, um comando ou um script para abrir com a sessão. Rodam só como a pessoa, nunca como administrador, e um script que outra conta possa mudar não abre.

**Impressoras.** A procura acha as que falam IPP, na rede ou no cabo, que são quase todas as de hoje e não precisam de programa próprio. Para uma antiga no cabo, a Wind baixa os programas livres e escolhe o dela. Quando é a Wind que instala o CUPS, ele fica dormindo e acorda só para imprimir ou com esta página aberta. Para isso, a página dele no navegador (localhost:631) vem desligada, e ele não guarda cópia do que imprimiu.

**VPN.** Aceita arquivos do WireGuard e do OpenVPN. Depois de adicionada, ela vira um botão no painel da ilha. Nenhuma liga sozinha com o computador.

**Armazenamento.** Mostra o que ocupa o disco em nomes comuns (Sistema, Aplicativos, Jogos, Fotos…); quem abre as pastas é o aplicativo de arquivos. "Limpar o sistema" junta os pacotes guardados, os pacotes e as peças do Flatpak sem uso, os registros com mais de duas semanas e as miniaturas, e mostra tudo antes. "Limpar sozinho" liga um agendamento do systemd, a cada 10 dias ou uma vez por mês, com uma lista fixa que não enxerga as pastas das pessoas; desligado, ele não existe. A senha é pedida só ao escolher. Se houver um jogo ou vídeo em tela cheia, a limpeza espera.

**Loja.** A Wind não traz uma. Se você instalar a do GNOME (`gnome-software` e `gnome-software-plugin-flatpak`), aqui ela só procura e instala: as atualizações ficam na página Atualizações, e ela é encerrada pouco depois de fechar a janela, quando termina o que estava fazendo.

**Clima.** Sem cadastro, os dados são do [Open-Meteo](https://open-meteo.com) (CC BY 4.0, grátis para uso não comercial). Com uma chave sua dá para usar o OpenWeather grátis ou o One Call 4.0, que traz os alertas. A chave fica no chaveiro do sistema.

**Restauração.** O ponto fica no mesmo disco e guarda o sistema, não os seus arquivos. Não substitui um backup. No Wind OS quem faz as cópias é o próprio sistema (`windos-copia`), antes de cada atualização: a página lê `/var/lib/windos/copias.json` e não oferece o Timeshift. Num disco que não permite essas cópias, a página volta a ser a do Timeshift. A linha "Espaço guardado para o sistema", em Armazenamento, também só existe no Wind OS (`windos-reserva`).

**Música.** Funciona com qualquer programa que fale MPRIS, como navegadores, Spotify e mpv. Um ícone aparece na ilha só enquanto algo toca. A capa vem do próprio computador ou, quando o programa só manda um endereço, como o Spotify, da internet: só por https, nunca da rede local, com limite de tamanho e de tempo, uma vez por música e só com o tocador aberto. Com o painel fechado nada é contado nem perguntado, só os avisos dos tocadores são ouvidos.

**Swap no disco.** Em Armazenamento, desligado de fábrica: um arquivo de 2 a 32 GB que entra em uso só depois da memória comprimida (zram). No Btrfs ele fica no subvolume `@swap`, montado em `/swap`, fora das cópias do sistema; no ext4 e no XFS é o `/swapfile`. As linhas dele no `/etc/fstab` vêm depois de um comentário da Wind. Com ele ligado o computador não hiberna. Um instalador pode criar o arquivo de dentro do sistema novo, depois de escrever o `fstab`: `/usr/lib/wind/wind-sistema swap 8 sem-ligar`.

## Compartilhar a tela

Quando um aplicativo pede para ver a tela (chamada de vídeo, OBS), a Wind pergunta o que ele pode ver: uma tela ou só uma janela. Nada vem marcado, e cancelar é recusar. Enquanto alguém vê, um monitor aparece na ilha; clicar nele encerra. Quem entrega a imagem é o `xdg-desktop-portal-wlr`, com a configuração em `/etc/xdg/xdg-desktop-portal-wlr/Wind`.

## Atualizações

"Verificar" lê as listas do apt em uma cópia só sua, sem senha, e pergunta ao Flatpak. A lista vem separada em Wind DE, Wind OS (só em quem o usa), a distribuição e os aplicativos. "Atualizar tudo" faz o mesmo que `apt upgrade` e cuida dos Flatpaks. "Atualizar só este" fica em um grupo: traz junto apenas o que ele precisa, e a tela diz quantos pacotes são. Nenhum dos dois remove pacote: se uma atualização precisar remover algo, a tela diz quantos estão esperando. A senha de administrador só é pedida se houver algo do apt. Arquivos de configuração que você mudou ficam como estão. Fechar a janela não interrompe a instalação. O firmware das peças do computador, com o `fwupd` instalado, é um grupo à parte: nunca entra no "Atualizar tudo", só grava na tomada e depois de uma pergunta e da senha.

O grupo de cada pacote vem do rótulo (Label) que o repositório dele assina: `Wind`, `WindOS`, o da distribuição ou outro, que conta como aplicativo. O ajudante que roda como administrador recebe só uma palavra, de uma lista fixa, e calcula os pacotes por conta própria.

Repositórios de terceiros já configurados no apt (navegador, Steam e outros) entram na mesma lista. Se um deles estiver fora do ar, os outros continuam, e a tela avisa.

Com a chave desligada, a Wind não procura nada. O próprio sistema pode ter o serviço dele (`apt-daily`), que não é da Wind.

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
| `src/areas.rs`, `src/shots.rs`, `src/slide.rs` | Áreas de trabalho, miniaturas e a troca com movimento |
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
| `publicar/` | Assinatura e releases; veja [publicar/LEIA-ME.md](publicar/LEIA-ME.md) |
| `testes/` | Sessão sem monitor com Wi-Fi, Bluetooth e bateria simulados, e os testes de bloqueio, avisos e tela parada |

## O que ainda não faz

- Aplicativos antigos que só conhecem a bandeja do X11 (sem StatusNotifier) não aparecem na setinha.
- O Google Drive não aparece nos arquivos: a peça do GNOME que fazia isso saiu e a nova ainda não foi lançada.
- Wi-Fi de empresa (com usuário e senha) ainda precisa ser configurado por fora.
