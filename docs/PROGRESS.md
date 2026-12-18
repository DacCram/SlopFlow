# SlopFlow: Progress & Handoff

Last updated: 2026-12-18 (Claude Code lead, local Windows 11 target PC).
Any orchestrator (Claude Code, Antigravity) can resume from "Next actions" below.

## Branches

| Branch                                     | Where                                   | State                                                                                                                                           |
| ------------------------------------------ | --------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| `claude/laughing-rubin-ft8sf5` (Phase 0)   | `C:\dev\SlopFlow`                       | Native baseline, release build + installers, P0-A ASR harness, P0-B LLM bench merged; BENCHMARKS §5 + D-10 (cleanup) filled. ASR bench running. |
| `slopflow/phase-1` (Phases 1–3 integrated) | `C:\dev\sf-p1` (worktree)               | Phase 0 merged in; P1-A..D, P2-A..C, P3-A..C merged; lead glue wired (below). Crates and native `src-tauri` tests green.                        |
| `worktree-agent-*`                         | `C:\dev\SlopFlow\.claude\worktrees\...` | All worker branches are merged; delete them at the phase boundary.                                                                              |

## Status by phase

### Phase 0 — repo, contracts, benchmarks

- [x] Native MSVC baseline on the target PC: `bun install`, `cargo test --workspace`, `src-tauri` `cargo test`, `tauri dev` (Parakeet Unified on Vulkan RTX 4060), clean exit.
- [x] `bun run tauri build`: `slopflow.exe`, `SlopFlow_0.10.3_x64_en-US.msi`, `SlopFlow_0.10.3_x64-setup.exe`.
- [x] P0-CI (Windows workflow), P0-R (`mainBinaryName = slopflow`), P0-A ASR harness, P0-B cleanup-LLM bench (36 configs, 0 failures).
- [x] BENCHMARKS §5 measured; D-10 cleanup defaults locked: S1-mini (Balanced), Qwen3-4B-Instruct-2507 (Max Quality), llama.cpp `b13435` CUDA build, speculative decoding off.
- [ ] Full ASR bench (`scripts\bench\asr\run.ps1 -Binary C:\dev\SlopFlow\src-tauri\target\release\slopflow.exe`, started from the Terminal panel via `C:\dev\slopflow-bench\tools\asr_full.ps1`; log `C:\dev\slopflow-bench\logs\asr-full.log`). Latency phase done, accuracy phase running. Note: the Parakeet Unified Vulkan latency row overlapped a crate test run; re-run it with `-Models parakeet-unified-en-0.6b -Backends vulkan -Force -SkipAccuracy` if it looks off.
- [ ] Fill BENCHMARKS §2–§3, replace the ASR placeholders in `core::modes::VramEstimates::provisional` (also key `Qwen3-ASR-1.7B` exactly as the catalogue spells it), lock D-10 ASR.
- [ ] Merge Phase 0 to `main` (remote `main` has an unrelated "Initial commit": merge with `--allow-unrelated-histories`, keep our README).
- **Blocked:** CUDA ASR rows: no CUDA toolkit (`nvcc`). The app's ASR is Vulkan; only the cleanup LLM uses CUDA (prebuilt llama.cpp + cudart, no toolkit needed).

### Phase 1 — daily-driver dictation (integrated on `slopflow/phase-1`)

Lead glue in `src-tauri/src/slopflow/` (each Handy file has only one-line hooks):

| Module           | What it does                                                                                                                                                                                                                             | Hook in Handy                                                         |
| ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| `mod.rs`         | loads `slopflow.json`, publishes the audio preset, starts hotkey, modes and the LLM reaper, forces `reliable_paste` + `lazy_stream_close`                                                                                                | `lib.rs`: `mod slopflow;`, `init`, `start`, `wrap_invoke_handler`     |
| `hotkey.rs`      | Caps Lock `KeyboardHook` + `PttMachine` + auto-repeat watchdog + Win+L cancel → `TranscriptionCoordinator::send_input`                                                                                                                   | —                                                                     |
| `audio.rs`       | per-frame `StreamConditioner` in the capture sink; Silero threshold + hangover from the preset; dead-air rejection                                                                                                                       | `sink.rs` (field + 1 call), `managers/audio.rs` (2), `actions.rs` (1) |
| `audio_hold.rs`  | idle stream hold: AirPods Smart Session Hold (`idleGraceMs`), Instant Release (0), other mics 5 s                                                                                                                                        | `managers/audio.rs` `schedule_lazy_close`                             |
| `pipeline.rs`    | press-time context (UIA, budgeted thread) + LLM pre-warm, app profile, spoken commands/snippets ("scratch that", "undo that"), dictionary, cleanup engine with learned few-shots; falls back to Handy on any error                       | `actions.rs`: `begin_session`, `pipeline::process`                    |
| `paste_guard.rs` | withholds paste on focus change / password field / elevated target (`slopflow://withheld`), records the last paste for "scratch that", hands off to learning                                                                             | `actions.rs`: replaces `utils::paste`                                 |
| `learn.rs`       | `slopflow.db` row after each paste (never for sensitive contexts), post-paste UIA edit observer → verified text + confusion pairs, retention                                                                                             | —                                                                     |
| `modes.rs`       | resolves the `ModePlan` (settings + NVML/DXGI VRAM + auto-Gaming poller), switches Handy's ASR model/accelerator to it (downloads the model first if needed), emits `slopflow://mode-changed` (D-18)                                     | — (calls `commands::models::switch_active_model`)                     |
| `llm.rs`         | supervised loopback `llama-server` for Polished cleanup: catalogue model per plan, pre-warm at press, 1.5 s wait then deterministic fallback, idle unload, kill-on-close job, `LLAMA_API_KEY` env; verified downloads of runtime + model | —                                                                     |
| `training.rs`    | adapter registry status, promote, one-click rollback; the active adapter's GGUF replaces its base model in `llm.rs`                                                                                                                      | —                                                                     |
| `commands.rs`    | see AGENTS.md "IPC" (implemented list)                                                                                                                                                                                                   | routed by prefix, outside tauri-specta (bindings.ts unchanged)        |

Still open in Phase 1:

- [ ] Overlay "Connecting mic…" (first non-zero PCM) and the ready chime from `MicSession`; `slopflow://level` meter; `slopflow_record_test`.
- [ ] Paste/Copy Last Transcript tray items; Direct (Unicode typing) fallback; profile `pasteMethod`/`trailingSpace` overrides.
- [ ] Reload the VAD after a mic-profile change (`rm.update_vad_backend`) so a new Silero threshold applies without restarting.
- [ ] `paste_guard` calls `foreground_info()` (UIA `IsPassword`) on the paste thread without a budget; a hung target can stall that paste.
- [ ] Measure the conditioning benefit (on vs off) on the real AirPods corpus; it is on globally today.

### Phase 2 — context, dictionary, learning, profiles (integrated)

P2-A `core::context` + `core::dictionary` + `win::uia::capture_context`; P2-B `core::learning` (diff, classifier, observer, SQLite store, retrieval); P2-C `core::profiles` (11 built-ins), `core::spoken`, History & Learning + App profiles UI. All wired through `pipeline.rs`, `learn.rs` and the `slopflow_learning_*` commands.

### Phase 3 — eval, trainer, packaging (integrated, on-device steps open)

- [x] P3-A `core::eval` (WER/alignment, metrics, hold-out split, promotion gate, `examples/eval_report.rs`).
- [x] P3-B `trainer/` (Python QLoRA CLI: prepare/train/eval/export; 17 CPU tests) + `core::training` (adapter registry, rollback, argv builder). App glue: `training.rs` + rollback UI.
- [x] P3-C rebrand (all locales), SlopFlow wordmark, NSIS per-user + opt-in data removal, `scripts/package-portable.ps1`, README, NOTICE. About page links to this repo.
- [ ] First on-device training run (needs the venv in `%LOCALAPPDATA%\SlopFlow\trainer`, a CUDA torch, the HF safetensors base matching the cleanup GGUF, and 50+ verified dictations; see `trainer/README.md`). The app has no "Train now" button yet: training is a CLI run, then `Registry::add` via the eval gate.
- [ ] Release build of `slopflow/phase-1`, installer check (per-user, no UAC, uninstall prompt), portable zip check, final audit.

## Next actions (in order)

1. When the ASR bench ends: commit `docs/bench-results/asr-*` on the Phase 0 branch, fill BENCHMARKS §2–§3, set measured ASR VRAM in `VramEstimates`, lock D-10 ASR, merge Phase 0 to `main`.
2. Release build of `slopflow/phase-1` (`native.ps1 -Step build`), dev-app smoke run from the Terminal panel: log shows `SlopFlow PTT: Caps Lock hook installed` and `SlopFlow mode: Balanced ...`; download the cleanup model from SlopFlow → Settings → Cleanup.
3. The user's on-device checks (below), then merge `slopflow/phase-1` to `main`.

## On-device checks only the user can do

Synthetic key events are tagged as injected and ignored by the hook, so the PTT path cannot be driven by automation.

- Hold Caps Lock: dictation starts, LED never toggles; taps under 180 ms do nothing; Shift+Caps toggles real Caps Lock; Win+L mid-hold cancels.
- AirPods Pro: `cargo run -p slopflow-win --example list_mics` (HFP endpoint detected), first-dictation handshake time, Smart Session Hold vs Instant Release.
- Win+V history never shows a dictation; switching windows during processing withholds the paste; password fields and elevated apps withhold.
- "scratch that" removes the previous dictation; "undo that" sends Ctrl+Z; both do nothing in another window.
- Polished cleanup after downloading the model (first dictation after idle loads the model; later ones should add ~50–150 ms).
- `cargo run -p slopflow-win --example context_probe` in Notepad, Word, VS Code, a browser field, Windows Terminal, a password field, an InPrivate window.
- A real AirPods corpus of 50+ dictations for the bench and the eval harness.

## Environment notes (target PC)

- Toolchain: VS 2022 Build Tools, Rust 1.100 MSVC, Bun, CMake, Vulkan SDK. No CUDA toolkit. Python 3.13.
- **MSIX virtualization:** the Claude desktop app is MSIX-packaged, so writes to `%LOCALAPPDATA%`/`%APPDATA%` from its shells (and from subagents) land in `...\Packages\Claude_pzs8sxrjxfjjc\LocalCache`. Native `src-tauri` builds, app runs and benches must start from the Terminal panel: `C:\dev\slopflow-bench\tools\native.ps1 -Step test|clippy|check|dev|build -Repo <checkout> -Tag <name>` (log + exit code in `C:\dev\slopflow-bench\logs\`). Crate-only `cargo test --workspace` works anywhere.
- Builds share one target dir: the terminal sets `$env:CARGO_TARGET_DIR = 'C:\dev\SlopFlow\src-tauri\target'`.
- Bench data (models, llama.cpp builds, corpora, venvs) lives in `C:\dev\slopflow-bench\{asr,llm}`, outside the repo.
- Git: repo-local `core.autocrlf input`; Prettier `endOfLine: lf`. Write repo files with an editor or Python, never PowerShell `Set-Content` (BOM/CRLF).
- Worktrees created by the agent tool may start from origin's unrelated "Initial commit"; every brief tells the worker to `git reset --hard <base>`.

## Blockers / failed approaches / known limitations

- **Failed approach (do not retry): Linux→Windows cross-compilation** (MinGW/SPIR-V/Vulkan). DECISIONS D-15.
- **Caps Lock watchdog:** a swallowed key is invisible to `GetAsyncKeyState` and Raw Input, so the watchdog judges a hold from the hook's own auto-repeat stream (D-08). Do not reintroduce `GetAsyncKeyState`.
- The LLM bench ran while a native build was compiling (`machine_busy`); its latencies are upper bounds.
- S1-mini and MunrelScribe have custom ("other") licences: downloaded on demand for personal use, never bundled.
- The updater cannot install releases until a signing key exists (D-04).
- Benign upstream warnings: autostart "file not found" when disabled; tray tooltip error with `--no-tray`; unused `super::*` in `helpers/clamshell.rs`.
