# SlopFlow: Progress & Handoff

Last updated: 2026-12-18 (Claude Code lead, local Windows 11 target PC).
Any orchestrator (Claude Code, Antigravity) can resume from "Next actions" below.

## Branches

| Branch                                     | Where                     | State                                                                                                         |
| ------------------------------------------ | ------------------------- | ------------------------------------------------------------------------------------------------------------- |
| `main` (origin)                            | GitHub                    | Phases 0–3 (fast-forwarded from `slopflow/phase-1` after the final audit). On-device checks below still open. |
| `claude/laughing-rubin-ft8sf5` (Phase 0)   | `C:\dev\SlopFlow`         | Phase 0 only (`ae1c5bd`); pushed. Superseded by `main`.                                                       |
| `slopflow/phase-1` (Phases 0–3 integrated) | `C:\dev\sf-p1` (worktree) | Same commit as `main`; pushed. Continue work here or on a new branch from `main`.                             |

All worker worktrees and `worktree-agent-*` branches were merged and removed.

## Status by phase

### Phase 0 — repo, contracts, benchmarks

- [x] Native MSVC baseline on the target PC: `bun install`, `cargo test --workspace`, `src-tauri` `cargo test`, `tauri dev` (Parakeet Unified on Vulkan RTX 4060), clean exit.
- [x] `bun run tauri build`: `slopflow.exe`, `SlopFlow_0.10.3_x64_en-US.msi`, `SlopFlow_0.10.3_x64-setup.exe`.
- [x] P0-CI (Windows workflow), P0-R (`mainBinaryName = slopflow`), P0-A ASR harness, P0-B cleanup-LLM bench (36 configs, 0 failures).
- [x] BENCHMARKS §5 measured; D-10 cleanup defaults locked: S1-mini (Balanced), Qwen3-4B-Instruct-2507 (Max Quality), llama.cpp `b13435` CUDA build, speculative decoding off.
- [x] Full ASR bench (`scripts\bench\asr\run.ps1`): BENCHMARKS §2–§3, D-10 ASR locked. Balanced = Parakeet Unified (Vulkan), Max Quality = Cohere 2.0 (Vulkan), Gaming = Parakeet Unified (CPU). Parakeet TDT v2/v3 dropped words on 20–25 s clips; Qwen3-ASR hallucinates on silence.
- [x] Phase 0 merged to `main` and pushed (merged with GitHub's unrelated initial commit, keeping our README).
- **Blocked:** CUDA ASR rows: no CUDA toolkit (`nvcc`). The app's ASR is Vulkan; only the cleanup LLM uses CUDA (prebuilt llama.cpp + cudart, no toolkit needed).

### Phase 1 — daily-driver dictation (integrated on `slopflow/phase-1`)

Lead glue in `src-tauri/src/slopflow/` (each Handy file has only one-line hooks):

| Module           | What it does                                                                                                                                                                                                                             | Hook in Handy                                                         |
| ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| `mod.rs`         | loads `slopflow.json`, publishes the audio preset, starts hotkey, modes and the LLM reaper, forces `reliable_paste` + `lazy_stream_close`                                                                                                | `lib.rs`: `mod slopflow;`, `init`, `start`, `wrap_invoke_handler`     |
| `hotkey.rs`      | Caps Lock `KeyboardHook` + `PttMachine` + auto-repeat watchdog + Win+L cancel → `TranscriptionCoordinator::send_input`                                                                                                                   | —                                                                     |
| `audio.rs`       | per-frame `StreamConditioner` in the capture sink; Silero threshold + hangover from the preset (VAD rebuilt on change); dead-air rejection; HFP ready cue waits for real PCM                                                             | `sink.rs` (field + 1 call), `managers/audio.rs` (2), `actions.rs` (2) |
| `audio_hold.rs`  | idle stream hold: AirPods Smart Session Hold (`idleGraceMs`), Instant Release (0), other mics 5 s                                                                                                                                        | `managers/audio.rs` `schedule_lazy_close`                             |
| `pipeline.rs`    | press-time context (UIA, budgeted thread) + LLM pre-warm, app profile, spoken commands/snippets ("scratch that", "undo that"), dictionary, cleanup engine with learned few-shots; falls back to Handy on any error                       | `actions.rs`: `begin_session`, `pipeline::process`                    |
| `paste_guard.rs` | withholds paste on focus change / password field / elevated target (`slopflow://withheld`), per-app paste method + trailing space, records the last paste for "scratch that", hands off to learning                                      | `actions.rs`: replaces `utils::paste`; `clipboard::paste` (1)         |
| `learn.rs`       | `slopflow.db` row after each paste (never for sensitive contexts), post-paste UIA edit observer → verified text + confusion pairs, retention                                                                                             | —                                                                     |
| `modes.rs`       | resolves the `ModePlan` (settings + NVML/DXGI VRAM + auto-Gaming poller), switches Handy's ASR model/accelerator to it (downloads the model first if needed), emits `slopflow://mode-changed` (D-18)                                     | — (calls `commands::models::switch_active_model`)                     |
| `llm.rs`         | supervised loopback `llama-server` for Polished cleanup: catalogue model per plan, pre-warm at press, 1.5 s wait then deterministic fallback, idle unload, kill-on-close job, `LLAMA_API_KEY` env; verified downloads of runtime + model | —                                                                     |
| `training.rs`    | adapter registry status, promote, one-click rollback; the active adapter's GGUF replaces its base model in `llm.rs`                                                                                                                      | —                                                                     |
| `commands.rs`    | see AGENTS.md "IPC" (implemented list)                                                                                                                                                                                                   | routed by prefix, outside tauri-specta (bindings.ts unchanged)        |

Fixed after the first smoke runs of the integrated release build (2026-12-18):

- The quality modes never switched the ASR model: `slopflow.json` names models by catalogue id, Handy's registry by `<repository>/<file>`; `modes::registry_model_id` maps them.
- Auto-Gaming fired on full-screen ordinary apps (the Claude desktop app): maximised windows no longer count as full-screen, and apps with a built-in profile or on the non-game list never enter Gaming.
- Entering Gaming unloads the GPU model at once instead of at the next dictation.
- Dictations into password fields, private windows and excluded apps are no longer kept in Handy's history (row and recording), not only kept out of learning (`pipeline::keep_out_of_history`).
- The runtime cleanup prompt is the benchmarked one (D-19); the validator no longer rejects resolved self-corrections, spoken numbers and spoken addresses (D-12, BENCHMARKS §5b). `cargo run --release -p slopflow-core --example cleanup_probe` re-measures the whole cleanup path against a real `llama-server`.

Still open in Phase 1:

- [x] Mic readiness on AirPods HFP: Handy's "recording ready" cue (overlay arming → ready, start chime) now waits for the first non-zero PCM, capped at 4 s (`audio::wait_for_live_mic`, one-line hook in `actions.rs`). Diagnostics report the measured start → live time (`mic.lastReadyMs`).
- [x] Per-app paste overrides: a profile's paste method replaces a clipboard-chord method (terminals: Ctrl+Shift+V / Shift+Insert) and a profile can add a trailing space (`paste_guard::with_profile_overrides`, one-line hook in `clipboard::paste`).
- [x] A mic-profile change rebuilds Handy's VAD (`audio::reload_vad`, retried until idle) so the new Silero threshold and hangover apply without a restart.
- [x] The paste guard's UIA password-field query runs with a 200 ms budget (`uia::focused_is_password_within`, one worker at a time); on timeout the press-time flag stands in.
- [ ] `slopflow://level` meter and `slopflow_record_test` for the settings page (Handy's overlay already shows live levels during dictation).
- [ ] Paste/Copy Last Transcript tray items; Direct (Unicode typing) fallback when a clipboard paste fails.
- [ ] Measure the conditioning benefit (on vs off) on the real AirPods corpus; it is on globally today.

### Phase 2 — context, dictionary, learning, profiles (integrated)

P2-A `core::context` + `core::dictionary` + `win::uia::capture_context`; P2-B `core::learning` (diff, classifier, observer, SQLite store, retrieval); P2-C `core::profiles` (11 built-ins), `core::spoken`, History & Learning + App profiles UI. All wired through `pipeline.rs`, `learn.rs` and the `slopflow_learning_*` commands.

### Phase 3 — eval, trainer, packaging (integrated, on-device steps open)

- [x] P3-A `core::eval` (WER/alignment, metrics, hold-out split, promotion gate, `examples/eval_report.rs`).
- [x] P3-B `trainer/` (Python QLoRA CLI: prepare/train/eval/export; 17 CPU tests) + `core::training` (adapter registry, rollback, argv builder). App glue: `training.rs` + rollback UI.
- [x] P3-C rebrand (all locales), SlopFlow wordmark, NSIS per-user + opt-in data removal, `scripts/package-portable.ps1`, README, NOTICE. About page links to this repo.
- [ ] First on-device training run (needs the venv in `%LOCALAPPDATA%\SlopFlow\trainer`, a CUDA torch, the HF safetensors base matching the cleanup GGUF, and 50+ verified dictations; see `trainer/README.md`). The app has no "Train now" button yet: training is a CLI run, then `Registry::add` via the eval gate.
- [x] Release build of `slopflow/phase-1` (`slopflow.exe`, MSI, NSIS) and 45 s smoke run of the release exe: hook installed, mode resolved, no crash, no stray `llama-server`.
- [x] Privacy audit of the integrated code: no telemetry; update checks (on since D-20) only fetch this repo's `latest.json`; network only for user-started, SHA-256-verified model/runtime downloads (generic `SlopFlow` user agent); `llama-server` bound to `127.0.0.1` with a per-run key; sensitive contexts kept out of learning and history.
- [x] Portable zip end to end (`portable_check.ps1`): 32 MB zip, runs from an empty folder, all data (settings, history, logs, WebView profile) under `Data\`, nothing written to the installed app's folders.
- [ ] Installer check on the device (per-user, no UAC, uninstall prompt with opt-in data removal).

### Personal-use pass (2026-12-18, from the user's first week of real use; D-20)

- [x] Recordings that cut out: the AirPods ran over narrowband HFP (8 kHz) on a Realtek/Mercusys
      dongle with up to two thirds of the frames lost in the Bluetooth stack ("N xruns"), and the
      mic sometimes fell back to "Steam Streaming Microphone" (silence). SlopFlow now chooses the mic
      (`core::audio::mic_choice`, never a virtual device, without erasing the user's pick) and the
      conditioning preset follows the device opened. The radio loss itself is hardware (see limits).
- [x] Early cutoffs: the Caps Lock repeat tracker inferred a release after 284–750 ms without an
      auto-repeat, which a Bluetooth keyboard's report gaps exceed; margin now 1.5 s.
- [x] Chinese output on short clips: English pinned.
- [x] Playback stuck on the speakers after dictating: `win::audio_endpoints::render` +
      `OutputGuard` restore the AirPods as default output when their stereo endpoint returns.
- [x] Paste failures: Enigo/shortcuts initialised at launch; clipboard fallback; paste into the
      new focus.
- [x] Double-tap Caps Lock = hands-free (lock on the overlay), next tap stops and pastes.
- [x] Fillers in any stretched spelling (um/umm/err/ahh/hmm…), accidental repeats (existing).
- [x] Live preview (Parakeet + Live overlay) and post-recording refine pass (Cohere 2.0).
- [x] Overlay levels: fast attack; the remaining delay on a cold press is the AirPods SCO link.
- [x] Home page (stats, quality, mic mode, cheat sheet, last dictation); personal-only UI
      (`src/slopflow/personal.ts` hides language, translate, clamshell, cloud post-processing…).
- [x] Signed one-click updates (`scripts/release.ps1`).
- [ ] On device: the refine pass's real latency on the RTX 4060 and whether its budget holds;
      `set_default_render` (IPolicyConfig) has never run on the device before.

## Next actions (in order)

1. The user's on-device checks below, starting with Caps Lock push-to-talk and a first Polished dictation (SlopFlow → Settings → Cleanup → Download, about 0.9 GB for S1-mini plus the llama.cpp CUDA build).
2. Fix whatever those checks turn up on a branch from `main`, one slice at a time.
3. Record a real AirPods corpus (50+ dictations) and re-run the ASR bench columns, the VAD sweep and the eval harness on it.
4. Remaining Phase 1 items above; first on-device training run (Phase 3).

## On-device checks only the user can do

Synthetic key events are tagged as injected and ignored by the hook, so the PTT path cannot be driven by automation.

- Hold Caps Lock: dictation starts, LED never toggles; taps under 180 ms do nothing; Shift+Caps toggles real Caps Lock; Win+L mid-hold cancels.
- AirPods Pro: `cargo run -p slopflow-win --example list_mics` (HFP endpoint detected); on a cold first dictation the overlay pulses (arming) until the mic is live, then the start chime plays, and SlopFlow → Diagnostics shows the measured time; Smart Session Hold vs Instant Release.
- A terminal (Windows Terminal, cmd) pastes with Ctrl+Shift+V / Shift+Insert; chat and docs apps get a trailing space.
- Win+V history never shows a dictation; switching windows during processing withholds the paste; password fields and elevated apps withhold.
- "scratch that" removes the previous dictation; "undo that" sends Ctrl+Z; both do nothing in another window.
- Polished cleanup after downloading the model (first dictation after idle loads the model, ~1 s warm and up to ~14 s from a cold disk; later ones add ~40–140 ms).
- Max Quality: Settings → Quality → Max downloads Cohere 2.0 (2.4 GB) and Qwen3-4B (2.5 GB); the mode switches once both are ready.
- `cargo run -p slopflow-win --example context_probe` in Notepad, Word, VS Code, a browser field, Windows Terminal, a password field, an InPrivate window.
- A real AirPods corpus of 50+ dictations for the bench and the eval harness.

## Environment notes (target PC)

- Toolchain: VS 2022 Build Tools, Rust 1.100 MSVC, Bun, CMake, Vulkan SDK. No CUDA toolkit. Python 3.13.
- **MSIX virtualization:** the Claude desktop app is MSIX-packaged, so writes to `%LOCALAPPDATA%`/`%APPDATA%` from its shells (and from subagents) land in `...\Packages\Claude_pzs8sxrjxfjjc\LocalCache`. Native `src-tauri` builds, app runs and benches must start from the Terminal panel: `C:\dev\slopflow-bench\tools\native.ps1 -Step test|clippy|check|dev|build -Repo <checkout> -Tag <name>` (log + exit code in `C:\dev\slopflow-bench\logs\`). Crate-only `cargo test --workspace` works anywhere.
- Builds share one target dir: the terminal sets `$env:CARGO_TARGET_DIR = 'C:\dev\SlopFlow\src-tauri\target'`.
- Bench data (models, llama.cpp builds, corpora, venvs) lives in `C:\dev\slopflow-bench\{asr,llm}`, outside the repo. `C:\dev\slopflow-bench\tools\smoke.ps1` (smoke run of a build) and `portable_check.ps1` (portable zip end to end) run from the Terminal panel; trainer tests use `C:\dev\slopflow-bench\tools\pytest-venv`.
- Git: repo-local `core.autocrlf input`; Prettier `endOfLine: lf`. Write repo files with an editor or Python, never PowerShell `Set-Content` (BOM/CRLF). GitHub's Windows runners check out with `core.autocrlf=true`: any file a test compares byte for byte needs a `text eol=lf` line in `.gitattributes` (as `trainer/slopflow_trainer/prompt.txt` has).
- CI (`.github/workflows/slopflow-ci.yml`, `slopflow-windows-build.yml`) runs on every push to `main`; check it with `gh run list --repo DacCram/SlopFlow` (plain `gh` defaults to the upstream Handy repo).
- Worktrees created by the agent tool may start from origin's unrelated "Initial commit"; every brief tells the worker to `git reset --hard <base>`.

## Blockers / failed approaches / known limitations

- **Failed approach (do not retry): Linux→Windows cross-compilation** (MinGW/SPIR-V/Vulkan). DECISIONS D-15.
- **Caps Lock watchdog:** a swallowed key is invisible to `GetAsyncKeyState` and Raw Input, so the watchdog judges a hold from the hook's own auto-repeat stream (D-08). Do not reintroduce `GetAsyncKeyState`.
- The LLM bench ran while a native build was compiling (`machine_busy`); its latencies are upper bounds.
- S1-mini and MunrelScribe have custom ("other") licences: downloaded on demand for personal use, never bundled.
- An install older than 0.11.0 carries Handy's updater key and cannot verify SlopFlow releases:
  install 0.11.0 once by hand; later versions update from the footer button.
- AirPods dictation quality is capped by the Bluetooth link: the Mercusys/Realtek dongle on the
  Microsoft driver gives narrowband (8 kHz) HFP, and frames drop while six other Bluetooth
  devices share the radio. The Blackwire mode avoids it entirely.
- Benign upstream warnings: autostart "file not found" when disabled; tray tooltip error with `--no-tray`; unused `super::*` in `helpers/clamshell.rs`.
- Max Quality's Qwen3-4B takes about 11 s to load from a cold disk, longer than the 1.5 s press-time wait, so the first Max dictation after a model load falls back to deterministic cleanup. Long paragraphs can exceed the 1200 ms `llmTimeoutMs` on Qwen3-4B (1 of 147 probe items) and fall back the same way; S1-mini stays far under it.
- The cleanup model and llama.cpp runtime downloads (SlopFlow → Settings → Cleanup) are unit-tested (URL, size, SHA-256) but have not yet been run end to end from the UI; the bench and probe used the same files fetched by the bench scripts.
- `src-tauri` clippy reports 23 upstream Handy warnings (none in `src/slopflow/`); it is not run with `-D warnings`.
