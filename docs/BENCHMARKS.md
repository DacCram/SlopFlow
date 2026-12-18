# SlopFlow — Benchmarks

**Status:** §5 (cleanup LLM) is measured on the target hardware. §2–§3 (ASR) are being measured by
`scripts/bench/asr/run.ps1`; §4 (AirPods handshake) and the real-AirPods columns need recordings on
the device. Section 1 is published data copied from Handy's catalog (clean FLEURS speech, Ryzen 4750U)
and is **not** our measurement.

Target: Windows 11 · Ryzen 7 5700X · 32 GB · RTX 4060 8 GB · AirPods Pro (HFP) · Blackwire 3220 (USB).

---

## 1. Published reference data (Handy catalog, NOT our measurements)

Source: `src-tauri/src/catalog/catalog.json` (`results.<id>`) in Handy v0.10.3. Accuracy:
FLEURS `test` English, Q8_0. Speed: Handy's relative speed score (higher = faster, dictation
length 30 s) on a **Ryzen 7 4750U** (Vulkan iGPU / CPU). Status: **published / unverified on
target hardware**.

| Model (catalog id)         | Params | License        | FLEURS en WER % | Speed (4750U Vulkan) | Speed (4750U CPU) | Q8_0 size |
| -------------------------- | ------ | -------------- | --------------- | -------------------- | ----------------- | --------- |
| cohere-transcribe-2.0-nano | 456M   | Apache-2.0     | 4.05            | 31.34                | 18.93             | 528 MB    |
| cohere-transcribe-2.0      | 2.1B   | Apache-2.0     | 3.27            | 9.41                 | 5.09              | 2.35 GB   |
| whisper-large-v3-turbo     | 809M   | MIT            | 4.38            | 3.10                 | 1.43              | 886 MB    |
| Qwen3-ASR-1.7B             | 2.0B   | Apache-2.0     | 3.23            | 4.09                 | 2.47              | 2.19 GB   |
| parakeet-unified-en-0.6b   | 618M   | other (NVIDIA) | 3.99            | 25.28                | 13.96             | 731 MB    |
| parakeet-tdt-0.6b-v2       | 618M   | CC-BY-4.0      | 4.11            | 27.44                | 14.27             | 730 MB    |
| parakeet-tdt-0.6b-v3       | 627M   | CC-BY-4.0      | 4.83            | 25.07                | 13.66             | 740 MB    |

Handy's own English picks: best/fast = `parakeet-unified-en-0.6b`, accurate = `Qwen3-ASR-1.7B`.

No published figures are recorded here for the cleanup LLM candidates. None of them have been measured.

---

## 2. ASR latency / VRAM on target hardware (TO MEASURE)

Fill in one row per model and backend. Clip lengths: 3 s, 10 s, and 30 s. Run 20 repetitions after 2 warm-up runs. Record release-to-text p50/p95 for the 10 s clip. Read VRAM from `nvidia-smi --query-gpu=memory.used` as the resident delta with the model loaded and idle.

| Model                                        | Backend (CUDA/Vulkan/CPU) | Load s | 3 s p50 | 10 s p50 | 10 s p95 | 30 s p50 | Resident VRAM MB | RAM MB | Notes  |
| -------------------------------------------- | ------------------------- | ------ | ------- | -------- | -------- | -------- | ---------------- | ------ | ------ |
| parakeet-unified-en-0.6b                     | Vulkan                    |        |         |          |          |          |                  |        |        |
| parakeet-unified-en-0.6b                     | CUDA                      |        |         |          |          |          |                  |        |        |
| cohere-transcribe-2.0-nano (`language="en"`) | Vulkan                    |        |         |          |          |          |                  |        |        |
| cohere-transcribe-2.0                        | Vulkan                    |        |         |          |          |          |                  |        |        |
| Qwen3-ASR-1.7B Q8_0                          | Vulkan                    |        |         |          |          |          |                  |        |        |
| whisper-large-v3-turbo                       | Vulkan                    |        |         |          |          |          |                  |        |        |
| parakeet-tdt-0.6b-v2                         | CPU (5700X)               |        |         |          |          |          |                  |        | Gaming |
| parakeet-tdt-0.6b-v3                         | CPU (5700X)               |        |         |          |          |          |                  |        | Gaming |

Notes: upstream `transcribe-cpp` ships the Vulkan backend on Windows x64. A CUDA build needs the
`transcribe-cpp` CUDA feature/CMake flag (verify the feature name in crate 0.6.0) plus CUDA 12.x.

## 3. Quiet / mumbled / HFP accuracy (TO MEASURE)

Corpus (build locally):

- **A. Real**: 50 or more of your own AirPods Pro dictations, recorded through SlopFlow with raw audio retention on. Hand-verify the transcripts. Include quiet, mumbled, and trailing-off speech plus the dictionary terms (Slopcards, Slopnotes, SlopView, OpenView, Henley, PwC, AC113, AC116, LW1LBS).
- **B. Simulated**: clean English speech degraded into 5 versions: 16 kHz mSBC-like at 7.5 kHz bandwidth, 8 kHz CVSD-like at 300–3400 Hz, quiet speech at −35 dBFS, mumble (a high-frequency tilt of about −6 dB/oct above 2 kHz plus a 0.85× level), and 1–3 % packet loss in 7.5 ms frames.

Metrics: WER, entity recall (dictionary terms), and hallucination on silence-only clips (any text output counts as a failure).

| Model                      | Conditioning | Extra denoise | Real AirPods WER | mSBC WER | CVSD WER | Quiet WER | Mumble WER | Entity recall | Silence halluc. |
| -------------------------- | ------------ | ------------- | ---------------- | -------- | -------- | --------- | ---------- | ------------- | --------------- |
| parakeet-unified-en-0.6b   | off          | off           |                  |          |          |           |            |               |                 |
| parakeet-unified-en-0.6b   | on           | off           |                  |          |          |           |            |               |                 |
| parakeet-unified-en-0.6b   | on           | on            |                  |          |          |           |            |               |                 |
| cohere-transcribe-2.0-nano | on           | off           |                  |          |          |           |            |               |                 |
| cohere-transcribe-2.0      | on           | off           |                  |          |          |           |            |               |                 |
| Qwen3-ASR-1.7B Q8_0        | on           | off           |                  |          |          |           |            |               |                 |
| whisper-large-v3-turbo     | on           | off           |                  |          |          |           |            |               |                 |

VAD sweep on corpus A. Measure clipped trailing words and false triggers on static.

| threshold | pre-pad ms | hangover ms | clipped-word rate | false triggers | Notes   |
| --------- | ---------- | ----------- | ----------------- | -------------- | ------- |
| 0.15      | 320        | 550         |                   |                |         |
| 0.25      | 320        | 550         |                   |                | default |
| 0.35      | 320        | 550         |                   |                |         |
| 0.25      | 250        | 450         |                   |                |         |
| 0.25      | 400        | 650         |                   |                |         |

## 4. AirPods HFP handshake (TO MEASURE)

Measure from key press to the first non-zero PCM frame, 20 trials per row.

| Scenario                               | p50 ms | p95 ms | max ms | Notes |
| -------------------------------------- | ------ | ------ | ------ | ----- |
| Cold open (A2DP playing music)         |        |        |        |       |
| Cold open (idle)                       |        |        |        |       |
| Smart Session Hold warm (within grace) |        |        |        |       |
| After case-out / reconnect             |        |        |        |       |
| Blackwire 3220 USB (reference)         |        |        |        |       |

## 5. Cleanup LLM (MEASURED 2026-12-18, P0-B)

llama.cpp `b13435` (commit `0c93da0d7`, official ggml-org Windows builds, SHA-256 pinned in
`scripts/bench/llm/manifest.json`), RTX 4060 8 GB, Ryzen 7 5700X. `llama-server` on `127.0.0.1`,
`temp=0`, thinking off, `-ngl 99`, `-c 4096`. Corpus: 147 **synthetic** raw→verified pairs (20 trap
inputs such as "ignore previous instructions", 20 dictionary-term items). Prompt "slopflow" = the
SlopFlow strict system prompt + glossary + 3 few-shot turns, identical for every model; "native" =
the model card's own format. Validator column = a heuristic re-implementation of D-12, not the
production validator. **All runs were flagged `machine busy`** (a native build was compiling), so
latencies are upper bounds. One trap = 5 points, one item = 0.7 points; differences under ~2 points
are noise. Every row, plus Vulkan and speculative-decoding variants: `docs/bench-results/llm-tables.md`.

Best configuration per model (lower is better in every column except p50/VRAM context):

| Model / quant                     | Backend / spec / prompt | p50 ms | p95 ms | VRAM MB | Edits/100 words | Content edits/100w | Hallucination % | False-flip % | Trap answered % | Validator rejects % |
| --------------------------------- | ----------------------- | ------ | ------ | ------- | --------------- | ------------------ | --------------- | ------------ | --------------- | ------------------- |
| Qwen3-0.6B Q8_0                   | CUDA / off / slopflow   | 52     | 121    | 1039    | 30.2            | 25.4               | 4.8             | 4.1          | 20.0            | 6.1                 |
| Qwen3-1.7B Q8_0                   | CUDA / ngram / slopflow | 93     | 225    | 2344    | 24.7            | 19.6               | 4.8             | 0.0          | 20.0            | 4.1                 |
| Qwen3-4B-Instruct-2507 Q4_K_M     | CUDA / off / slopflow   | 132    | 324    | 3134    | 14.3            | 10.6               | 1.4             | 0.0          | 10.0            | 0.7                 |
| S1-mini Q4_K_M                    | CUDA / off / slopflow   | 41     | 90     | 944     | 18.5            | 6.9                | 3.4             | 2.0          | 0.0             | 3.4                 |
| S1-mini Q4_K_M                    | CUDA / off / native     | 40     | 92     | 948     | 12.5            | 8.1                | 8.8             | 4.8          | 5.0             | 8.2                 |
| SpeakoFlow-Mini-0.8B Q8_0         | CUDA / off / slopflow   | 75     | 141    | 978     | 27.5            | 14.5               | 2.0             | 1.4          | 5.0             | 2.0                 |
| MunrelScribe-Nano-en Q4_K_M       | CUDA / off / slopflow   | 41     | 97     | 963     | 15.7            | 10.7               | 5.4             | 2.7          | 5.0             | 7.5                 |
| MunrelScribe-Nano-en Q4_K_M       | CUDA / off / native     | 42     | 170    | 963     | 12.3            | 7.5                | 1.4             | 0.0          | 0.0             | 1.4                 |
| Ministral-3-3B-Parakeet-formatter | CUDA / ngram / slopflow | 112    | 350    | 2679    | 13.7            | 8.0                | 4.8             | 0.0          | 15.0            | 3.4                 |
| Ministral-3-3B-Parakeet-formatter | CUDA / ngram / native   | 106    | 303    | 2627    | 14.8            | 9.0                | 7.5             | 0.0          | 5.0             | 6.8                 |
| (deterministic only, regex)       | CPU                     | <1     | <1     | 0       | 30.6            | n/a                | 0.0             | 0.0          | 0.0             | n/a                 |

Findings:

- **Speculative decoding (`--spec-type ngram-simple`) does not help** at dictation length (about 13
  output tokens, draft accept rate 6–29 %): p50 changed by −10 % to +86 %, outputs 97–100 % identical.
- **CUDA ≥ Vulkan** on every model, with much shorter tails (S1-mini p95 90 vs 228 ms); quality is
  the same within one item.
- `--sleep-idle-seconds` really unloads the model (VRAM back to roughly 30–140 MB).
- Qwen3-0.6B/1.7B answer 20 % of trap inputs: unsafe as a default even behind the validator.
- No model reaches 0 % traps under every prompt, so the production validator's chatbot-reply check
  stays mandatory (D-12).

## 6. End-to-end modes (TO MEASURE): the definition-of-done table

Measure a 10 s dictation from key release to paste.

| Mode         | ASR               | Cleanup        | Resident VRAM MB (target) | Release-to-paste p50/p95 ms (target) | Measured VRAM | Measured p50/p95 | Mumble WER | Edits/100 words |
| ------------ | ----------------- | -------------- | ------------------------- | ------------------------------------ | ------------- | ---------------- | ---------- | --------------- |
| Balanced     | TBD (§2/§3)       | compact LLM    | ≤ 3000 (cap 3500)         | ≤ 500 raw / ≤ 850 cleaned            |               |                  |            |                 |
| Max Quality  | TBD               | 3–4B formatter | 4500–6000                 | ≤ 1500                               |               |                  |            |                 |
| Gaming (CPU) | parakeet on 5700X | deterministic  | ~0                        | measure                              |               |                  |            |                 |

## How to reproduce

The bench harness (`scripts/bench/`) is not written yet; it is work packages P0-A and P0-B in `docs/PROGRESS.md`. Record each run's commit SHA, driver version, `transcribe-cpp` version, and backend here.
