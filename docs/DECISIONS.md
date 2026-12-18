# SlopFlow — Decisions & Tradeoffs

Status legend: **DECIDED** (architecture, safe to build on) · **PROVISIONAL** (chosen, must be
confirmed on the target machine) · **PENDING-HW** (cannot be decided without the RTX 4060 /
AirPods Pro / Windows 11 machine).

Target: Windows 11 x64 · Ryzen 7 5700X · 32 GB · RTX 4060 8 GB (assume 1.5–2.5 GB already used by
DWM/browser/IDE) · AirPods Pro over HFP (primary) · Plantronics Blackwire 3220 USB (secondary).

---

## D-01 Base: fork Handy v0.10.3 — DECIDED

Imported `cjpais/Handy` `main` @ `da0efb5e` (v0.10.3 + RPM signing fix) with full history so
`git merge upstream/main` works. No blocker found: Handy already ships Windows Tauri 2 builds,
`transcribe-cpp` 0.6.0 (GGUF/ggml, Vulkan on Windows x64), a crash-isolated inference worker
process, resumable SHA-256-checked downloads, and a catalog containing every ASR candidate we
need (Cohere Transcribe 2.0 / Nano, Parakeet Unified / TDT v2 / v3, Qwen3-ASR 1.7B, Whisper
Large v3 Turbo). See `docs/HANDY_AUDIT.md`.

## D-02 Code placement: `crates/slopflow-core` + `crates/slopflow-win` + thin `src-tauri/src/slopflow/` — DECIDED

- **Why not everything in `src-tauri/src/slopflow/`**: unit-testing anything inside `src-tauri`
  compiles Tauri + transcribe.cpp/ggml (minutes). A dependency-light core crate tests in
  seconds, enforces "no OS calls in logic", and lets parallel workers build without contending
  for one huge target dir.
- `slopflow-win` holds every Windows API call (`#[cfg(windows)]`, empty elsewhere).
- `src-tauri/src/slopflow/` is glue only; Handy files receive one-line hooks (upstream merges).
- Root `Cargo.toml` is a workspace of `crates/*` that **excludes** `src-tauri`, so Handy's own
  `src-tauri/Cargo.lock` and target dir are untouched. _Verify on Windows_: `bun run tauri build`
  still bundles correctly with the root workspace present (audit marks this unverified).

## D-03 Glue not wired in Phase 0 — DECIDED (temporary)

`src-tauri/src/slopflow/` exists but `lib.rs` has no `mod slopflow;` and `src-tauri/Cargo.toml`
has no path deps yet. Reason: the cloud VM cannot build the Windows app, and the first native
MSVC build should verify pure upstream + rebrand. Wiring is work package P1-0.

## D-04 Rebrand scope — DECIDED

Changed for no-collision with an installed Handy:

- `tauri.conf.json`: `productName` → `SlopFlow`, `identifier` → `com.slopflow.app` (drives
  single-instance mutex/pipe, autostart Run value, WebView2 data dir, NSIS registry keys).
  Tauri requires reverse-domain identifiers, so `%APPDATA%\SlopFlow` is achieved via D-05, not the identifier.
- Updater: endpoint → `DacCram/SlopFlow` releases, `createUpdaterArtifacts: false` (no signing
  key exists; `true` makes local `tauri build` fail), update checks **default off** (privacy: zero
  network traffic unless opted in). Handy's updater pubkey is left in place only so the plugin
  initialises; it can never validate a SlopFlow release, so no update can install until you
  generate your own key (`bun tauri signer generate`) and replace it.
- Removed Handy's Azure `signCommand` (would fail every local build).
- Portable marker string → `SlopFlow Portable Mode` (portable.rs + NSIS).
- Window title + tray tooltip → `SlopFlow`.
  Kept deliberately: Cargo package `handy` / lib `handy_app_lib` (renaming touches `main.rs`, CI
  paths, nix and the worker re-launch path — do it after the first green native build, WP P0-R),
  `HANDY_*` env knobs, and third-party names (`handy-keys`, `handy-recorder`,
  `@handy-computer/models`, `blob.handy.computer`, forks). Cosmetic i18n/logo pass deferred.

## D-05 Storage paths — DECIDED

`src-tauri/src/portable.rs` (the single upstream path resolver) now returns on Windows:
`%LOCALAPPDATA%\SlopFlow` for app data (models, history.db, recordings, learning DB, clips,
LLM runtime, trainer venv) and logs (`…\logs`); `%APPDATA%\SlopFlow\settings_store.json` for
settings. Roaming profile stays small (no GB models in Roaming). Portable mode unchanged
(`Data\` beside the exe). Falls back to Tauri's identifier dirs if the env vars are missing.

## D-06 Frozen contracts v1 — DECIDED

`crates/slopflow-core/src/contracts.rs`: camelCase JSON, `{"kind": …}`-tagged data enums, all
state machines take time as input. Shared by core, win layer, glue and (planned)
`src/slopflow/types.ts`. Version constant `CONTRACT_VERSION = 1`.

## D-07 SlopFlow settings in their own file — DECIDED

`slopflow.json` (`SlopFlowSettings`) instead of a nested field in Handy's `AppSettings`.
Tradeoff: two settings stores, but zero merge conflicts in Handy's 2,000-line `settings.rs` and no
`bindings.ts` regeneration for every SlopFlow field. The audit's alternative (one nested
`slopflow` field) remains possible if the UI benefits from a single store.

## D-08 Push-to-talk: dedicated `slopflow-win::keyboard` hook owns Caps Lock — DECIDED (LED check PENDING-HW)

Audit finding: `handy-keys` 0.3.5 already runs a blocking `WH_KEYBOARD_LL` hook and accepts a
bare `capslock` binding (swallows down+up, de-duplicates auto-repeat). Missing vs. our spec:
Shift+Caps escape hatch, double-tap toggle, stuck-key watchdog, short-tap (<180 ms) silent
cancel, explicit LED verification.

Measured on the target PC (2026-12-18, probe in `C:\dev\slopflow-bench\probe`, a
`WH_KEYBOARD_LL` hook that swallows VK_CAPITAL vs. one that passes it through):

| Hook verdict | `GetAsyncKeyState(VK_CAPITAL)` while held | Raw Input `WM_INPUT` events | Caps toggle state changed |
| ------------ | ----------------------------------------- | --------------------------- | ------------------------- |
| swallow      | never "down"                              | 0                           | no                        |
| pass through | "down"                                    | 2                           | yes                       |

So once a low-level hook swallows the key, neither `GetAsyncKeyState` nor Raw Input can see
it: a watchdog built on either is blind. `handy-keys` also hides auto-repeat from its
callers and its modifier matching is exact, so a key-up after Shift is pressed mid-hold is
reported against a different binding.

**Decision:** `slopflow-win::keyboard::KeyboardHook` is the single Caps Lock hook and drives
`slopflow_core::ptt::PttMachine`. `handy-keys` keeps every other binding; SlopFlow never binds
`capslock` in `handy-keys`. Shift+Caps is passed through untouched (Windows toggles Caps Lock
normally). The stuck-key watchdog uses the hook's own auto-repeat stream: while Caps is held
Windows repeats key-downs at `SPI_GETKEYBOARDDELAY`/`SPI_GETKEYBOARDSPEED`, so the watchdog
arms only after a repeat has been seen in the current hold and synthesizes a release when
repeats stop for longer than delay + margin; before the first repeat it relies on key-up and
`max_hold_ms`. A `GetAsyncKeyState` "down" reading while we believe the hook swallows the key
means the hook was silently removed (Windows drops hooks that exceed `LowLevelHooksTimeout`)
and triggers a reinstall. Still to verify on device: Caps LED never toggles while dictating,
Shift+Caps toggles real Caps Lock, Win+L mid-hold cancels.

## D-09 Audio pipeline for AirPods HFP — DECIDED design, PENDING-HW tuning

- Windows has **no** HFP handling upstream (`take_headset` is macOS-only); stream opens per
  dictation unless `lazy_stream_close` (hard-coded 30 s). SlopFlow adds Smart Session Hold
  (default, 20 s grace, configurable 15–30 s) and Instant Release with first-non-zero-PCM
  detection → overlay "Connecting AirPods mic…" vs "Listening".
- Pre-roll ring buffer 450 ms (AirPods) / 400 ms (wired) while warm.
- Conditioning chain: DC removal → 75 Hz HPF → speech-gated loudness normalisation to −20 dBFS
  (≤ +24 dB) with soft compression → −1 dBFS limiter. **No extra denoise by default on AirPods**
  (double suppression erases quiet consonants) — A/B in benchmarks.
- VAD defaults: threshold 0.25 / neg 0.15, pre-pad 320 ms, hangover 550 ms, silence rejection
  below −60 dBFS. All PROVISIONAL until the quiet/mumble benchmark (BENCHMARKS §3) runs.
- HFP cold-open latency (400–1500 ms) must be measured on the real AirPods (BENCHMARKS §4).

## D-10 Model defaults — PROVISIONAL (from published data only)

Based on Handy's catalog (FLEURS English WER, Ryzen 4750U speeds — _not_ our hardware, _not_
quiet/mumbled audio):

- Balanced ASR: `parakeet-unified-en-0.6b` (3.99 % WER, fastest-accurate English model, ~0.7 GB Q8).
  Challenger: `cohere-transcribe-2.0-nano` (4.05 %, faster; always pass `language="en"`).
- Max Quality ASR: `cohere-transcribe-2.0` (3.27 %, 2.1 B) vs `Qwen3-ASR-1.7B` Q8_0 (3.23 %, slower);
  `whisper-large-v3-turbo` kept as a mumble-robustness challenger.
- Gaming (CPU): `parakeet-tdt-0.6b-v2` (CPU-friendly; must measure 5700X latency).
- Cleanup LLM: compact tier Qwen3-0.6B/1.7B-class (`temp=0`, thinking off); quality tier
  `Ministral-3-3B-Parakeet-formatter`. Not benchmarked yet.
  **Rule:** do not hard-lock any default until BENCHMARKS §2–§3 are filled on the target machine.

## D-11 Cleanup LLM runtime: supervised loopback `llama-server` — DECIDED design

Separate child process on `127.0.0.1` (random port, per-run API key), idle-unload by stopping the
process (guaranteed VRAM release), speculative decoding flags verified against the shipped
binary's `--help` before enabling. Keeps GPU faults out of the tray process (same isolation
principle as Handy's ASR worker). Binaries: pinned llama.cpp GitHub release (CUDA 12 + Vulkan
builds), SHA-256 verified, user-triggered download. Handy's `llm_client.rs` stays the HTTP
transport.

## D-12 Validator before every paste — DECIDED

LLM output is rejected (→ deterministic text, reason logged) on invented numbers/proper nouns,
flipped negations, repetition loops, prompt leakage, chatbot replies, or length drift > 40 %.

## D-13 Paste hardening — DECIDED design

Default to Handy's `reliable_paste` path (delayed-render clipboard **with** the three Win+V/cloud
exclusion formats and snapshot/restore — off by default upstream) and add press-time HWND
re-verification, password/elevated withholding (toast + Paste/Copy Last Transcript).

## D-14 Learning store separate from Handy history — DECIDED

`%LOCALAPPDATA%\SlopFlow\slopflow.db` keyed by Handy history id; Handy's `history.db` untouched.

## D-15 Linux→Windows cross-compilation abandoned — DECIDED

Attempted in the cloud session (MinGW + SPIR-V headers + Vulkan for a Linux build of the full app);
aborted at the user's direction — wrong host, slow, and not representative. All Windows builds,
GPU (CUDA vs Vulkan vs CPU) benchmarks and AirPods tests happen natively on the target PC.
Only the portable `crates/slopflow-core` tests were run in the cloud VM.

## D-16 Deep-loop training — PENDING-HW

Priority 1: QLoRA on the cleanup LLM (8 GB VRAM fits 0.6–4 B with 4-bit base), export merged GGUF.
Priority 2: ASR adaptation only where the runtime supports it; `transcribe-cpp` GGUF LoRA support is
unverified — if absent, document and keep ASR personalisation to the fast loop (few-shot +
confusion store). Mandatory 15–20 % hold-out regression gate with 1-click rollback.

## D-17 SlopFlow pages keep English copy in `src/slopflow/copy.ts` — DECIDED

The SlopFlow-only pages (settings, diagnostics, history & learning, app profiles) take their text
from `src/slopflow/copy.ts` as English literals, not from the 28 locale files. They are personal
tooling for one English-speaking user, the strings change often, and machine-translating them into
27 languages would add noise without readers. Handy's own UI stays fully translated, and every
Handy string that said "Handy" now says "SlopFlow" in all locales (P3-C). If the SlopFlow pages are
ever shared, move `copy.ts` into `translation.json` under `slopflow.*` and run
`bun run check:translations`.

## D-18 The quality mode owns the ASR model; the cleanup LLM is pre-warmed at key press — DECIDED

`src-tauri/src/slopflow/modes.rs` resolves the plan (`core::modes::resolve`) at start-up, on every
settings save and on auto-Gaming transitions, and makes Handy's `selected_model` and
`transcribe_accelerator` match it. If the plan's model isn't downloaded yet, it starts Handy's
download and keeps the current model until the download finishes. Choosing a model on Handy's
Models page therefore lasts only until the next plan change; pick ASR models per mode in
`slopflow.json` (`quality.balancedAsr`/`maxAsr`/`gamingAsr`).

The cleanup `llama-server` starts when Polished is the effective level at key press, so it loads while
the user talks (S1-mini loads in ~1 s). A dictation waits at most 1.5 s for a server that is still
loading, then uses deterministic cleanup. The server is stopped after `llmIdleUnloadS` (600 s), when
the plan drops it (Gaming) and, through a kill-on-close job object, whenever SlopFlow exits.

## D-19 The runtime cleanup prompt is the benchmarked "slopflow" prompt — DECIDED

The cleanup models were ranked (BENCHMARKS §5) on one shared prompt: a strict system prompt, the
glossary as its last rule, three fixed example turns, and the transcript inside `<transcript>` tags.
`core::cleanup::prompt::build` now sends exactly that (`DEFAULT_SHOTS`, `wrap_transcript`), then the
learned few-shots, so the measured trap, false-flip and hallucination rates apply to what the app
sends. App category and caret context are extra system lines the bench did not test. The trainer
builds its examples the same way; Rust tests fail if `trainer/slopflow_trainer/prompt.txt` or the
trainer's shots drift from the runtime ones. `max_seq_len` is 1024 so the shots never cut off the
answer.
