# SlopFlow: Progress & Handoff

Last updated: 2026-12-18 (local Windows 11 target PC, Claude Code lead). Branch: `claude/laughing-rubin-ft8sf5`.

> **Phases 1–3 continue on branch `slopflow/phase-1`.** Its `docs/PROGRESS.md` is the live
> hand-off (state, next actions, on-device checks). This file records Phase 0 only.

## Current phase: **Phase 0** (repo, contracts, benchmarks). Complete.

### Phase 0 gate checklist

Done in the cloud VM:

- [x] Imported Handy `main` @ `da0efb5e` (v0.10.3) with full history; `upstream` = cjpais/Handy, `origin` = DacCram/SlopFlow.
- [x] Rebranded identity (DECISIONS D-04): productName `SlopFlow`, identifier `com.slopflow.app`, updater endpoint → SlopFlow, updater artifacts off, update checks default off, Handy Azure `signCommand` removed, portable marker `SlopFlow Portable Mode` (portable.rs + NSIS), window title and tray tooltip.
- [x] Storage paths (D-05): `%LOCALAPPDATA%\SlopFlow` (data/models/history/logs) and `%APPDATA%\SlopFlow` (settings), in `src-tauri/src/portable.rs`.
- [x] Frozen contracts v1: `crates/slopflow-core/src/{contracts,settings,paths}.rs`. Module boundaries are stubbed with their planned APIs.
- [x] `crates/slopflow-win` skeleton, `src-tauri/src/slopflow/` glue skeleton (not wired here; wired on `slopflow/phase-1`).
- [x] `AGENTS.md`, `CLAUDE.md`, `docs/HANDY_AUDIT.md`, `docs/DECISIONS.md`, `docs/BENCHMARKS.md`.

Done on the Windows target PC:

- [x] Native MSVC build: `bun install`, `cargo test --workspace`, `src-tauri` `cargo test`, `bun run tauri dev` (Parakeet Unified on Vulkan, RTX 4060), `bun run tauri build` (`slopflow.exe`, MSI, NSIS).
- [x] P0-R: `mainBinaryName = slopflow`. P0-CI: minimal Windows workflow.
- [x] P0-A: ASR harness (`scripts/bench/asr/run.ps1`) and full run: BENCHMARKS §2–§3 (latency/VRAM on Vulkan and CPU, accuracy on simulated Bluetooth audio).
- [x] P0-B: cleanup-LLM harness (`scripts/bench/llm/run.ps1`) and full run: BENCHMARKS §5.
- [x] Model defaults locked (DECISIONS D-10): Balanced = Parakeet Unified + S1-mini, Max Quality = Cohere 2.0 + Qwen3-4B-Instruct-2507, Gaming = Parakeet Unified on CPU.

Open (needs the device, tracked on `slopflow/phase-1`):

- [ ] CUDA ASR rows: blocked, no CUDA toolkit (`nvcc`); not needed, Vulkan is under 0.1 s per 10 s clip.
- [ ] Real AirPods corpus (BENCHMARKS §3 column A, VAD sweep), §4 HFP handshake, §6 end to end.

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
