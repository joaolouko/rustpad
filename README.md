# RustPad

**Soundpad desktop leve, moderno, gratuito e open-source, escrito em Rust.**

Importe seus próprios arquivos de áudio, organize-os em categorias e dispare-os
com um clique ou com atalhos globais de teclado, mesmo com o app minimizado.
Funciona 100% offline, sem conta, sem assinatura.

> Status: **MVP funcional (v0.1)**. Windows é a plataforma prioritária; o código
> já é portável para Linux e macOS (veja [Plataformas](#plataformas)).

![Tela principal](docs/screenshot.png)

## Funcionalidades

**Biblioteca**
- Importar arquivos (seleção múltipla), pastas inteiras (recursivo) ou **arrastar e soltar** na janela.
- Formatos: **MP3, WAV, OGG (Vorbis), FLAC, M4A/MP4 (AAC)**.
- Os arquivos **ficam onde estão**: o RustPad guarda só o caminho.
- Duração e formato detectados na importação; arquivos inválidos são recusados com mensagem clara.
- Renomear, remover (sem apagar o arquivo do disco), pesquisar (ignora maiúsculas e acentos).
- Arquivos movidos/apagados aparecem como **indisponíveis** (⚠) e podem ser **localizados novamente**.
  A verificação roda em segundo plano a cada 15 s e sempre que uma reprodução falha.

**Soundpad**
- Grade responsiva de botões com nome, cor personalizável, duração, atalho e indicador de reprodução
  (contorno pulsante + barra de progresso).
- Clique toca; clique de novo para — ou reinicia, ou sobrepõe, configurável **por som**.
- Vários sons simultâneos, botão **Parar tudo**, modo exclusivo (tocar um som interrompe os outros),
  com opção de **proteger** sons específicos contra interrupção.
- Arraste botões para **reordenar** ou solte-os sobre uma categoria na barra lateral para **mover**.

**Áudio**
- Volume por som e volume geral (suavizados, sem estalos).
- Fade-in e fade-out configuráveis.
- Escolha do dispositivo de saída; volta automaticamente para o padrão se o dispositivo sumir.
- Modo de baixa latência (~20 ms de buffer) com fallback automático.

**Atalhos globais**
- Funcionam com a janela minimizada ou em segundo plano.
- Gravação de atalho por teclado, validação de conflitos (entre sons, com "Parar tudo" e com
  atalhos reservados do sistema) e aviso quando outro programa já usa a combinação.

**Persistência**
- Tudo é salvo automaticamente: sons, caminhos, categorias, ordem, cores, atalhos, volumes,
  configurações de áudio, preferências da interface, última tela e tamanho da janela.
- Gravação atômica com backup; arquivo corrompido é preservado e o usuário é avisado.

## Instalação e compilação

Pré-requisitos: [Rust](https://rustup.rs) **1.95+** (edição 2024).

Clone este repositório e, dentro da pasta:

```powershell
cargo run --release
```

O executável fica em `target/release/rustpad.exe` (≈ 9 MB, sem dependências externas;
no Windows não abre console em builds release).

**Linux** — instale os cabeçalhos de ALSA e X11/Wayland antes:

```bash
sudo apt install libasound2-dev libx11-dev libxkbcommon-dev libgtk-3-dev libxdo-dev
```

### Onde ficam os dados

| Sistema | Arquivo |
|---|---|
| Windows | `%APPDATA%\RustPad\RustPad\config\state.json` |
| Linux   | `~/.config/rustpad/state.json` |
| macOS   | `~/Library/Application Support/io.github.RustPad/state.json` |

Defina `RUSTPAD_CONFIG=C:\caminho\state.json` para usar outro arquivo (modo portátil).
O caminho exato aparece em **Configurações → Dados**.

## Uso rápido

1. Clique em **Adicionar sons** (ou arraste arquivos/pastas para a janela).
2. Clique num botão para tocar. Botão direito → **Editar…** para nome, cor, volume, atalho,
   categoria e comportamento.
3. Crie categorias com **+** na barra lateral; arraste sons até elas.
4. Em **Configurações** escolha o dispositivo de saída, fades, modo exclusivo e o atalho de
   **Parar todos os sons**.

## Plataformas

| | Windows | Linux | macOS |
|---|---|---|---|
| Reprodução | ✅ testado (WASAPI) | ✅ via ALSA/PipeWire (não testado) | ✅ via CoreAudio (não testado) |
| Atalhos globais | ✅ (RegisterHotKey) | X11 apenas (Wayland não permite atalhos globais) | requer permissão de Acessibilidade |

## Limitações conhecidas

- **Atalhos globais no Windows** usam `RegisterHotKey`: enquanto o RustPad estiver aberto, a
  combinação fica reservada para ele e outros programas deixam de recebê-la. Se outro programa já
  registrou a mesma combinação, o sistema recusa e o RustPad mostra o aviso (badge vermelho).
  Teclas comuns exigem Ctrl/Alt/Shift para não bloquear a digitação; F1–F24 e o teclado numérico
  podem ser usados sozinhos.
- **Saída para microfone virtual** (tocar sons em chamadas) ainda não existe. Contorno atual:
  escolher como saída um cabo de áudio virtual (ex.: VB-CABLE) e usá-lo como microfone no
  Discord/jogo. Veja o roadmap.
- Uma única instância por vez é recomendada (duas instâncias disputam atalhos e o arquivo de dados).
- Arquivos com DRM, ALAC e Opus não são suportados pelo decodificador atual.

## Roadmap

A arquitetura já foi pensada para: perfis múltiplos, importar/exportar coleções, waveform,
recorte simples, pitch/velocidade, loop, modo compacto, integração com Discord e saída para
dispositivos virtuais. Detalhes em [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#extensões-futuras).

## Documentação

- [Arquitetura](docs/ARCHITECTURE.md)
- [Como contribuir](CONTRIBUTING.md)

## Dependências e licenças

| Crate | Uso | Licença |
|---|---|---|
| [egui](https://github.com/emilk/egui) / [eframe](https://github.com/emilk/egui) 0.38 | Interface (backend glow/OpenGL) | MIT OR Apache-2.0 |
| [egui-phosphor](https://github.com/amPerl/egui-phosphor) 0.15 | Ícones (fonte Phosphor, MIT) | MIT OR Apache-2.0 |
| [rodio](https://github.com/RustAudio/rodio) 0.23 (+ [cpal](https://github.com/RustAudio/cpal) 0.18) | Saída de áudio e mixagem | MIT OR Apache-2.0 |
| [symphonia](https://github.com/pdeljanov/Symphonia) 0.5 | Decodificação / leitura de metadados | **MPL-2.0** |
| [rfd](https://github.com/PolyMeilex/rfd) 0.18 | Diálogos nativos de arquivo | MIT |
| [global-hotkey](https://github.com/tauri-apps/global-hotkey) 0.11 | Atalhos globais | Apache-2.0 OR MIT |
| [serde](https://serde.rs) / serde_json | Persistência | MIT OR Apache-2.0 |
| [directories](https://github.com/dirs-dev/directories-rs) 6 | Pastas de configuração | MIT OR Apache-2.0 |
| uuid, thiserror, log, env_logger | Utilitários | MIT OR Apache-2.0 |

O Symphonia é MPL-2.0 (copyleft *por arquivo*): ele pode ser usado em um projeto MIT sem
alterar a licença do RustPad; alterações nos arquivos do próprio Symphonia precisariam ser
publicadas sob MPL-2.0. A fonte padrão do egui usa a Ubuntu Font Licence / OFL.
Para auditar todas as dependências transitivas: `cargo install cargo-about` ou `cargo deny check licenses`.

## Licença

[MIT](LICENSE) © João Pires e contribuidores.
