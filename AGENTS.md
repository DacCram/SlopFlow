# AGENTS.md — SlopFlow

Provider-agnostic guide for any coding agent or orchestrator (Claude Code, Google Antigravity,
others). Claude-only conventions live in `CLAUDE.md`; nothing here depends on them.

**SlopFlow** is a local-first Windows 11 dictation app (personal Wispr Flow replacement),
specialised for quiet/mumbled speech over **AirPods Pro (Bluetooth HFP)** with
**Hold-Caps-Lock push-to-talk** and a local self-improvement loop. It is a fork of
[cjpais/Handy](https://github.com/cjpais/Handy) v0.10.3 (Tauri 2 + Rust + React, ASR via the
`transcribe-cpp` crate). Target machine: Windows 11 x64, Ryzen 7 5700X, 32 GB RAM, RTX 4060 8 GB,
AirPods Pro (primary mic), Plantronics Blackwire 3220 USB (secondary).

Read before working: `docs/PROGRESS.md` (state + next work packages), `docs/DECISIONS.md`,
`docs/BENCHMARKS.md`, `docs/HANDY_AUDIT.md` (exact upstream seams with line numbers).

## Remotes & branches

- `origin` = https://github.com/DacCram/SlopFlow, `upstream` = https://github.com/cjpais/Handy.git
- Integration branch: `main` (keep it green). Work packages land as one reviewed vertical slice at a time.
- Upstream sync: `git fetch upstream && git merge upstream/main` — keep SlopFlow edits to Handy
  files as one-line calls into `src-tauri/src/slopflow/` so merges stay trivial.

## Repository layout (SlopFlow additions)

```
Cargo.toml                    # workspace: crates/* only; src-tauri is EXCLUDED (own Cargo.lock, upstream-merge friendly)
crates/slopflow-core/         # pure Rust, no OS/Tauri/GPU deps; all SlopFlow logic + unit tests
  src/contracts.rs            # FROZEN shared types (v1) — mirrored in src/slopflow/types.ts (to be created)
  src/settings.rs             # FROZEN SlopFlowSettings (slopflow.json)
  src/paths.rs                # FROZEN directory layout
  src/{ptt,audio,session,modes,cleanup,paste,profiles,learning,text,eval}.rs  # module boundaries
crates/slopflow-win/          # Windows platform layer (#[cfg(windows)]; empty elsewhere)
src-tauri/src/slopflow/       # thin Tauri glue (wired: hotkey, audio, pipeline, paste_guard, learn, modes, llm, training)
src/slopflow/                 # SlopFlow React views (settings, diagnostics, history & learning, profiles) + types.ts
trainer/                      # isolated Python QLoRA runner (P3-B); never needed at dictation runtime
scripts/bench/                # reproducible ASR (asr/) + cleanup-LLM (llm/) benchmarks; scripts/package-portable.ps1
docs/                         # DECISIONS, BENCHMARKS, PROGRESS, HANDY_AUDIT
```

## Build & test commands (Windows 11, native MSVC — the only supported build host)

```powershell
bun install
bun run tauri dev                      # dev app (debug build regenerates src/bindings.ts)
bun run tauri build                    # NSIS installer (Vulkan backend on x64, per upstream Cargo.toml)
cargo test  --workspace                # slopflow-core + slopflow-win (fast, no GPU)
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cd src-tauri; cargo test; cargo clippy --all-targets   # full app (compiles transcribe.cpp/ggml; slow first time)
bun run lint; bun run format:check; bun run check:translations
```

Prerequisites: VS 2022 Build Tools (Desktop C++ workload), Rust stable (MSVC host), Bun, CMake,
Vulkan SDK (`$env:VULKAN_SDK`), optional CUDA 12.x (`nvcc`) for the CUDA benchmark build. Dev model:
`src-tauri/resources/models/silero-vad-v6.2-F32.gguf` (see "Model Setup" in the Handy section below).

**Do not** cross-compile Windows from Linux (MinGW/SPIR-V/Vulkan on a Linux VM was tried and
aborted — see `docs/PROGRESS.md` "Failed approaches"). `crates/slopflow-core` tests are portable and
may run anywhere.

## Frozen contracts

- `crates/slopflow-core/src/contracts.rs` (CONTRACT_VERSION = 1), `settings.rs`, `paths.rs`.
- JSON wire format: camelCase fields; data-carrying enums are `{"kind": "<camelCaseVariant>", ...}`.
- Never rename/remove/re-mean a field or variant without lead approval + `CONTRACT_VERSION` bump.
  Adding an optional `#[serde(default)]` field is allowed; mirror it in `src/slopflow/types.ts`
  and extend `settings::tests::contract_json_shapes_are_stable`.
- State machines take time as input (`Millis`) and never read clocks or call OS APIs.

### Directory layout (Windows)

- `%APPDATA%\SlopFlow` — `settings_store.json` (Handy settings), `slopflow.json` (SlopFlow settings).
- `%LOCALAPPDATA%\SlopFlow` — models, `history.db`, recordings, logs, `slopflow.db` (learning),
  `clips\`, `llm\` (llama-server), `trainer\` (venv).
- Portable mode: everything under `Data\` next to the exe (marker file `portable` containing
  `SlopFlow Portable Mode`). Implemented in `src-tauri/src/portable.rs`.

### SlopFlow module map (owner work package → planned public API)

| Module                         | WP          | Public API (planned, frozen names)                                                                                                                                                                                                        |
| ------------------------------ | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `core::ptt`                    | P1-A        | `PttMachine::new(PttConfig)`, `on_input(PttInput) -> (HookVerdict, Vec<PttAction>)`, `is_active()`                                                                                                                                        |
| `core::text`                   | P1-A        | `words`, `normalize_for_compare`, `phonetic_key`, `phonetic_similarity`                                                                                                                                                                   |
| `win::keyboard`                | P1-A        | `KeyboardHook::install(PttConfig, Box<dyn Fn(PttInput) -> HookVerdict + Send + Sync>)`, `inject_caps_toggle()`, `is_key_physically_down(vk)`; drop = uninstall                                                                            |
| `core::audio`                  | P1-B        | `conditioning::Chain::new(ConditioningConfig).process(&mut [f32]) -> AudioStats`, `preroll::Ring`, `meter`, `vad_gate::gate(&[f32 probs], VadParams) -> Option<Span>`, `hfp_sim`                                                          |
| `core::session`                | P1-B        | `MicSession::on_event(SessionEvent) -> Vec<SessionCommand>` (Smart Session Hold / Instant Release)                                                                                                                                        |
| `win::audio_endpoints`         | P1-B        | `list_capture() -> Vec<EndpointIdentity>`, `find(&EndpointIdentity)`, `EndpointWatcher`                                                                                                                                                   |
| `core::modes`                  | P1-C        | `resolve(&ModeInputs) -> (ModePlan, Vec<ModeWarning>)`, `GamingDetector` (hysteresis)                                                                                                                                                     |
| `core::cleanup`                | P1-C        | `deterministic::clean`, `prompt::build`, `validator::validate(raw, candidate) -> Vec<ValidationFailure>`, `engine::run(&CleanupRequest, Option<&dyn LlmBackend>) -> CleanupOutcome`, `llm_server` (loopback llama-server, feature `http`) |
| `win::gpu`                     | P1-C        | `best_probe() -> Box<dyn VramProbe>` (NVML runtime-loaded, DXGI fallback)                                                                                                                                                                 |
| `core::paste`                  | P1-D        | `decide(&DictationContext, &ForegroundInfo, PasteMethod, &str) -> PasteDecision`, `default_method(process, category)`                                                                                                                     |
| `win::{focus,clipboard,input}` | P1-D        | `foreground_info()`, `snapshot()/restore()`, `set_text_transient()` (+ history/cloud exclusion formats), `send_paste_chord(PasteMethod)`, `type_unicode`                                                                                  |
| `win::uia`                     | P1-D / P2-A | `set_focused_value`; `capture_context(budget_ms) -> DictationContext`, `read_focused_text(max)`                                                                                                                                           |
| `core::profiles`               | P2-C        | `builtin_profiles()`, `match_profile(&[AppProfile], &ForegroundInfo)`, `categorize`                                                                                                                                                       |
| `core::learning`               | P2-B        | `diff`, `classifier`, `store::LearningStore` (SQLite `slopflow.db`), `retrieval::{few_shots, glossary}`                                                                                                                                   |
| `core::eval`                   | P3-A/B      | `wer`, `compute(&[EvalSample]) -> EvalMetrics`, `gate(active, candidate, &GateConfig) -> GateDecision`, `split_holdout`, `samples_from_records`                                                                                           |
| `core::cleanup::catalog`       | lead        | `catalog::{model(id), MODELS, Runtime::{Cuda,Vulkan}.assets(), server_args(), spec_args(), LLAMA_CPP_TAG}` (pinned URLs + SHA-256)                                                                                                        |
| `core::training`               | P3-B        | `Registry::{load, save, add, promote, rollback, active}`, `TrainCommandBuilder` (argv for the Python trainer)                                                                                                                             |
| `win::process`                 | lead        | `kill_on_exit(pid)` (kill-on-close job object for helper processes)                                                                                                                                                                       |

### IPC (Tauri commands / events) — frozen names

Commands: `slopflow_get_settings`, `slopflow_set_settings`, `slopflow_get_diagnostics`,
`slopflow_list_mics`, `slopflow_set_mic_profile`, `slopflow_set_quality_mode`,
`slopflow_record_test`, `slopflow_learning_*` (P2), `slopflow_train_*` (P3).
Events: `slopflow://overlay-state` (`OverlayState`), `slopflow://level` (`LevelMeter`),
`slopflow://mode-changed` (`ModePlan`), `slopflow://withheld` (`{text, reason}`).

Implemented today (`src-tauri/src/slopflow/commands.rs`; TS wrappers in `src/slopflow/api.ts`):
`slopflow_get_settings`, `slopflow_set_settings` (re-plans the mode), `slopflow_get_diagnostics`,
`slopflow_list_mics`, `slopflow_set_mic_profile`, `slopflow_set_quality_mode` (→ `ModePlan`),
`slopflow_llm_status`, `slopflow_llm_download({modelId?})` (progress on `slopflow://llm-download`),
`slopflow_builtin_profiles`, `slopflow_learning_{list_dictations,verify,list_confusions,
approve_confusion,delete_confusion,purge,export}`, `slopflow_train_{status,promote,rollback}`.
Not yet implemented: `slopflow_record_test`, the `slopflow://level` and `slopflow://overlay-state`
events.

## Coding conventions

- Rust 2021, `cargo fmt`, clippy clean with `-D warnings` for `crates/*`.
- Logic goes in `slopflow-core` with unit tests; OS calls only in `slopflow-win`; Tauri only in
  `src-tauri/src/slopflow/`. Handy files get at most one-line hooks into `slopflow::*`.
- Privacy invariants: zero telemetry; inference only in-process or on `127.0.0.1`; nothing from
  password fields / private windows / excluded apps is stored or learned (`DictationContext::is_sensitive`).
- Every dictation path must fail safe: on any SlopFlow error, fall back to Handy's behaviour
  (raw/deterministic text, plain paste), never lose the transcript, never leave the mic open.
- Frontend: React + TS + Tailwind; all user-facing strings through i18next (`bun run check:translations`).

## Work-package protocol (any orchestrator)

1. Each work package (see `docs/PROGRESS.md`) lists: owned files, contracts consumed, forbidden
   files, acceptance tests. Workers touch only owned files; use one git worktree/branch per package.
2. Workers never edit frozen contracts or merge to `main`; they report contract friction instead.
3. The lead reviews each diff, merges one slice at a time, re-runs the build + tests above, and
   updates `docs/PROGRESS.md` (checklist, next packages, env notes, blockers, failed approaches).
4. Leave `main` green and remove merged worktrees at phase boundaries.

---

# Upstream Handy reference (unchanged guidance from Handy v0.10.3)

## Development Commands

**Prerequisites:**

- [Rust](https://rustup.rs/) (latest stable)
- [Bun](https://bun.sh/) package manager

**Core Development:**

```bash
# Install dependencies
bun install

# Run in development mode
bun run tauri dev
# If cmake error on macOS:
CMAKE_POLICY_VERSION_MINIMUM=3.5 bun run tauri dev

# Build for production
bun run tauri build

# Frontend only development
bun run dev        # Start Vite dev server
bun run build      # Build frontend (TypeScript + Vite)
bun run preview    # Preview built frontend
```

**Linting and Formatting (run before committing):**

```bash
bun run lint              # ESLint for frontend
bun run lint:fix          # ESLint with auto-fix
bun run format            # Prettier + cargo fmt
bun run format:check      # Check formatting without changes
bun run format:frontend   # Prettier only
bun run format:backend    # cargo fmt only
```

**Model Setup (Required for Development):**

```bash
mkdir -p src-tauri/resources/models
curl -L -o src-tauri/resources/models/silero-vad-v6.2-F32.gguf https://huggingface.co/handy-computer/silero-vad-v6.2-gguf/resolve/main/silero-vad-v6.2-F32.gguf
```

For detailed platform-specific build setup, see [BUILD.md](BUILD.md).

## Architecture Overview

Handy is a cross-platform desktop speech-to-text application built with Tauri 2.x (Rust backend + React/TypeScript frontend).

### Backend Structure (src-tauri/src/)

- `lib.rs` - Main entry point, Tauri setup, manager initialization
- `managers/` - Core business logic:
  - `audio.rs` - Audio recording and device management
  - `model.rs` - Model downloading and management
  - `transcription.rs` - Speech-to-text processing pipeline
  - `history.rs` - Transcription history storage
- `audio_toolkit/` - Low-level audio processing:
  - `audio/` - Recording sink (VAD, levels, live streaming feed), output devices, WAV I/O
  - `vad/` - Voice Activity Detection (Silero VAD)
- `commands/` - Tauri command handlers for frontend communication
- `cli.rs` - CLI argument definitions (clap derive)
- `shortcut.rs` - Global keyboard shortcut handling
- `settings.rs` - Application settings management
- `notices.rs` - Reports background errors to the user (see [Error notices](#error-notices))
- `overlay.rs` - Recording overlay window (platform-specific)
- `signal_handle.rs` - `send_transcription_input()` reusable function
- `utils.rs` - Platform detection helpers

### Frontend Structure (src/)

- `App.tsx` - Main component with onboarding flow
- `components/` - React UI components:
  - `settings/` - Settings UI
  - `model-selector/` - Model management interface
  - `onboarding/` - First-run experience
  - `overlay/` - Recording overlay UI
  - `update-checker/` - App update notifications
  - `shared/`, `ui/`, `icons/`, `footer/` - Shared components
- `hooks/useSettings.ts` - Settings state management hook
- `stores/settingsStore.ts` - Zustand store for settings
- `bindings.ts` - Auto-generated Tauri type bindings (via tauri-specta)
- `overlay/` - Recording overlay window entry point
- `lib/notices.ts` - Maps each notice code to its text
- `stores/noticeStore.ts` - The one place notices are handled: what's active and what's on screen
- `components/notices/NoticePanel.tsx` - The one place notices are drawn, as a toast or the full list
- `lib/types.ts` - Shared TypeScript type definitions

### Key Architecture Patterns

**Manager Pattern:** Core functionality organized into managers (Audio, Model, Transcription) initialized at startup and managed via Tauri state.

**Command-Event Architecture:** Frontend → Backend via Tauri commands; Backend → Frontend via events.

**Pipeline Processing:** Audio → VAD → Whisper/Parakeet → Text output → Clipboard/Paste

**State Flow:** Zustand → Tauri Command → Rust State → Persistence (tauri-plugin-store)

### Technology Stack

**Core Libraries:**

- `transcribe-cpp` - Local speech recognition (Whisper, Parakeet, Moonshine, SenseVoice, etc.; GGML/GGUF) with GPU acceleration
- `handy-recorder` - Microphone capture: device selection, resampling to 16 kHz, failure detection
- `transcribe-cpp` (Silero VAD v6, CPU-only, in-process) / `earshot` - Voice Activity Detection
- `rdev` - Global keyboard shortcuts
- `rodio` - Audio playback for feedback sounds

### Application Flow

1. **Initialization:** App starts minimized to tray, loads settings, initializes managers
2. **Model Setup:** First-run downloads preferred Whisper model (Small/Medium/Turbo/Large)
3. **Recording:** Global shortcut triggers audio recording with VAD filtering
4. **Processing:** Audio sent to Whisper model for transcription
5. **Output:** Text pasted to active application via system clipboard

### Settings System

Settings are stored using Tauri's store plugin with reactive updates:

- Keyboard shortcuts (configurable, supports push-to-talk)
- Audio devices (microphone/output selection)
- Model preferences (Small/Medium/Turbo/Large Whisper variants)
- Audio feedback and translation options

### Single Instance Architecture

The app enforces single instance behavior — launching when already running brings the settings window to front rather than creating a new process. Remote control flags (`--toggle-transcription`, etc.) work by launching a second instance that sends args to the running instance via `tauri_plugin_single_instance`, then exits. If Handy isn't running, the toggle flags start it and begin recording; `--cancel` does nothing.

## Error notices

`notices::raise` is the one way to report a failure that happens while the user isn't looking at the settings window. Don't add a new event, toast or overlay state for one. A new error should take a few lines and need no new UI.

**Adding a new error:**

1. Add a `NoticeCode` in `src-tauri/src/notices.rs`, with its level in `NoticeCode::level` and its title in `NoticeCode::tray_title`. **Error** means nothing came out, or Handy can't do its job. **Warning** means the user got a result, but not the one they set up.
2. Add the title as `errors.<name>Title` in `src/i18n/locales/en/translation.json`, in Title Case and using the app's terms, then add the key to the other locales (`bun run check:translations` fails otherwise). The `Title` suffix is what makes `build.rs` give the tray `strings.<name>_title`. A dictation title has to fit the overlay pill, at most 215px of 12px text.
3. Map the code to its title and optional explanation in `NOTICE_DISPLAY` in `src/lib/notices.ts`. TypeScript won't compile until you do.
4. Call `notices::raise` where the failure happens, and regenerate `bindings.ts` by running the app in debug:

```rust
notices::raise(
    app,
    Notice::new(NoticeCode::PasteFailed, NoticeSource::Dictation),
);
```

**Rules:**

- Rust sends codes, never display strings. Use `with_detail` for what only Rust knows, such as a model name or a raw error.
- Handy keeps one notice per `NoticeSource`, and a newer one replaces it. A notice ends when its source next succeeds or when the user dismisses it in the footer. When a source next succeeds, call `notices::clear` before raising anything about that session, or the clear wipes the session's own notice.
- A message from the frontend goes through `notify` in `stores/noticeStore.ts`, the app's only toast. Without a `key` it's a click's result and ends with its pop-up, such as a failed copy. With one it stays in the footer until dismissed or cleared, such as a file Handy can't read. It's text the frontend already translated, so it needs no `NoticeCode`, and it doesn't show in the tray.
- A dictation notice replaces the overlay, so call `raise` instead of hiding the overlay. If a newer session owns the overlay by then, call `raise_without_overlay`.
- A raised notice pops up in the window as a toast. Its X dismisses the notice; otherwise the toast times out and the notice stays in the tray and footer, where the user can bring it back up. During onboarding it pops up below the top bar, and the footer lists it once onboarding ends. Only dictation notices show on the overlay.

## Internationalization (i18n)

All user-facing strings must use i18next translations. ESLint enforces this (no hardcoded strings in JSX).

**Adding new text:**

1. Add key to `src/i18n/locales/en/translation.json`
2. Use in component: `const { t } = useTranslation(); t('key.path')`

**File structure:**

```
src/i18n/
├── index.ts           # i18n setup
├── languages.ts       # Language metadata
└── locales/
    ├── en/translation.json  # English (source)
    ├── de/, es/, fr/, ja/, ru/, zh/, ...
    └── ...
```

For translation contribution guidelines, see [CONTRIBUTING_TRANSLATIONS.md](CONTRIBUTING_TRANSLATIONS.md).

## Code Style

**Rust:**

- Run `cargo fmt` and `cargo clippy` before committing
- Handle errors explicitly (avoid unwrap in production)
- Use descriptive names, add doc comments for public APIs

**TypeScript/React:**

- Strict TypeScript, avoid `any` types
- Functional components with hooks
- Tailwind CSS for styling
- Path aliases: `@/` → `./src/`

## CLI Parameters

Handy supports command-line parameters on all platforms for integration with scripts, window managers, and autostart configurations.

**Implementation:** `cli.rs` (definitions), `main.rs` (parsing), `lib.rs` (applying), `signal_handle.rs` (shared logic)

| Flag                     | Description                                                                             |
| ------------------------ | --------------------------------------------------------------------------------------- |
| `--toggle-transcription` | Toggle recording on/off; starts it if Handy isn't running                               |
| `--toggle-post-process`  | Toggle recording with post-processing on/off                                            |
| `--cancel`               | Cancel the current operation on a running instance                                      |
| `--start-hidden`         | Launch without showing the main window (honored even with `--no-tray`)                  |
| `--no-tray`              | Launch without system tray (closing the window quits; on macOS Handy stays in the Dock) |
| `--debug`                | Enable debug mode with verbose (Trace) logging                                          |

**Key design decisions:**

- CLI flags are runtime-only overrides — they do NOT modify persisted settings
- `--no-tray` and `--start-hidden` act like the tray and Start Hidden settings for one run; see [Window and tray behavior](#window-and-tray-behavior)
- Remote control flags work via `tauri_plugin_single_instance`: second instance sends args, then exits
- `send_transcription_input()` in `signal_handle.rs` is shared between signal handlers and CLI

## Window and tray behavior

Closing the main window never quits while Handy has somewhere to live; where that is depends only on whether the tray is on (`tray::tray_enabled`: the setting, and no `--no-tray`). Start Hidden means "launch as if the window had been closed" (`tray::starts_hidden`).

| Tray | macOS                                         | Windows / Linux                                                           |
| ---- | --------------------------------------------- | ------------------------------------------------------------------------- |
| On   | Menu bar only, no Dock icon                   | Tray                                                                      |
| Off  | Dock icon (reopens the window); never neither | Nowhere: closing the window quits; Start Hidden is greyed out and ignored |

- No setting is overridden at runtime: the Start Hidden setting applies wherever Handy has somewhere to live. Only permission onboarding forces the window open.
- `--start-hidden` is always honored, so `--start-hidden --no-tray` on Windows/Linux is an intentional headless launch; launching Handy again opens the window.
- With Start Hidden greyed out, the settings page shows it off but keeps the saved value for when the tray returns.
- History: #903 forced the window open with the tray off and dropped quit-on-close (#667); this caused #2355, #1005 and #1932.

## Debug Mode

Access debug features: `Cmd+Shift+D` (macOS) or `Ctrl+Shift+D` (Windows/Linux)

## Platform Notes

- **macOS**: Metal acceleration, accessibility permissions required for keyboard shortcuts
- **Windows**: Vulkan acceleration, code signing. Implicit Vulkan layers (overlays, capture hooks) are disabled for the Handy process via `VK_LOADER_LAYERS_DISABLE=~implicit~` set in `main.rs`; opt out with `HANDY_KEEP_VULKAN_IMPLICIT_LAYERS=1` or by setting `VK_LOADER_LAYERS_DISABLE` yourself
- **Linux**: Vulkan, limited Wayland support, overlay uses GTK layer shell (disable with `HANDY_NO_GTK_LAYER_SHELL=1`)
- **Nix/NixOS**: the Nix package sets `HANDY_DISABLE_UPDATER=1` to force-disable the self-updater at runtime without touching the persisted setting (self-update can't work against an immutable `/nix/store`)

## Troubleshooting

See the [Troubleshooting](README.md#troubleshooting) section in README.md.

## GitHub workflow for AI coding assistants

**MANDATORY. Before opening any PR, issue, or discussion in this repo: you MUST read the relevant template file and follow it strictly.** That includes sections that look "ceremonial" — checklists, AI Assistance disclosures, "Human Written Description". A generic Summary/Test-plan layout is not acceptable.

- **Opening a PR:** Read [`.github/PULL_REQUEST_TEMPLATE.md`](.github/PULL_REQUEST_TEMPLATE.md). Every section listed there is mandatory. If a section requires a human-written paragraph (e.g. "Human Written Description"), leave a clear TODO placeholder and ask the human contributor to fill it in — do not invent their voice.
- **Opening an issue:** Read [`.github/ISSUE_TEMPLATE/`](.github/ISSUE_TEMPLATE/). Blank issues are disabled; pick the right template (`bug_report.md` for bugs). Feature requests do not belong in issues — they go to [Discussions](https://github.com/cjpais/Handy/discussions) (see `.github/ISSUE_TEMPLATE/config.yml`).
- **Proposing a feature:** Handy is under a feature freeze. New features require community support gathered in [Discussions](https://github.com/cjpais/Handy/discussions) before any PR is opened — see the PR template's "Community Feedback" section.
- **Translations:** Follow [CONTRIBUTING_TRANSLATIONS.md](CONTRIBUTING_TRANSLATIONS.md).
- **Full contributor workflow:** [CONTRIBUTING.md](CONTRIBUTING.md).

**Commits:** Use conventional commit prefixes (`feat:`, `fix:`, `docs:`, `refactor:`, `chore:`). Focus the message on _why_, not _what_.
