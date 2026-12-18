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
- Updater: endpoint → `DacCram/SlopFlow` releases. Superseded by D-20: SlopFlow's own key,
  update checks on, `createUpdaterArtifacts` turned on only by `scripts/release.ps1`.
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

## D-10 Model defaults — DECIDED (measured on the target PC; revisit with real AirPods audio)

**Cleanup LLM (BENCHMARKS §5, measured 2026-12-18):** SlopFlow builds its own prompt (glossary,
learned few-shots, caret context), so models are ranked on the "slopflow" prompt; the ranking puts
trap answers (chatbot replies pasted into the user's app) first, then false flips, then hallucination.

- **Balanced:** `S1-mini` Q4_K_M (superwhisper/s1-mini-GGUF): 0 % traps, 2.0 % false flips, 3.4 %
  hallucination, 6.9 content edits/100 words, p50 41 ms, 0.94 GB. Licence "other": downloaded on
  demand for personal use, never bundled; review the terms before redistributing.
  Runner-up: `MunrelScribe-Nano-en` with its **native** prompt (0 traps, 0 false flips, 1.4 %
  hallucination) — needs a native-prompt mode without glossary/few-shots; revisit with real data.
- **Max Quality:** `Qwen3-4B-Instruct-2507` Q4_K_M (Apache-2.0): lowest hallucination (1.4 %),
  0 false flips, 10 % traps (caught by the validator's chatbot-reply check), p50 132 ms, 3.1 GB.
  `Ministral-3-3B-Parakeet-formatter` answered 15 % of traps with our prompt.
- **Gaming:** no LLM (deterministic cleanup).
- **Runtime:** llama.cpp `b13435` official Windows **CUDA 12.4** build (+ cudart), Vulkan build as
  fallback; CUDA was equal or faster on every model with much shorter p95 tails. Binaries and GGUFs
  are fetched from the URLs and SHA-256 in `scripts/bench/llm/manifest.json`.
- **Speculative decoding off by default:** no gain at dictation length (−10 % to +86 % p50).
- Qwen3-0.6B/1.7B are rejected as defaults (20 % trap answers).

**ASR (BENCHMARKS §2–§3, measured 2026-12-18 on simulated Bluetooth audio):** ranked by dropouts
(silently lost words) first, then silence hallucination, then WER on the HFP-like conditions.

- **Balanced:** `parakeet-unified-en-0.6b` on Vulkan: best or tied WER on every simulated HFP
  condition, no dropouts, no silence hallucination, 0.09 s per 10 s clip, 767 MB (+ S1-mini ≈ 1.7 GB).
- **Max Quality:** `cohere-transcribe-2.0` on Vulkan: best clean (1.7) and 5 dB SNR (2.8) WER, no
  dropouts or silence hallucination, 0.17 s per 10 s clip, 2.39 GB (+ Qwen3-4B ≈ 5.5 GB, inside the
  6 GB cap). On HFP-like audio it only ties Parakeet Unified, so its gain on AirPods is unproven until
  the real corpus is measured.
- **Gaming (CPU):** `parakeet-unified-en-0.6b` on the 5700X: 0.73 s per 10 s clip, 1.1 GB RAM, and the
  same file as Balanced (no extra download).
- Rejected: `parakeet-tdt-0.6b-v2`/`-v3` (dropouts on 20–25 s blocks, v2 once returned nothing),
  `Qwen3-ASR-1.7B` (text on 6/6 silence clips, 3.5 s per 10 s on CPU), `whisper-large-v3-turbo`
  (a dropout, 3/6 silence hallucinations, 7.4 s on CPU). `cohere-transcribe-2.0-nano` stays the
  challenger (fastest on CPU at 0.49 s, but 2/6 silence hallucinations); always `language="en"`.
- CUDA ASR is not needed (Vulkan is under 0.1 s per 10 s clip) and stays unmeasured (no `nvcc`).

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

The checks must not reject the edits cleanup exists for (BENCHMARKS §5b): numbers the raw text
spells out (ordinals, "twelve hundred", "two point four million", "oh seven double oh") count as
present; a "no" that marks a self-correction ("no wait", "45 dollars no 55") is not a negation;
and the shorter length a resolved self-correction or a spoken address ("john dot smith at example
dot com") produces is not drift. Each exception has tests showing the original catch still fires.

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

## D-20 Personal-use defaults (2026-12-18) — DECIDED (user)

SlopFlow has one user, so it is tuned for that user rather than configurable for many.

- **English only.** Handy's `selected_language` is pinned to `en` at every start: "auto" let
  multilingual models (Cohere) turn short, quiet clips into Chinese.
- **Max Quality by default.** Parakeet-unified streams the live preview (Live overlay), Cohere
  Transcribe 2.0 re-transcribes the whole recording after release in its own worker
  (`slopflow/refine.rs`), Qwen3-4B polishes. The live text stands whenever the refine pass is
  missing, busy, failing or over its time budget (2.5 s + 150 ms per second of audio). Planned
  VRAM 767 + 2387 + 3140 MiB, within the new 6500 MiB cap.
- **Instant start.** The ASR model never unloads for idleness. AirPods mic modes (user's choice,
  first is default): kept warm for 3 minutes after a dictation; always open; or Blackwire for
  dictation with the AirPods kept for listening. Keyboard injection starts at launch.
- **Paste never loses text.** The transcript stays on the clipboard; a withheld or failed paste
  copies it; focus moving mid-dictation pastes where focus now is. Only password fields block.
- **Every recording is kept** (retention 0) as the personal test and tuning corpus; password
  fields, private windows and excluded apps stay out of history as before.
- **One-click updates.** Releases are signed with SlopFlow's own minisign key (private half in
  `C:\dev\slopflow-bench\keys`, never committed) by `scripts/release.ps1`, which publishes the
  installer, its `.sig` and `latest.json`. Update checks are on; the only request is GitHub's
  `latest.json` for this repo. CI keeps `createUpdaterArtifacts: false` and needs no key.
- Existing `slopflow.json` files move to these defaults once (`settings_rev` 2).
