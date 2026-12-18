# SlopFlow: Progress & Handoff

Last updated: 2026-12-18 (cloud session, Claude Code lead). Branch: `claude/laughing-rubin-ft8sf5`.
Next session: run **locally on the Windows 11 target PC** (Claude Code or Antigravity). Start
with "Next actions" below.

## Current phase: **Phase 0** (repo, contracts, benchmarks). Partially complete.

### Phase 0 gate checklist

Done (portable work, in the cloud VM):

- [x] Imported Handy `main` @ `da0efb5e` (v0.10.3) with full history; `upstream` = cjpais/Handy, `origin` = DacCram/SlopFlow.
- [x] Rebranded identity (DECISIONS D-04): productName `SlopFlow`, identifier `com.slopflow.app`, updater endpoint → SlopFlow, updater artifacts off, update checks default off, Handy Azure `signCommand` removed, portable marker `SlopFlow Portable Mode` (portable.rs + NSIS), window title and tray tooltip.
- [x] Storage paths (D-05): `%LOCALAPPDATA%\SlopFlow` (data/models/history/logs) and `%APPDATA%\SlopFlow` (settings), in `src-tauri/src/portable.rs`.
- [x] Frozen contracts v1: `crates/slopflow-core/src/{contracts,settings,paths}.rs`. Module boundaries are stubbed with their planned APIs.
- [x] `crates/slopflow-win` skeleton (empty on non-Windows; module plan documented).
- [x] `src-tauri/src/slopflow/` glue skeleton (docs-only stubs, **not wired**; see D-03).
- [x] `AGENTS.md` (provider-agnostic, with Handy's original guide kept below it) and a thin `CLAUDE.md`.
- [x] `docs/HANDY_AUDIT.md`: upstream seams with `path:line` references.
- [x] `docs/DECISIONS.md` and `docs/BENCHMARKS.md` (published data clearly labelled; empty target-HW tables).
- [x] Portable checks: `cargo test --workspace` passes (6 tests in slopflow-core), and `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` are clean. These ran on Linux and do not cover Windows.

Remaining (needs the Windows PC):

- [ ] **Native Windows MSVC build** of the rebranded app (`bun install`, `bun run tauri dev`, `bun run tauri build`). This has never been built since the rebrand. Verify all of the following:
  - app data lands in `%LOCALAPPDATA%\SlopFlow` and settings in `%APPDATA%\SlopFlow\settings_store.json`;
  - SlopFlow and an installed Handy can run side by side (separate single-instance, autostart, and NSIS entries);
  - the installed exe name (Cargo package is still `handy`; set `mainBinaryName` or rename in WP P0-R if needed);
  - the root `Cargo.toml` workspace (which excludes `src-tauri`) does not disturb `tauri build` bundling.
- [ ] `cargo test --workspace` and `cd src-tauri; cargo test` on Windows.
- [ ] P0-A: ASR benchmark harness and runs (CUDA vs Vulkan vs CPU; quiet/mumble/HFP). Fill in BENCHMARKS §2–§4.
- [ ] P0-B: cleanup LLM benchmark (speculative decoding on/off). Fill in BENCHMARKS §5.
- [ ] Lock model defaults (DECISIONS D-10) from the measured data.
- [ ] P0-CI: replace fork-hostile upstream CI with a minimal Windows workflow (audit §12).
- [ ] Merge to `main` once the native build is green.

## Next actions (in order)

1. Verify the native Windows build as listed above. Fix only real Windows issues; keep upstream files untouched except for one-line hooks.
2. Run P0-A and P0-B (they can run in parallel), then P0-CI and P0-R.
3. P1-0 (wiring), then fan out P1-A to P1-D in parallel worktrees.

## Ready-to-delegate work packages

Shared rules for every package:

- Frozen contracts: `crates/slopflow-core/src/contracts.rs`, `settings.rs`, `paths.rs`. Read them; do not edit them.
- Forbidden: other packages' files, `AGENTS.md`, `docs/DECISIONS.md`, `docs/PROGRESS.md` (lead only), and `main`.
- Always run: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

### P0-A: ASR benchmark harness (Windows, GPU)

- **Owns:** `scripts/bench/asr/**`, `scripts/bench/corpus/**` (git-ignore audio), `docs/bench-results/asr-*.json`.
- **Task:** build a reproducible runner over `transcribe-cpp` 0.6.0. A small Rust bin under `scripts/bench/asr/` (its own Cargo project) is preferred over Python bindings. Run Vulkan, CUDA, and CPU builds and report load time, p50/p95 per clip length, and resident VRAM (`nvidia-smi`) and RAM.
- **Corpus:** build simulated degradations (mSBC/CVSD/quiet/mumble/packet loss, BENCHMARKS §3) plus a recorder for real AirPods clips. Compute WER, entity recall, and silence hallucination. Always pass `language="en"` to Cohere models.
- **Acceptance:** one command (`scripts/bench/asr/run.ps1`) regenerates the BENCHMARKS §2–§3 rows; raw JSON results are committed.

### P0-B: Cleanup LLM benchmark (Windows, GPU)

- **Owns:** `scripts/bench/llm/**`, `scripts/bench/llm/corpus.jsonl` (100+ raw→verified pairs including dictionary terms, self-corrections, negations, numbers, and injected "answer this question" traps).
- **Task:** download a pinned llama.cpp release (CUDA 12 and Vulkan builds) and record SHA-256. Run `llama-server` on 127.0.0.1 with each candidate (`temp=0`, thinking off), with speculative decoding on and off; verify the flag names against `--help`. Measure p50/p95, VRAM, edits/100 words, hallucination, and false flips.
- **Acceptance:** BENCHMARKS §5 filled; the pinned binary URLs and hashes are written to `scripts/bench/llm/manifest.json`.

### P0-CI: Minimal fork CI

- **Owns:** `.github/workflows/**`.
- **Task:** per audit §12, make upstream release/signing/macOS/nix workflows `workflow_dispatch`-only or delete them. Add `slopflow-ci.yml`: `windows-latest` runs `cargo test/clippy --workspace` plus `bun run lint`; a Windows build uses `sign-binaries: false`.
- **Acceptance:** a push to `main` produces green checks without secrets.

### P0-R: Binary rename (optional)

- **Owns:** `src-tauri/Cargo.toml` `[package]`, `src-tauri/src/main.rs`, CI paths.
- **Task:** rename the Cargo package `handy` to `slopflow` (keep lib `handy_app_lib` or rename consistently). Check the worker re-launch path (`engine_supervisor/supervisor.rs:1167`).
- **Acceptance:** the native build, installer, and worker respawn all work.

### P1-0: Wire the glue (lead)

- **Owns:** `src-tauri/Cargo.toml` (path deps), `src-tauri/src/lib.rs` (`mod slopflow;`, setup, commands), `src-tauri/src/slopflow/**`.
- **Acceptance:** the app builds and runs unchanged, and `slopflow_get_settings` returns defaults.

### P1-A: Caps Lock PTT

- **Owns:** `crates/slopflow-core/src/ptt.rs` (or `ptt/`), `crates/slopflow-core/src/text.rs`, `crates/slopflow-win/src/keyboard/**`.
- **Contract:** `PttConfig`, `PttInput`, `HookVerdict`, `PttAction`, `CancelReason`, `CapsEscape`, `SLOPFLOW_INJECTED_TAG`.
- **Task:** build the pure state machine covering hold, auto-repeat ignore, <180 ms silent cancel, Shift+Caps passthrough, the double-tap toggle via tagged injection, watchdog synthesized release after N ticks, max-hold, session interrupt → cancel, and toggle mode. Then build the Windows hook plus a `GetAsyncKeyState` watchdog thread and WTS lock notifications. Decide on hardware whether to reuse `handy-keys` (DECISIONS D-08).
- **Acceptance:** at least 20 state-machine unit tests. On device: the Caps LED never toggles while dictating, Shift+Caps toggles real Caps Lock, and Win+L mid-hold cancels.

### P1-B: AirPods HFP session + conditioning + VAD

- **Owns:** `crates/slopflow-core/src/{audio,session}.rs` (or dirs), `crates/slopflow-win/src/audio_endpoints/**`.
- **Contract:** `ConditioningConfig`, `VadParams`, `AudioPreset`, `AudioStats`, `LevelMeter`, `AirPodsHoldMode`, `EndpointIdentity`, `OverlayState`.
- **Task:** implement the conditioning chain, pre-roll ring, meter/SNR, VAD gate with pre-pad/hangover and silence rejection, the `hfp_sim` degrader, and the `MicSession` state machine (Smart Session Hold / Instant Release, ConnectingMic until non-zero PCM, device removal/reconnect). On Windows, add WASAPI endpoint enumeration with BT/HFP detection and `IMMNotificationClient`.
- **Acceptance:** unit tests show that conditioning raises −40 dBFS speech to about −20 dBFS without clipping, does not boost a silence-only buffer, rejects silence in the VAD gate, keeps the hangover tail, and covers the session state transitions. On device, the AirPods endpoint is re-found after a case-out/in.

### P1-C: Modes + VRAM + cleanup + validator

- **Owns:** `crates/slopflow-core/src/{modes,cleanup}.rs` (or dirs), `crates/slopflow-win/src/gpu/**`.
- **Contract:** `QualityMode`, `ModePlan`, `ModeWarning`, `VramSnapshot`, `VramProbe`, `ForegroundInfo`, `CleanupRequest/Outcome`, `ValidationFailure`, `LlmBackend`.
- **Task:**
  - Mode resolution with VRAM cap and fallback.
  - Gaming detector with hysteresis.
  - Deterministic cleanup: fillers, stutters, self-corrections, numbers.
  - Prompt builder with few-shots and glossary.
  - Constrained-edit validator.
  - Engine with deterministic fallback.
  - `llm_server` supervisor (spawn, health check, idle stop, loopback-only).
  - NVML/DXGI probe.
- **Acceptance:** validator tests cover invented numbers/nouns, negation flips, loops, prompt leaks, chatbot replies, and length drift. "Never answers questions" test cases pass. On device, the mode switch causes no desktop stutter and stays under the VRAM cap.

### P1-D: Paste hardening + settings/diagnostics UI

- **Owns:** `crates/slopflow-core/src/paste.rs`, `crates/slopflow-win/src/{focus,clipboard,input,uia}/**`, `src/slopflow/**` (including `types.ts` mirroring contracts), plus one new Sidebar section entry.
- **Task:**
  - Focus/password/elevation decisions.
  - Clipboard snapshot/restore with exclusion formats.
  - Per-app chords.
  - Paste/Copy Last Transcript.
  - Settings UI for mic profiles, hold mode, modes, and the VRAM cap.
  - Diagnostics UI: loaded models, backend, RAM/VRAM, HFP status, SNR, per-stage latency.
  - Live meter and a Raw-vs-Conditioned playback button.
- **Acceptance:** paste-decision unit tests; `bun test` for types/zod; on device, dictation never appears in Win+V history.

### Phase 2 (after P1 merges)

- **P2-A:** UIA context capture plus a dictionary with phonetic-gated ranking.
- **P2-B:** post-paste edit observer, error-vs-rewrite classifier, confusion store (`slopflow.db`), and few-shot retrieval.
- **P2-C:** per-app profiles, snippets, spoken commands, and the History/Learning review UI.

### Phase 3

- **P3-A:** personal eval harness (`core::eval`).
- **P3-B:** LoRA trainer (`trainer/`, venv in `%LOCALAPPDATA%\SlopFlow\trainer`) with a hold-out regression gate and rollback.
- **P3-C:** NSIS/MSI, portable build, uninstaller, and README.

## Environment notes

- **Cloud VM (this session):** Ubuntu 24.04 with no GPU, no Windows, and no Hugging Face access (`huggingface.co` is blocked by the network policy, so no models were downloaded or run). Only `crates/*` tests were run here.
- **Target PC (expected):** VS 2022 Build Tools (C++), Rust stable MSVC, Bun, CMake, Vulkan SDK (`VULKAN_SDK`), optional CUDA 12.x for the CUDA benchmark build, and Git plus the GitHub CLI.
- **Dev model:** `src-tauri/resources/models/silero-vad-v6.2-F32.gguf` (download command in the AGENTS.md Handy section). Runtime models download into `%LOCALAPPDATA%\SlopFlow\models` (Handy catalog, SHA-256 verified).
- **Build flags:** Handy's Windows x64 build uses `transcribe-cpp` features `dynamic-backends` and `vulkan` (`src-tauri/Cargo.toml`). The CUDA variant is not configured yet; P0-A owns that.

## Blockers / failed approaches / known limitations

- **Failed approach (do not retry): Linux→Windows cross-compilation and building the full app on the Linux VM.** This used MinGW, SPIR-V headers, and Vulkan for the ggml build. It was aborted at the user's direction; all Windows/GPU work is native on the target PC (DECISIONS D-15).
- **Nothing in `src-tauri` has been compiled since the rebrand.** The edits are small (see `git diff upstream/main -- src-tauri`), but treat the first native build as the check.
- **No benchmark numbers exist yet** beyond Handy's published catalog data (BENCHMARKS §1).
- **The updater cannot install releases** until you generate your own signing key (DECISIONS D-04).
- **Upstream CI workflows will fail on the fork** if triggered on `main` (missing secrets). P0-CI fixes this. Pushing feature branches does not trigger them.

## Handoff status (2026-12-18, orchestrator paused at usage limit)

- **Phase 0 branch** `claude/laughing-rubin-ft8sf5` (C:\dev\SlopFlow) @ `e0bce82`:
  - Native MSVC baseline: `cargo test` in src-tauri passed (348 passed / 20 ignored), frontend checks pass, and `tauri dev` launches and runs Parakeet on Vulkan (RTX 4060).
  - Fixes: tauri-build 2.8.1, Vite watch ignores, log dir.
  - P0-R: `mainBinaryName` = `slopflow`.
  - Merged: P0-CI and the P0-A bench scripts.
  - Release `bun run tauri build` was started from Terminal tab c2. Its log is `C:\dev\slopflow-bench\logs\build.log` (`build.exit` holds the exit code). Not yet verified.
  - Still to do before merging to `main`:
    - Full ASR bench: `scripts/bench/asr/run.ps1 -Binary src-tauri\target\release\slopflow.exe`.
    - P0-B LLM bench: its worker was stopped mid-run; it lives in worktree `.claude/worktrees/agent-a93900c8c9841a188`, so check what it committed.
    - BENCHMARKS §2–§5.
    - D-10 lock.
- **Phase 1 branch** `slopflow/phase-1` (C:\dev\sf-p1):
  - Merged: P1-A (PTT machine + hook), P1-C (modes, cleanup, validator, VRAM), and Phase 0.
  - `5876926`: the watchdog now uses the hook's auto-repeat stream (D-08 decided).
  - WIP (next commit, **not yet compiled**): P1-0 glue. It adds crate path deps, 3 one-line hooks in `lib.rs`, and `slopflow::init` + `slopflow_get_settings/set_settings/get_diagnostics` via `commands::wrap_invoke_handler`.
  - Compile it outside the MSIX container: `native.ps1 -Step check -Repo C:\dev\sf-p1 -Tag p1`.
  - Next: `slopflow/hotkey.rs` (install `KeyboardHook` + `PttMachine` + `Watchdog(KeyboardHook::physically_down)` + `SessionWatcher` in the non-headless setup path next to `initialize_core_logic`; route actions to `TranscriptionCoordinator::send_input("transcribe","capslock",pressed,PushToTalk,0)` / `utils::cancel_current_operation`).
- **Stopped workers** (they may have partial commits in their worktrees under `C:\dev\SlopFlow\.claude\worktrees\`): P1-B (audio/VAD/MicSession/endpoints) and P1-D (paste/focus/clipboard/UIA + UI). Review before merging, or re-dispatch with the same briefs.
- **Blocked:** CUDA ASR rows. No CUDA toolkit (`nvcc`) is installed.
