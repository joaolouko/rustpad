# Como contribuir

Obrigado pelo interesse! Contribuições de código, testes, traduções, ícones e relatos de bugs
são bem-vindas.

## Ambiente

1. Instale o Rust estável (1.95+) via [rustup](https://rustup.rs).
2. `cargo run` para rodar em modo debug (as dependências são otimizadas mesmo em debug, para o
   áudio não engasgar).
3. Use `RUSTPAD_CONFIG=caminho/teste.json` para não mexer na sua biblioteca real.
4. `RUST_LOG=rustpad=debug` mostra logs detalhados no console.

## Antes de abrir um PR

```powershell
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
cargo test -- --include-ignored   # se você tiver uma saída de áudio
```

## Diretrizes

- Leia [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Em resumo:
  - a UI só emite `Action`s; mutações acontecem em `RustPadApp::apply`;
  - nada de I/O ou operações lentas na thread da UI;
  - o motor de áudio não depende de egui;
  - código que roda no callback de áudio (`audio::voice`) não pode bloquear nem alocar.
- Lógica nova deve vir com testes unitários (prefira funções puras, como `audio::plan`).
- Campos novos persistidos precisam de `#[serde(default)]`.
- Textos da interface estão em português do Brasil.
- Não adicione botões ou opções que não executem uma ação real.
- Mantenha as dependências enxutas; justifique novas crates no PR (licença compatível com MIT).

## Reportando bugs

Inclua sistema operacional, versão do RustPad, passos para reproduzir e, se possível, o log com
`RUST_LOG=rustpad=debug`. Para problemas de áudio, informe o dispositivo de saída e se a opção
de baixa latência está ligada.

## Licença

Ao contribuir você concorda que sua contribuição será licenciada sob a [licença MIT](LICENSE).
