# wind-ui

As peças visuais da Wind, para os programas dela terem a mesma cara: cores e letra, linhas, blocos, chaves,
listas de escolha, janela de pergunta, ícones, botões da janela e tradução. A própria interface usa estas peças.

## Como usar

```toml
[dependencies]
wind-ui = { git = "https://github.com/elias001011/Wind-DE", rev = "…" }
gtk = { package = "gtk4", version = "0.11", features = ["v4_18"] }

[dev-dependencies]
wind-ui = { git = "https://github.com/elias001011/Wind-DE", rev = "…", features = ["testes"] }
```

`rev` é o commit inteiro. A versão do `gtk4` tem que ser a mesma daqui.

- `wind_ui::start(include_str!("../idiomas/en.po"))` na primeira linha do `main`, com a tradução do programa.
- `wind_ui::follow(&app)` antes de `app.run()`: tema, cor de destaque, letra e ícones seguem as Configurações, ao vivo.
- `window::new` e `window::page` fazem a janela; `pieces` tem o que vai dentro; `dialog::ask` pergunta.
- Tamanhos sempre por `style::px`, e textos por `tr("…")` ou `tf!("… {}", x)`.
- `i18n::untranslated` serve para um teste que falha quando falta tradução.

`cargo run -p wind-ui --example pecas` abre uma janela com as peças.
