# Arquitetura do RustPad

## Visão geral

```
            ┌──────────────── thread principal (winit / egui) ─────────────────┐
            │  ui/*  ──Action──>  app::RustPadApp  ──commit()──> Saver (thread) │──> state.json
            │    ▲ lê estado          │    │   │                                │
            │    │                    │    │   └─ hotkeys::HotkeyService ◄─ WM_HOTKEY (SO)
            └────┼────────────────────┼────┼──────────────────│───────────────┘
                 │ Shared (voices,    │    │ Job               │ trigger direto
                 │ status, devices)   │    ▼                   ▼
                 │              library::worker (thread)   audio::AudioEngine
                 │              scan / probe / validate        │ Command (mpsc)
                 │                                             ▼
                 └───────────────────────────────── thread "rustpad-audio"
                                                    (dono do stream cpal, vozes)
                                                              │ mixer.add()
                                                              ▼
                                                    callback de áudio (tempo real)
                                                    ControlledSource → rodio Mixer
```

Regras gerais:

- **A thread da UI nunca bloqueia.** Diálogos de arquivo, leitura de pastas, probe de
  metadados, checagem de arquivos e gravação em disco rodam em threads próprias e devolvem
  resultados por canais (`mpsc`), drenados a cada frame.
- **O motor de áudio é independente da UI.** Ele não conhece egui; recebe `Command`s e publica
  estado somente-leitura (`Shared`). Os atalhos globais falam com o motor diretamente, então
  funcionam mesmo sem a UI redesenhar (janela minimizada).
- **Estado mutável tem um único dono.** A UI produz `Action`s; só `RustPadApp::apply` altera a
  biblioteca/configurações e chama `commit()`, que persiste e propaga (regras de reprodução,
  volume geral, tabela de atalhos).

## Módulos

| Módulo | Responsabilidade |
|---|---|
| `model` | Entidades puras e serializáveis: `Sound`, `Category`, `AudioMeta`, `RetriggerMode`, `PlayRequest`. |
| `library` | Operações da biblioteca (importar, renomear, remover, reordenar, categorias, pesquisa sem acento). 100% lógica pura, testada. |
| `library::import` | Extensões suportadas, varredura recursiva de pastas, verificação de disponibilidade. |
| `library::worker` | Thread de trabalho: importação + probe, relocalização, validação periódica, diálogos `rfd`. |
| `decode` | Probe com `symphonia`: valida o arquivo e extrai duração/codec sem decodificar amostras. |
| `audio` | `AudioEngine` (handle clonável) e thread do motor. |
| `audio::voice` | `ControlledSource`: volume suavizado, fade-in/out, parada no limite de frame; controles por atomics (lock-free). |
| `audio::plan` | Regras puras de disparo: alternar / reiniciar / sobrepor, modo exclusivo, sons protegidos. |
| `audio::cache` | Cache LRU dos **bytes codificados** dos arquivos (96 MB, arquivos ≤ 16 MB). |
| `audio::device` | Enumeração e abertura de dispositivos (`cpal`), tentativa de baixa latência com fallback. |
| `hotkeys` | Registro no SO (`global-hotkey`), sincronização incremental, despacho direto ao motor. |
| `hotkeys::keymap` | Formato canônico dos atalhos, validação (modificador obrigatório, reservados), conversão a partir de teclas do egui. |
| `persistence` | `state.json` com escrita atômica, backup, recuperação de arquivo corrompido e `Saver` com debounce. |
| `config` | `Settings` / `UiPrefs` (com `#[serde(default)]` para compatibilidade futura). |
| `app` | Controlador: dono do estado e dos serviços; aplica `Action`s. |
| `ui` | Telas egui: barra lateral, grade, biblioteca, configurações, barra inferior, diálogos, toasts, tema. |

## Áudio em detalhe

**Por que rodio + cpal + symphonia?** O rodio fornece mixer, conversão de taxa/canais e
decodificadores sobre o symphonia (Rust puro, sem DLLs de FFmpeg). Como o rodio 0.23 usa
`symphonia 0.5`, o RustPad depende da **mesma** versão para o probe, evitando duas cópias.

**Caminho de um disparo** (`trigger`):

1. A UI ou o atalho envia `Command::Trigger(PlayRequest)`.
2. O motor descarta vozes já terminadas e consulta `plan::plan_trigger` (quais vozes parar,
   se deve iniciar uma nova).
3. `fs::metadata` confirma que o arquivo existe (senão → `PlaybackError::Missing`, a UI marca o
   som como indisponível).
4. Os bytes vêm do cache (ou são lidos e guardados); arquivos grandes são lidos em streaming.
5. `Decoder` (rodio) → `ControlledSource` → `mixer.add()`. A decodificação acontece de forma
   incremental dentro do callback de áudio.

**Latência.** O cache remove I/O de disco do disparo; um *preloader* aquece o cache na
inicialização. O buffer do dispositivo é pedido com ~20 ms (o padrão do rodio é ~50 ms); se o
driver recusar, usa-se a configuração segura.

**Sem cliques.** Mudanças de volume passam por um filtro de um polo (~8 ms). Parar sempre faz
um fade (mínimo 5 ms) e termina exatamente num limite de frame — terminar no meio de um frame
inverteria os canais de todas as amostras seguintes no mixer.

**Dispositivo perdido.** O callback de erro do cpal só seta um `AtomicBool`; a thread do motor
fecha a saída e tenta reabrir (preferido → padrão do sistema) a cada 2 s.

## Atalhos globais

- `GlobalHotKeyManager` é criado na thread principal: no Windows o `WM_HOTKEY` chega à fila de
  mensagens dessa thread, bombeada pelo winit.
- O handler consulta uma `DispatchTable` (`RwLock`) com `id → ação` e `som → PlayRequest`,
  atualizada pelo app a cada `commit()`, e chama o motor diretamente.
- `sync()` só registra/desregistra o que mudou; falhas (combinação já usada por outro programa)
  são guardadas por ação e exibidas na UI.
- Durante a gravação de um novo atalho o despacho é suspenso.

## Persistência

`state.json` contém `{ schema_version, library, settings }`. Todos os campos novos usam
`#[serde(default)]` e campos desconhecidos são ignorados, então versões antigas e novas
convivem. Para mudanças incompatíveis, aumente `SCHEMA_VERSION` e adicione a migração em
`Store::load`.

## Testes

```powershell
cargo test                       # 37 testes unitários (sem dispositivo de áudio)
cargo test -- --include-ignored  # + teste de integração tocando num dispositivo real
```

Cobertos: operações da biblioteca, pesquisa, reordenação, varredura de pastas, probe de WAV,
cache LRU, regras de disparo, fades/volume/parada no `ControlledSource`, formato e validação
de atalhos, persistência (ida e volta, backup, arquivo corrompido, debounce), e o motor real
(tocar, alternar, terminar, arquivo ausente).

Captura de tela para documentação:

```powershell
$env:EFRAME_SCREENSHOT_TO="shot.png"; cargo run --features screenshot
```

## Extensões futuras

| Recurso | Onde encaixa |
|---|---|
| Perfis múltiplos | `PersistedState` → `profiles: Vec<Profile { library, settings }>` + `active_profile`; o resto do app já opera sobre um `Library`/`Settings`. |
| Importar/exportar/compartilhar coleções | Serializar `Library` (+ opcionalmente os arquivos num `.zip`) usando os mesmos tipos `serde`. |
| Loop | Novo campo `Sound::looped` → `Decoder::builder().build_looped()` no motor. |
| Pitch / velocidade | `Source::speed()` do rodio dentro de `start_voice`, parâmetro no `PlayRequest`. |
| Waveform / recorte | Novo job no `library::worker` decodificando com symphonia para picos; recorte via `skip_duration`/`take_duration` com `start_ms`/`end_ms` no `Sound`. |
| Modo compacto | Nova `SavedView` e uma grade reduzida em `ui/pad.rs`. |
| Saída para microfone virtual | `AudioEngine` com **duas** saídas (`OpenedOutput` × 2) e cada voz adicionada aos dois mixers; o segundo dispositivo seria um cabo virtual (VB-CABLE, BlackHole, PipeWire null-sink). |
| Integração com Discord | Módulo separado consumindo `Action`s/eventos; nenhuma mudança no motor. |
