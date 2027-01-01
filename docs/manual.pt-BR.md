# Manual da Wind

[English](manual.md) · **Português**

Tudo o que a página principal deixa de fora: atalhos, preferências, o que cada função baixa e o que fazer quando algo falha. A apresentação está no [README](../README.pt-BR.md), e como compilar está em [desenvolvimento](development.pt-BR.md).

## O que tem

- **Dock** no centro, embaixo: botão iniciar e aplicativos, do tamanho exato do que tem dentro. Pode ir para outro lado da tela, ocupar a largura toda, ficar transparente e se ocultar.
- **Menu iniciar**: busca, favoritos, relógio, lista de aplicativos (A a Z ou por categoria) e sessão. Depois que você escolher uma cidade, o clima aparece por padrão em uma pílula junto dos botões. Também pode ficar em um quadro ao lado do relógio, com previsão e alertas ao clicar.
- **Áreas de trabalho** com miniatura das janelas e busca. Começa com uma; ao usar a última nasce outra vazia depois dela, até nove, e a que fica vazia some quando se sai dela. Arrastar uma janela até uma miniatura leva ela para lá. As miniaturas precisam do labwc 0.20 ou mais novo; nos anteriores aparece o ícone.
- **Ilha do sistema** no canto direito, com os ícones de um lado e a hora do outro. A setinha abre a bandeja, o sino abre as notificações e o resto abre o painel de som, brilho, luz do teclado, rede, VPN, Bluetooth e energia. O tocador de música fica num cartão solto, junto do painel, e a nota da ilha abre só ele. Em **Editar botões** você muda a ordem, tira e adiciona: além dos de fábrica, há Não perturbe, Luz noturna, Tema escuro, GameMode, Teclado na tela e os seus próprios atalhos, de aplicativo ou de comando.
- **Notificações**: aviso em cima da ilha, lista com "Limpar" e "Não perturbe". Nada aparece sobre jogo ou vídeo em tela cheia.
- **Bandeja**: aplicativos em segundo plano, como Steam e Discord. A setinha só aparece quando há algum.
- **Tela de bloqueio** e **senha de administrador** no mesmo estilo.
- **Configurações**: aparência, dock, menu, janelas, monitores e luz noturna, som, energia, data e hora, teclado e mouse, acessibilidade, aplicativos, contas (o seu nome e a sua senha, e as da internet), impressoras, celular, armazenamento, restauração e atualizações. Fecha de verdade: não fica nada rodando.
- **Atualizador único**: apt e Flatpak na mesma lista. Só procura quando você pede, ou uma vez por dia se você ligar a chave, e nunca instala sozinho.
- **Aplicativos de fora** no mesmo visual: os do GNOME, os antigos em GTK 3 e os do KDE seguem o tema, a letra e a cor.
- **Papel de parede** próprio: três montanhas na neve.

A interface roda em um processo só (`wind-shell`, em Rust + GTK4), por cima do compositor **labwc** oficial. A tela de bloqueio e a janela de senha rodam à parte, e só enquanto estão na tela: assim uma falha na interface não libera o computador, e a senha nunca passa pelo processo que fica aberto o tempo todo.

## Testar

**Em uma janela**, sem sair do ambiente atual:

```sh
wind-janela
```

A tecla Super fica com o ambiente de fora; dentro da janela, clique no botão iniciar. Para fechar: menu iniciar, Sair. Nesse modo as notificações, o bloqueio e os pedidos de senha do ambiente de fora continuam com ele; bloquear ali dentro bloqueia só a janela.

**Como sessão completa:** saia da conta, escolha seu usuário na tela de login, clique na engrenagem e escolha **Wind**. A opção "labwc" que aparece ao lado é do próprio compositor, sem a interface. Para voltar, saia e escolha **Ubuntu** (ou GNOME) na mesma engrenagem.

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

Já arrastando uma janela pela barra de título, segure Shift para usar a prévia de regiões do próprio labwc e solte para encaixar na região marcada. Arrastar para a borda de cima continua maximizando e, ao soltar, uma lingueta aparece ali por uns segundos: puxe o ponteiro para ela, ou clique, e a barra de layouts desce. Ela só vem depois de soltar porque durante o arraste o labwc trata o ponteiro sozinho, sem avisar a interface. Super + Z e o botão direito no maximizar abrem a mesma barra, e a lingueta se desliga em Configurações, Janelas.

Use Tab ou as setas e Enter para navegar pela dock e ilha depois de Super + T ou Super + B; Esc devolve o teclado à janela. Em Configurações, F6 alterna entre a lista de páginas e o conteúdo.

Na dock e na ilha pelo teclado: setas andam, Enter abre, a tecla Menu mostra as opções e Esc sai. As teclas de brilho, volume, luz do teclado e o botão de ligar também funcionam.

Na dock: clique abre, minimiza ou traz de volta; botão do meio abre outra janela; botão direito mostra as ações do aplicativo, fixa, tira e fecha. No menu iniciar e na busca, o botão direito também cria um atalho na área de trabalho e desinstala: a janela mostra o que sai junto, o que só ele usava e as pastas de configuração, e recusa tirar algo de que a Wind ou o sistema precisa. No painel, o botão direito em uma rede salva ou em um aparelho Bluetooth pareado o esquece.

Um programa baixado entra no "Abrir local do arquivo" e no "Desinstalar" se o atalho dele em `~/.local/share/applications` tiver `X-Wind-Caminho` (o arquivo ou a pasta), `X-Wind-Remover` (o comando que tira sem perguntar) e, se houver, `X-Wind-Dados` (as pastas que são só dele, separadas por `;`, apagadas quando o comando recebe `--dados`).

## Projetos recentes

No botão direito de uma pasta encontrada pela busca ou na área de trabalho, **Abrir projeto no VS Code** abre a pasta no editor já instalado; **Abrir projeto no terminal** abre o terminal nessa pasta. Não instala software por conta própria. Quem usa Nemo no Wind OS encontra as mesmas duas opções no botão direito de uma pasta.

Depois de abrir um projeto, aparece **Projetos recentes** na lista de aplicativos do menu iniciar. Guarda até oito pastas locais e o último programa escolhido (VS Code ou terminal). O botão de esquecer e **Limpar lista** só tiram esses atalhos, sem apagar arquivos. A lista é particular, fica na pasta de preferências da Wind e não entra no relato de erro; não procura projetos sozinha e não acessa a rede.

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

**Permissões.** Se houver Flatpak, Aplicativos → Permissões mostra os aplicativos instalados na conta e no sistema. As concessões diretas do sandbox e os arquivos compartilhados pelo portal aparecem separados, e você pode revogá-los só para sua conta, sem senha. Também dá para negar a câmera pelo portal e retirar o soquete PulseAudio (inclui microfone e reprodução). Acesso amplo a dispositivos (all ou usb) pode ser removido, mas outros equipamentos podem parar de funcionar. Não há bloqueio universal de câmera ou microfone: aplicativos podem ter outros caminhos de acesso, e os limites estáticos valem depois de fechar e abrir o aplicativo. Nada é consultado até entrar na página; não há serviço em segundo plano.

**Ao iniciar.** Em Aplicativos dá para pôr um aplicativo, um comando ou um script para abrir com a sessão. Rodam só como a pessoa, nunca como administrador, e um script que outra conta possa mudar não abre.

**Impressoras.** A procura acha as que falam IPP, na rede ou no cabo, que são quase todas as de hoje e não precisam de programa próprio. Para uma antiga no cabo, a Wind baixa os programas livres e escolhe o dela. Quando é a Wind que instala o CUPS, ele fica dormindo e acorda só para imprimir ou com esta página aberta. Para isso, a página dele no navegador (localhost:631) vem desligada, e ele não guarda cópia do que imprimiu.

**VPN.** Aceita arquivos do WireGuard e do OpenVPN. Depois de adicionada, ela vira um botão no painel da ilha. Nenhuma liga sozinha com o computador.

**Armazenamento.** Mostra o que ocupa o disco em nomes comuns (Sistema, Aplicativos, Jogos, Fotos…); quem abre as pastas é o aplicativo de arquivos. "Limpar o sistema" junta os pacotes guardados, os pacotes e as peças do Flatpak sem uso, os registros com mais de duas semanas e as miniaturas, e mostra tudo antes. "Limpar sozinho" liga um agendamento do systemd, a cada 10 dias ou uma vez por mês, com uma lista fixa que não enxerga as pastas das pessoas; desligado, ele não existe. A senha é pedida só ao escolher. Se houver um jogo ou vídeo em tela cheia, a limpeza espera.

**Loja.** A Wind não traz uma. Se você instalar a do GNOME (`gnome-software` e `gnome-software-plugin-flatpak`), aqui ela só procura e instala: as atualizações ficam na página Atualizações, e ela é encerrada pouco depois de fechar a janela, quando termina o que estava fazendo.

**Clima.** Sem cadastro, os dados são do [Open-Meteo](https://open-meteo.com) (CC BY 4.0, grátis para uso não comercial). Com uma chave sua dá para usar o OpenWeather grátis ou o One Call 4.0, que traz os alertas. A chave fica no chaveiro do sistema.

**Restauração.** O ponto fica no mesmo disco e guarda o sistema, não os seus arquivos. Não substitui um backup. No Wind OS quem faz as cópias é o próprio sistema (`windos-copia`), antes de cada atualização: a página lê `/var/lib/windos/copias.json` e não oferece o Timeshift. Num disco que não permite essas cópias, a página volta a ser a do Timeshift. A linha "Espaço guardado para o sistema", em Armazenamento, também só existe no Wind OS (`windos-reserva`).

**Música.** Funciona com qualquer programa que fale MPRIS, como navegadores, Spotify e mpv. Um ícone aparece na ilha só enquanto algo toca. A capa vem do próprio computador ou, quando o programa só manda um endereço, como o Spotify, da internet: só por https, nunca da rede local, com limite de tamanho e de tempo, uma vez por música e só com o tocador aberto. Com o painel fechado nada é contado nem perguntado, só os avisos dos tocadores são ouvidos.

**Swap no disco.** Em Armazenamento, desligado de fábrica: um arquivo de 2 a 32 GB que entra em uso só depois da memória comprimida (zram). No Btrfs ele fica no subvolume `@swap`, montado em `/swap`, fora das cópias do sistema; no ext4 e no XFS é o `/swapfile`. As linhas dele no `/etc/fstab` vêm depois de um comentário da Wind. Com ele ligado o computador não hiberna. Um instalador pode criar o arquivo de dentro do sistema novo, depois de escrever o `fstab`: `/usr/lib/wind/wind-sistema swap 8 sem-ligar`.

## Jogos

Em Configurações, **Jogos**, adicione um jogo instalado ou um arquivo do computador (AppImage, `.sh` ou binário). As escolhas valem quando o jogo abre pela dock, pelo menu ou pela área de trabalho.

- **Placa de vídeo:** só aparece quando o computador tem mais de uma. Ainda não vale para os jogos de Windows abertos pelo Aplicativos de Windows, no Wind OS.
- **MangoHud:** o pacote do Debian ou a peça do Flatpak, o que o jogo precisar. Se faltar, a Wind baixa e pede a senha uma vez. Você escolhe o que ele mostra, o lugar, o tamanho e o limite de quadros; no jogo, Shift direito + F12 mostra ou esconde. Quem já tem um `MangoHud.conf` continua com ele até escolher outra coisa aqui.
- **GameMode:** liga com o jogo e desliga quando ele fecha. Nos jogos de Windows, quem liga é o Aplicativos de Windows.
- **Steam:** uma entrada só, para os jogos que ela abre. O MangoHud vale nos que usam Vulkan. Feche a Steam e abra de novo para uma mudança valer.

## Atualizações

"Verificar" lê as listas do apt em uma cópia só sua, sem senha, e pergunta ao Flatpak. A lista vem separada em Wind DE, Wind OS (só em quem o usa), a distribuição e os aplicativos. "Atualizar tudo" faz o mesmo que `apt upgrade` e cuida dos Flatpaks. "Atualizar só este" fica em um grupo: traz junto apenas o que ele precisa, e a tela diz quantos pacotes são. Nenhum dos dois remove pacote: se uma atualização precisar remover algo, a tela diz quantos estão esperando. A senha de administrador só é pedida se houver algo do apt. Arquivos de configuração que você mudou ficam como estão. Fechar a janela não interrompe a instalação. O firmware das peças do computador, com o `fwupd` instalado, é um grupo à parte: nunca entra no "Atualizar tudo", só grava na tomada e depois de uma pergunta e da senha.

O grupo de cada pacote vem do rótulo (Label) que o repositório dele assina: `Wind`, `WindOS`, o da distribuição ou outro, que conta como aplicativo. O ajudante que roda como administrador recebe só uma palavra, de uma lista fixa, e calcula os pacotes por conta própria.

Repositórios de terceiros já configurados no apt (navegador, Steam e outros) entram na mesma lista. Se um deles estiver fora do ar, os outros continuam, e a tela avisa.

Com a chave desligada, a Wind não procura nada. O próprio sistema pode ter o serviço dele (`apt-daily`), que não é da Wind.

## Compartilhar a tela

Quando um aplicativo pede para ver a tela (chamada de vídeo, OBS), a Wind pergunta o que ele pode ver: uma tela ou só uma janela. Nada vem marcado, e cancelar é recusar. Enquanto alguém vê, um monitor aparece na ilha; clicar nele encerra. Quem entrega a imagem é o `xdg-desktop-portal-wlr`, com a configuração em `/etc/xdg/xdg-desktop-portal-wlr/Wind`.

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
# a lingueta dos layouts, depois de soltar no alto
oferecer_layouts=true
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
# nao, quadro ou compacto (padrão; exige uma cidade)
estilo=compacto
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

## Tela de entrada

Quem quiser pode trocar a tela de entrada do computador pela da Wind, que tem o mesmo visual do bloqueio. Ela é opcional, não é ligada pelo pacote e usa o **greetd**, que confere a senha e abre a sessão. Em `/etc/greetd/config.toml`:

```toml
[default_session]
command = "wind-entrada"
user = "_greetd"
```

Com uma conta só, ela pede direto a senha. Com mais de uma, começa pela última usada. A escolha de ambiente só aparece se houver outro instalado, inclusive os que ainda usam o X11, como o Cinnamon e o Xfce (esses precisam do pacote `xinit`). Nenhuma senha é guardada: em disco ficam só o último usuário e o ambiente dele, em `~_greetd/.cache/wind-entrada`.

## O que roda parado

Nada além da interface. Ela dorme até chegar um evento e acorda uma vez por minuto para o relógio. O som avisa quando muda, sem ninguém perguntar; a Wind observa somente mudanças do adaptador Bluetooth para lembrar o estado escolhido, consulta a lista com o painel aberto e só procura aparelhos na página dele, e a busca de arquivos lê o disco só enquanto você digita, sem índice. As notificações ficam na memória e somem ao sair da sessão. As senhas dos aplicativos ficam no chaveiro do sistema (gnome-keyring), que só abre se um aplicativo pedir. O desenho da interface é feito pelo processador, então ela não ocupa a placa de vídeo.

O que vem desligado não existe para o sistema até você ligar: o histórico de cópias, a luz noturna, a busca na nuvem, os pontos de restauração, o teclado na tela, o leitor de tela e a procura por atualizações. Sem cidade escolhida, o clima não consulta a internet. Com a cidade configurada, só pergunta à internet quando o menu abre e a resposta guardada passou de 30 minutos.

## O que depende do computador

Bluetooth, modo avião, bateria, tampa, touchpad, brilho da tela, luz do teclado, microfone, som, suspender e modos de desempenho só aparecem quando o computador tem. Sem Wi-Fi, o botão vira "Internet", da rede por cabo. O que é ligado depois, como um adaptador USB, aparece na hora em que o serviço dele avisa ou quando o painel ou a página abre de novo.

A luz do teclado usa os aparelhos `kbd_backlight` do Linux. Quando o próprio notebook já muda a luz com a tecla, a Wind percebe e não muda de novo.

## Idiomas

Português e inglês, conforme o idioma do sistema. Quem usa outro idioma vê o inglês. Os textos em inglês ficam em `idiomas/en.po`, e um dos testes avisa quando falta algum.

### Outras contas locais

Configurações → Contas permite criar uma conta comum e mudar o nome ou redefinir a senha de outra conta local; um administrador precisa autorizar cada operação. As senhas nunca passam pelos argumentos do comando. A senha de uma conta nova deve ter pelo menos oito caracteres. Ali também se dá ou tira a permissão de administrador, e se apaga a conta: sem marcar que os arquivos vão junto, a pasta pessoal fica guardada em `/home`, com `-guardada` no nome e só para o administrador. O computador nunca fica sem um administrador com senha, e uma conta em uso não é apagada.

A tela de bloqueio pode trocar para uma tela de entrada já aberta na mesma estação, quando o gerenciador de entrada oferece uma. A área de trabalho atual continua bloqueada, e a tela de entrada autentica o outro usuário. Na configuração de uma só sessão do greetd, salve o trabalho e saia da sessão antes de entrar em outra conta. A troca rápida para uma sessão nova depende do gerenciador de entrada.

## Se a dock ou a ilha sumirem

A interface tenta reabrir sozinha após uma queda. Se ela não voltar, **Ctrl + Alt + T** abre um terminal, **Super + E** abre arquivos e **Super + I** abre Configurações, mesmo sem a interface. Use Configurações → Sobre para restaurar os padrões ou guardar um relato de erro; no terminal, `wind-shell` tenta abrir a interface de novo.


## Ambientes de programação

Abra **Ambientes de programação** pelo menu iniciar. Instale Podman e Distrobox sob pedido pelos repositórios do sistema, escolha Node.js, Python ou Flutter e uma pasta de projeto que já existe. Cada ambiente tem seu contêiner Debian 13 e uma pasta pessoal separada; as ferramentas e versões são as do Debian estável, com exceção do SDK Flutter estável, baixado de seu arquivo oficial e conferido com o SHA-256 publicado. O SDK Flutter pode precisar de vários gigabytes e prepara o desenvolvimento para Linux, não o Android Studio nem um emulador Android.

**O Distrobox não é uma barreira de segurança.** Ele se integra ao sistema e pode acessar seus arquivos; rode apenas código confiável. O Podman funciona localmente e sem root no sistema. Se faltarem condições para contêineres sem root (por exemplo, IDs de usuários e grupos subordinados ou namespaces de usuário), a preparação mostra o problema em vez de habilitar o acesso de administrador.

Nada roda ao entrar. Criar e atualizar baixam as ferramentas sob pedido. A atualização exige o ambiente parado; terminada a preparação ou atualização, a Wind para o contêiner novamente. **Abrir terminal** inicia o ambiente na pasta do projeto escolhida. Com Python, crie um ambiente virtual ali com `python3 -m venv .venv` e depois `source .venv/bin/activate`. Os comandos do Flutter ficam no SDK da pasta pessoal separada.

Os botões **Parar** e **Remover** perguntam antes: parar encerra os processos em execução no contêiner, e remover apaga o sistema de arquivos do contêiner, inclusive os pacotes e os arquivos guardados ali. A pasta do projeto escolhida **nunca é apagada pela Wind**. A remoção padrão apaga também a pasta pessoal separada criada e conferida pela Wind (inclusive seu SDK e os arquivos que você guardou ali), mostrando os dois caminhos antes de confirmar. Desmarque essa opção para guardar a pasta pessoal como uma cópia visível no aplicativo; depois você pode abrir ou apagar a cópia. Se você apagar o projeto por conta própria, ainda pode remover o ambiente e sua pasta gerenciada. A Wind recusa a limpeza de um caminho não reconhecido, sobreposto ao projeto ou substituído por um link, e nunca limpa outros contêineres ou imagens do Podman.

## Se a tela de bloqueio ou a janela de senha falhar

A tela de bloqueio confere a mesma senha da sua conta. Se ela cair, volta sozinha, e a área de trabalho continua escondida. Se mesmo assim algo prender você:

1. Aperte **Super + L**, ou o atalho de bloquear que você escolheu. Isso reabre a tela de bloqueio se ela tiver sumido.
2. Aperte **Ctrl + Alt + F3**, entre com seu usuário e senha nesse terminal. Rode `loginctl list-sessions` para identificar a sessão gráfica.
3. Em último caso, no mesmo terminal, `loginctl terminate-session ID` (usando a sessão gráfica, não o terminal) encerra a sessão da Wind e volta para a tela de login. O que não estava salvo se perde.

Nem sinal de outro processo nem `loginctl unlock-session` liberam a tela: a pessoa precisa confirmar a senha na própria tela de bloqueio.

Depois, em Configurações, **Sobre**, "Relato de erro" junta em um arquivo de texto as versões, as preferências e os avisos da Wind e do labwc. Nada é enviado. O nome do usuário, o do computador, a cidade do clima, os monitores e os comandos dos seus atalhos ficam de fora. Na mesma página, "Restaurar padrões" desfaz as mudanças de aparência e de uso, e dá para voltar atrás.

Se a janela de senha de administrador não abrir, o comando com `sudo` em um terminal continua funcionando igual.

As regras da senha ficam em `/etc/pam.d/wind-bloqueio`. Sem esse arquivo a Wind não bloqueia, para não prender ninguém.

## Trocar ou tirar

Dá para instalar outro ambiente e tirar a Wind quando quiser. Antes de tirar um pacote sem o qual o computador ficaria sem ambiente gráfico, tela de entrada, rede, kernel ou o programa que liga o sistema, o `apt` mostra o que vai acontecer e pede para escrever "sim". Com outro ambiente instalado ele nem pergunta. Sem um terminal para perguntar, a remoção não segue. Quem monta sistemas por roteiro desliga isso criando `/etc/wind/sem-aviso`.

## Remover

```sh
sudo apt purge wind && sudo apt autoremove
rm -r ~/.config/wind    # só as suas preferências da Wind
```

## O que ainda não faz

- Aplicativos antigos que só conhecem a bandeja do X11 (sem StatusNotifier) não aparecem na setinha.
- O Google Drive não aparece nos arquivos: a peça do GNOME que fazia isso saiu e a nova ainda não foi lançada.
- Wi-Fi de empresa (com usuário e senha) ainda precisa ser configurado por fora.


## Preferências portáteis

Em Configurações, **Sobre**, exporte as preferências portáteis para um arquivo JSON e importe-o na outra Wind. A cópia inclui dock, tema, atalhos e ordem dos botões do painel; não inclui monitores, contas, senhas, imagens, programas de início ou serviços. Se quiser levar atalhos de comando, marque a opção de incluí-los e não use comandos com senhas, chaves ou dados pessoais. Importar não executa comandos. O arquivo deve ser de uma fonte confiável.

Depois de mudar preferências locais em uma página das Configurações, aparece a opção **Desfazer** no alto. Ela volta somente as mudanças reversíveis daquela página nesta abertura das Configurações, sem mexer no que mudou em outra página ou desfazer instalação, conta, disco ou outras operações do sistema. Se a mesma preferência foi alterada de outro lugar, a Wind avisa e não desfaz nada.

A Wind lembra a última mudança do Bluetooth de cada adaptador (pela identificação dele, não pelo número hci). Ao iniciar ou recolocá-lo, só tenta recuperar a escolha anterior de ligado se o rádio estiver livre e a sessão estiver ativa; uma mudança mais nova, o bloqueio físico ou de avião e a política explícita da distribuição têm prioridade. O Wind OS vem com o AutoEnable do BlueZ desativado de fábrica.

O brilho interno e a luz do teclado ficam a cargo do valor por aparelho que o systemd-backlight guarda no desligamento normal e recupera ao ligar. A Wind não grava por cima dele ao entrar, suspender ou voltar da suspensão. O botão da luz do teclado também lembra separadamente o último nível aceso antes de desligar. Monitores DDC externos guardam o brilho no próprio firmware quando suportado; a Wind não aplica um valor de outro monitor ao reconectá-lo.
