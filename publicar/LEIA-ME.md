# Publicar uma versão da Wind

Cada release do GitHub leva o pacote `.deb` e um repositório apt assinado, no mesmo nível: `InRelease`, `Packages.gz` e os pacotes. O pacote da Wind instala o endereço `releases/latest/download` como fonte do apt (`wind.sources`) e a chave pública. A partir daí, o atualizador da Wind enxerga cada release nova no grupo "Wind DE".

## Uma vez só

1. Deixe o repositório público. As atualizações são baixadas sem login.
2. No seu computador, na pasta do projeto, rode `publicar/chave.sh` e siga o que ele disser. A mesma chave assina a Wind e o Wind OS. A chave secreta não deve passar por conversa, e-mail nem commit.

Enquanto `publicar/wind.asc` não existir, o pacote sai sem a fonte de atualizações. Por isso a chave vem antes da imagem que as pessoas vão instalar.

## Cada versão

1. Mude `version` no `Cargo.toml` e rode `cargo check`, que atualiza o `Cargo.lock`. Envie para a `main`.
2. Crie a tag com o mesmo número: `git tag v0.6.0 && git push origin v0.6.0`.

A ação "Publicar" compila no Debian Testing, roda os testes, assina e cria a release. Se algo falhar, nada fica público. Com "-" na versão, como `v0.7.0-beta.1`, sai um pré-lançamento, que não chega a quem só atualiza.

Para só conferir se compila, sem publicar: no GitHub, Actions, Publicar, Run workflow.

## Detalhes

- `Suites: /`, e não `./`: com `./` o apt pede o arquivo por um caminho que não existe nas releases.
- A release leva também o pacote da versão anterior, para quem leu a lista logo antes da troca. Se a troca cair no meio de uma verificação, o apt recusa a mistura, e a próxima verificação resolve.
- O pacote é feito para o Debian Testing. Em outra distribuição, as versões das bibliotecas podem não bater.
- O Wind OS usa o mesmo caminho: esta pasta e a ação são iguais lá, e só mudam `projeto.sh`, `montar.sh` e o endereço em `*.sources`. Cada projeto publica as releases dele, e o atualizador mostra os dois separados.
- Para testar sem publicar, `testes/releases-falsas.py` imita os endereços do GitHub.

Os pacotes da release anterior só são reaproveitados se a assinatura de `InRelease` conferir com `wind.asc`, o SHA256 de `Packages.gz` conferir com o índice assinado e cada .deb corresponder ao tamanho e SHA256 de lá. Uma release histórica incompleta, alterada ou sem assinatura válida interrompe a publicação: não é assinada de novo às cegas. Confira o histórico e corrija a release anterior por um procedimento explícito, sem desativar essa verificação.
