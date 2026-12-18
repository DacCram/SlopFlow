# SlopFlow: Progress & Handoff

Last updated: 2026-12-18 (Claude Code lead, local Windows 11 target PC).
Any orchestrator (Claude Code, Antigravity) can resume from "Next actions" below.

## Branches

| Branch                                        | Where                                   | State                                                                                                                                    |
| --------------------------------------------- | --------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `claude/laughing-rubin-ft8sf5` (Phase 0)      | `C:\dev\SlopFlow`                       | Native baseline green, release build + installers produced. Waiting for the P0-B LLM bench and the full ASR bench, then merge to `main`. |
| `slopflow/phase-1` (Phases 1–2, P3 in flight) | `C:\dev\sf-p1` (worktree)               | Phase 0 merged in. P1-A/B/C/D, P2-A/B/C merged; lead glue wired into the app (see below). Native `src-tauri` tests green.                |
| `worktree-agent-*`                            | `C:\dev\SlopFlow\.claude\worktrees\...` | Worker branches. Merged ones can be deleted at the phase boundary; P0-B (`agent-a93900c8c9841a188`) and the P3 workers are still open.   |

## Status by phase

### Phase 0 — repo, contracts, benchmarks

- [x] Native MSVC baseline on the target PC: `bun install`, `cargo test --workspace`, `src-tauri` `cargo test` (348 passed / 20 ignored), `tauri dev` (Parakeet Unified on Vulkan RTX 4060), clean exit (code 0).
- [x] `bun run tauri build` (891 s): `slopflow.exe`, `SlopFlow_0.10.3_x64_en-US.msi`, `SlopFlow_0.10.3_x64-setup.exe`.
- [x] P0-CI (minimal Windows workflow), P0-R (`mainBinaryName = slopflow`), P0-A bench harness merged.
- [ ] **P0-B** cleanup-LLM bench: worker still running (exclusive GPU). Review, merge into the Phase 0 branch.
- [ ] Full ASR bench on a quiet machine: `.\scripts\bench\asr\run.ps1 -Binary C:\dev\SlopFlow\src-tauri\target\release\slopflow.exe`.
- [ ] Fill `docs/BENCHMARKS.md` §2–§5 with measured numbers only; lock D-10.
- [ ] Push and merge Phase 0 to `main` (remote `main` has an unrelated "Initial commit": merge with `--allow-unrelated-histories`, keep our README).
- **Blocked:** CUDA ASR rows — no CUDA toolkit (`nvcc`). The app itself is Vulkan-only.

### Phase 1 — daily-driver dictation (merged on `slopflow/phase-1`)

Core/win packages (workers): P1-A PTT machine + Caps Lock hook + watchdog, P1-B conditioning/VAD gate/pre-roll/meter/`MicSession`/endpoints + `IMMNotificationClient` watcher, P1-C modes/VRAM probe/deterministic cleanup/prompt/validator/engine/`llm_server`, P1-D paste policy/focus/clipboard/input/UIA + SlopFlow settings & diagnostics UI.

Lead glue in `src-tauri/src/slopflow/` (each Handy file has only one-line hooks):

| Module           | What it does                                                                                                                                                                                              | Hook in Handy                                                         |
| ---------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| `mod.rs`         | loads `slopflow.json`, publishes the audio preset, starts the hotkey, forces `reliable_paste` + `lazy_stream_close`                                                                                       | `lib.rs`: `mod slopflow;`, `init`, `start`, `wrap_invoke_handler`     |
| `hotkey.rs`      | Caps Lock `KeyboardHook` + `PttMachine` + auto-repeat watchdog + session (Win+L) watcher → `TranscriptionCoordinator::send_input`                                                                         | —                                                                     |
| `audio.rs`       | per-frame `StreamConditioner` in the capture sink; Silero threshold + hangover from the active preset; dead-air rejection (`min_utterance_rms_dbfs`)                                                      | `sink.rs` (field + 1 call), `managers/audio.rs` (2), `actions.rs` (1) |
| `audio_hold.rs`  | idle stream hold: AirPods Smart Session Hold (`idle_grace_ms`), Instant Release (0), other mics 5 s                                                                                                       | `managers/audio.rs` `schedule_lazy_close`                             |
| `pipeline.rs`    | press-time context (UIA, budgeted thread), app profile, spoken commands/snippets, dictionary, cleanup engine (deterministic; LLM when `llm.rs` provides a backend)                                        | `actions.rs`: `begin_session`, `pipeline::process`                    |
| `paste_guard.rs` | withholds paste on focus change / password field / elevated target (`slopflow://withheld`), records last paste for "scratch that", hands off to learning                                                  | `actions.rs`: replaces `utils::paste`                                 |
| `learn.rs`       | `slopflow.db` row after each paste, post-paste UIA edit observer → verified text + confusion pairs, retention                                                                                             | —                                                                     |
| `llm.rs`         | **stub**: returns no backend until P0-B picks the model/server                                                                                                                                            | —                                                                     |
| `commands.rs`    | `slopflow_{get,set}_settings`, `get_diagnostics`, `list_mics`, `set_mic_profile`, `builtin_profiles`, `learning_{list_dictations,verify,list_confusions,approve_confusion,delete_confusion,purge,export}` | routed by prefix, outside tauri-specta (bindings.ts unchanged)        |

Still open in Phase 1:

- [ ] `llm.rs`: start/stop the loopback `llama-server` (P0-B model + pinned binary, `--api-key` via env not argv), idle unload, mode plan (`core::modes::resolve`) → ASR model/accelerator switch, `slopflow_set_quality_mode`, `slopflow://mode-changed`, Gaming auto-detect.
- [ ] Overlay "Connecting mic…" (first non-zero PCM) and the ready chime from `MicSession`; `slopflow://level` meter event; `slopflow_record_test`.
- [ ] Paste/Copy Last Transcript tray items; Direct (Unicode typing) fallback for apps where the chord fails.
- [ ] `paste_guard` calls `foreground_info()` (UIA `IsPassword`) on the paste thread without a budget; a hung target can stall that paste.

### Phase 2 — context, dictionary, learning, profiles (merged)

P2-A `core::context` (privacy rules, clipping) + `core::dictionary` (phonetic-gated, apply threshold 0.85) + `win::uia::capture_context` (STA worker, budget, never stacks). P2-B `core::learning` (diff, classifier, observer, SQLite store with sensitive-row refusal, retrieval). P2-C `core::profiles` (11 built-ins), `core::spoken` (commands/snippets/inline breaks), History & Learning + App profiles UI.

### Phase 3 — in flight

- P3-A eval harness (`core::eval`: WER, metrics, hold-out split, promotion gate) — worker running.
- P3-B trainer (`trainer/` Python QLoRA CLI + `core::training` adapter registry/rollback; code + CPU tests only) — worker running.
- P3-C rebrand strings/logo, NSIS per-user + uninstall data prompt, portable zip script, README — worker running.
- After merge: wire `slopflow_train_*` commands + UI, run the first on-device training, final audit, push to `main`.

## Next actions (in order)

1. Review and merge P3-A, P3-B, P3-C as they report (`cargo test --workspace`, frontend checks, native `src-tauri` test).
2. When P0-B reports: merge it into the Phase 0 branch, run the full ASR bench, fill BENCHMARKS, lock D-10, merge Phase 0 to `main`; then implement `llm.rs` from the measured winner.
3. Dev-app smoke run of `slopflow/phase-1` (`bun run tauri dev` from the Terminal panel), check the log for `SlopFlow PTT: Caps Lock hook installed`.
4. Merge `slopflow/phase-1` to `main` once the user's on-device checks pass.

## On-device checks only the user can do

Synthetic key events are tagged as injected and ignored by the hook, so the PTT path cannot be driven by automation.

- Hold Caps Lock: dictation starts, LED never toggles; taps under 180 ms do nothing; Shift+Caps toggles real Caps Lock; Win+L mid-hold cancels.
- AirPods Pro: `cargo run -p slopflow-win --example list_mics` (HFP endpoint detected), first-dictation handshake time, Smart Session Hold vs Instant Release.
- Win+V history never shows a dictation; switching windows during processing withholds the paste; password fields and elevated apps withhold.
- `cargo run -p slopflow-win --example context_probe` in Notepad, Word, VS Code, a browser field, Windows Terminal, a password field, an InPrivate window.
- A real AirPods corpus of 50+ dictations for the bench and the eval harness.

## Environment notes (target PC)

- Toolchain: VS 2022 Build Tools, Rust 1.100 MSVC, Bun, CMake, Vulkan SDK. No CUDA toolkit. Python 3.13.
- **MSIX virtualization:** the Claude desktop app is MSIX-packaged, so writes to `%LOCALAPPDATA%`/`%APPDATA%` from its shells (and from subagents) land in `...\Packages\Claude_pzs8sxrjxfjjc\LocalCache`. Native `src-tauri` builds and app runs must start from the Terminal panel: `C:\dev\slopflow-bench\tools\native.ps1 -Step test|clippy|check|dev|build -Repo <checkout> -Tag <name>` (log + exit code in `C:\dev\slopflow-bench\logs\`). Crate-only `cargo test --workspace` works anywhere.
- Builds share one target dir: the terminal sets `$env:CARGO_TARGET_DIR = 'C:\dev\SlopFlow\src-tauri\target'`.
- Git: repo-local `core.autocrlf input`; Prettier `endOfLine: lf`. Write repo files with an editor or Python, never PowerShell `Set-Content` (BOM/CRLF).
- Worktrees created by the agent tool may start from origin's unrelated "Initial commit"; every brief tells the worker to `git reset --hard <base>`.

## Blockers / failed approaches / known limitations

- **Failed approach (do not retry): Linux→Windows cross-compilation** (MinGW/SPIR-V/Vulkan). DECISIONS D-15.
- **Caps Lock watchdog:** a swallowed key is invisible to `GetAsyncKeyState` and Raw Input, so the watchdog judges a hold from the hook's own auto-repeat stream (D-08). Do not reintroduce `GetAsyncKeyState`.
- The updater cannot install releases until a signing key exists (D-04).
- Benign upstream warnings: autostart "file not found" when disabled; tray tooltip error with `--no-tray`.
