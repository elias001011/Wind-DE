<p align="center">
  <img src="docs/banner.pt-BR.png" alt="Wind, o ambiente gráfico do Wind OS. Leve, bonita e sem nada rodando sem você pedir." width="100%">
</p>

<p align="center">
  <a href="https://github.com/elias001011/Wind-DE/releases/latest"><img alt="Versão mais nova" src="https://img.shields.io/github/v/release/elias001011/Wind-DE?label=vers%C3%A3o&color=2ea44f"></a>
  <img alt="Feita para o Debian Testing" src="https://img.shields.io/badge/para-Debian%20Testing-a80030">
  <img alt="Rust e GTK4" src="https://img.shields.io/badge/Rust%20%2B%20GTK4-000000">
  <img alt="Wayland sobre o labwc" src="https://img.shields.io/badge/Wayland-labwc-111111">
  <img alt="Licença GPL-3.0" src="https://img.shields.io/badge/licen%C3%A7a-GPL--3.0-blue">
</p>

<p align="center"><a href="README.md">English</a> · <strong>Português</strong></p>

<h1 align="center">Um ambiente que não fica no seu caminho</h1>

<p align="center">
A Wind é um ambiente completo para Linux: dock, menu iniciar, painel do sistema e configurações em um programa só, e leve.<br>
Ela é bonita, responde na hora e não faz nada pelas suas costas.
</p>

<p align="center">
  <a href="https://github.com/elias001011/Wind-DE/releases/latest"><strong>Baixar a Wind</strong></a> ·
  <a href="https://github.com/elias001011/Wind-OS/blob/main/README.pt-BR.md"><strong>Quero o sistema completo, o Wind OS</strong></a> ·
  <a href="docs/manual.pt-BR.md">Manual</a>
</p>

<p align="center">
  <img src="docs/images/pt-BR/desktop.jpg" alt="Área de trabalho da Wind com uma pasta de fotos aberta, o tocador de música e o painel do sistema" width="100%">
</p>

> [!NOTE]
> **A Wind está em teste público.** Ela funciona de ponta a ponta, mas é nova e ainda precisa rodar em muitos computadores diferentes. [Veja em que pé ela está.](#em-que-pé-está)

## Por que a Wind

- **Leve de verdade.** A interface inteira é um programa só. Parada, ela usa cerca de 35 MB de memória.
- **Quieta de fábrica.** Não procura atualização, não indexa arquivos e não registra o que você faz. O que vem desligado só roda depois que você liga.
- **Do seu jeito.** Preto absoluto, grafite ou claro. Nove cores de destaque. Dock em qualquer lado da tela.
- **Fácil de testar, fácil de tirar.** Ela entra ao lado do ambiente que você já tem e sai com um comando.

## Cada jogo do seu jeito

> **Chega na próxima versão.** A página Jogos já está pronta no código e vem com o próximo lançamento.

Adicione o jogo uma vez e escolha o que ele recebe: em qual **placa de vídeo** ele roda, o **MangoHud** com quadros por segundo e temperaturas, e o **GameMode**, para mais desempenho enquanto ele está aberto. Vale para jogos instalados, do Flatpak e arquivos soltos, como um AppImage. A Steam tem a entrada dela, para os jogos que ela abre.

<p align="center">
  <img src="docs/images/pt-BR/games.jpg" alt="Página Jogos das Configurações, com a placa de vídeo, o MangoHud e o GameMode de um jogo" width="85%">
  <br><sub>A página como ela é, em uma sessão de teste. As placas de vídeo da lista são exemplos.</sub>
</p>

Você decide o que o MangoHud mostra, o lugar, o tamanho e o limite de quadros, com um exemplo ali mesmo. Os arquivos do jogo nunca são mexidos, e quando ele fecha tudo volta ao normal.

## Tudo a uma tecla

Aperte **Super** e comece a digitar. O menu acha seus aplicativos, seus arquivos e a página certa das configurações, e deixa os favoritos à mão. O clima pode ficar ao lado do relógio, se você quiser.

<p align="center">
  <img src="docs/images/pt-BR/menu.jpg" alt="Menu iniciar com busca, favoritos, lista de aplicativos e relógio" width="100%">
</p>

## O sistema em um canto só

Som, brilho, Wi-Fi, Bluetooth, VPN, energia, notificações e a sua música ficam em um lugar: a ilha, no canto da tela. O que o seu computador não tem, como bateria ou luz no teclado, simplesmente não aparece.

<p align="center">
  <img src="docs/images/pt-BR/panel.jpg" alt="Painel do sistema com o tocador de música, volume, brilho e botões rápidos" width="420">
</p>

## Áreas de trabalho que nascem conforme o uso

Você começa com uma. Ao usar, já tem outra vazia esperando depois dela, até nove. **Super + Tab** mostra todas as janelas abertas, e arrastar uma para outra área leva ela para lá.

<p align="center">
  <img src="docs/images/pt-BR/workspaces.jpg" alt="Visão geral das áreas de trabalho, com a prévia de cada janela aberta" width="100%">
</p>

## Divida a tela em dois cliques

**Super + Z** traz as divisões prontas: metades, terços, uma janela grande com duas pequenas. Escolha um lugar e o que vai no próximo.

<p align="center">
  <img src="docs/images/pt-BR/layouts.jpg" alt="Barra de layouts sobre duas janelas lado a lado" width="100%">
</p>

## O seu visual, até na cor

| Preto | Grafite | Claro |
|:---:|:---:|:---:|
| <img src="docs/images/pt-BR/desktop.jpg" alt="Tema preto"> | <img src="docs/images/pt-BR/theme-graphite.jpg" alt="Tema grafite com destaque roxo"> | <img src="docs/images/pt-BR/theme-light.jpg" alt="Tema claro com destaque azul"> |

Os aplicativos do GNOME, do KDE e os GTK mais antigos seguem o tema, a letra e a cor que você escolher, e tudo parece uma coisa só.

## Atualizações que esperam por você

Uma lista para tudo: o ambiente, o sistema e os seus aplicativos, do apt e do Flatpak. Atualize tudo ou só um grupo. A Wind **nunca instala nada sozinha**, e só procura atualizações quando você pede.

<p align="center">
  <img src="docs/images/pt-BR/updates.jpg" alt="Página Atualizações, com um grupo do ambiente e outro do sistema" width="85%">
</p>

## Capture o que está na tela

**Print** abre a barra: foto ou vídeo, da tela inteira, de uma janela ou de uma área. A foto já fica pronta para colar.

<p align="center">
  <img src="docs/images/pt-BR/capture.jpg" alt="Barra de captura com uma área da tela selecionada" width="100%">
</p>

## E enquanto você joga

- **Nada aparece por cima do jogo.** Com jogo ou vídeo em tela cheia, as notificações vão direto para a lista e a tela não apaga.
- **A placa de vídeo é do jogo.** A Wind desenha a interface pelo processador.
- **A limpeza também espera.** A limpeza automática, se você ligar, aguarda o jogo em tela cheia fechar.
- **Desempenho à mão.** Troque para o modo desempenho pelo painel.

## E tem mais

| | |
|---|---|
| **Bloqueio à parte** | A tela de bloqueio roda separada do resto da interface, e uma falha no ambiente não libera o computador. |
| **Compartilhar a tela com o seu sim** | Você escolhe o que cada aplicativo vê, e um sinal fica na ilha enquanto alguém está vendo. |
| **Atalhos do seu jeito** | Troque quase qualquer um, ou crie um para um aplicativo ou comando. |
| **Acessibilidade** | Lupa, alto contraste, leitor de tela, teclado na tela e mouse pelo teclado. |
| **Armazenamento sem mistério** | Veja o que ocupa o disco em palavras comuns, e limpe depois de ver a lista. |
| **Impressoras, celular e VPN** | Tudo nas Configurações, sem nada rodando até você usar. |
| **Português e inglês** | Segue o idioma do sistema, ou o que você escolher. |

## Instalar

**Quer o sistema completo?** Vá de [Wind OS](https://github.com/elias001011/Wind-OS/blob/main/README.pt-BR.md): a Wind já vem pronta, com instalador.

**Já usa o Debian Testing?** Baixe o `.deb` da [versão mais nova](https://github.com/elias001011/Wind-DE/releases/latest) e instale:

```sh
sudo apt install ./wind_*_amd64.deb
```

Saia da conta, escolha **Wind** na tela de entrada e entre. O seu ambiente atual continua igual, e as próximas versões chegam pela página Atualizações.

## Em que pé está

A Wind ainda não chegou à versão 1.0, e a gente prefere deixar isso claro.

- **Testado:** a interface inteira, em português e inglês, em sessões e máquinas virtuais com Debian Testing, além de mais de 170 testes automáticos que rodam antes de cada versão sair.
- **Falta gente testando:** computadores, notebooks e placas de vídeo diferentes (NVIDIA principalmente), jogos, impressoras de verdade, VPN do WireGuard e contas do Nextcloud.

Achou algo errado? [Conte para a gente](https://github.com/elias001011/Wind-DE/issues). Em Configurações, **Sobre**, o relato de erro junta o que precisamos saber, e nada é enviado sem você.

## Venha junto

Estamos reunindo desenvolvedores e testers que querem um ambiente que respeita quem usa. Instale, tente quebrar e [conte o que aconteceu](https://github.com/elias001011/Wind-DE/issues). Cada relato deixa a próxima versão melhor.

- [Manual](docs/manual.pt-BR.md): atalhos, preferências e o que fazer se algo falhar
- [Desenvolvimento](docs/development.pt-BR.md): como compilar e onde fica cada coisa
- [Wind OS](https://github.com/elias001011/Wind-OS/blob/main/README.pt-BR.md): o sistema que traz a Wind

## Licença

Software livre, sob a [GPL-3.0](LICENSE). Copyright (C) 2026 Elias Nunes.
