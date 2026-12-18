# SlopFlow — Benchmarks

**Status:** §2 (ASR latency/VRAM), §3 (ASR accuracy on simulated Bluetooth audio) and §5 (cleanup
LLM) are measured on the target hardware. Still open: the real-AirPods columns and VAD sweep in §3,
§4 (AirPods handshake) and §6 (end to end), which need the device and recordings. Section 1 is
published data copied from Handy's catalog (clean FLEURS speech, Ryzen 4750U) and is **not** our
measurement.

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

## 2. ASR latency / VRAM on target hardware (MEASURED 2026-12-18, P0-A)

Phase 0 release build (commit `c1354f2`), `transcribe-cpp` 0.6.0, NVIDIA driver 621.47, catalogue
Q8_0 GGUFs (SHA-256 verified). Method: portable copy of the app, `--transcribe-file ... --repeat N
--json`; 20 timed runs after 2 warm-ups (4 timed for the heavy models on CPU). p50/p95 = transcribe
call wall time in **seconds**, excluding model load. VRAM = median system-wide `nvidia-smi
memory.used` while the 10 s clip is transcribed, minus the pre-launch baseline. RAM = peak RSS of the
process tree. The harness waited for the machine to be idle before every timed row. Raw data:
`docs/bench-results/asr-latency.json`.

| Model                      | Backend     | Load s | 3 s p50 | 10 s p50 | 10 s p95 | 30 s p50 | Resident VRAM MB | RAM MB | Notes                     |
| -------------------------- | ----------- | ------ | ------- | -------- | -------- | -------- | ---------------- | ------ | ------------------------- |
| parakeet-unified-en-0.6b   | Vulkan      | 1.39   | 0.05    | 0.09     | 0.15     | 0.18     | 767              | 371    | n=20 timed; bound=Vulkan0 |
| parakeet-unified-en-0.6b   | CPU (5700X) | 0.34   | 0.23    | 0.73     | 0.76     | 2.24     | n/a (CPU)        | 1120   | n=20 timed; bound=CPU     |
| cohere-transcribe-2.0-nano | Vulkan      | 1.05   | 0.04    | 0.09     | 0.10     | 0.26     | 612              | 189    | n=20 timed; bound=Vulkan0 |
| cohere-transcribe-2.0-nano | CPU (5700X) | 0.08   | 0.16    | 0.49     | 0.52     | 1.55     | n/a (CPU)        | 632    | n=20 timed; bound=CPU     |
| cohere-transcribe-2.0      | Vulkan      | 2.37   | 0.08    | 0.17     | 0.18     | 0.47     | 2387             | 214    | n=20 timed; bound=Vulkan0 |
| cohere-transcribe-2.0      | CPU (5700X) | 0.21   | 0.54    | 1.86     | 1.89     | 5.87     | n/a (CPU)        | 2384   | n=4 timed; bound=CPU      |
| Qwen3-ASR-1.7B             | Vulkan      | 2.23   | 0.11    | 0.35     | 0.36     | 1.07     | 2528             | 230    | n=20 timed; bound=Vulkan0 |
| Qwen3-ASR-1.7B             | CPU (5700X) | 0.28   | 1.13    | 3.49     | 3.61     | 10.62    | n/a (CPU)        | 2574   | n=4 timed; bound=CPU      |
| whisper-large-v3-turbo     | Vulkan      | 1.02   | 0.18    | 0.26     | 0.39     | 0.53     | 1050             | 190    | n=20 timed; bound=Vulkan0 |
| whisper-large-v3-turbo     | CPU (5700X) | 0.12   | 6.89    | 7.35     | 7.45     | 14.55    | n/a (CPU)        | 1002   | n=4 timed; bound=CPU      |
| parakeet-tdt-0.6b-v2       | Vulkan      | 0.86   | 0.06    | 0.09     | 0.09     | 0.14     | 753              | 148    | n=20 timed; bound=Vulkan0 |
| parakeet-tdt-0.6b-v2       | CPU (5700X) | 0.24   | 0.21    | 0.64     | 0.70     | 1.87     | n/a (CPU)        | 1119   | n=20 timed; bound=CPU     |
| parakeet-tdt-0.6b-v3       | Vulkan      | 0.97   | 0.07    | 0.09     | 0.09     | 0.24     | 382              | 185    | n=20 timed; bound=Vulkan0 |
| parakeet-tdt-0.6b-v3       | CPU (5700X) | 0.26   | 0.23    | 0.60     | 0.63     | 1.84     | n/a (CPU)        | 1163   | n=20 timed; bound=CPU     |

- **Vulkan on the RTX 4060 is fast enough for every model:** a 10 s clip takes 0.09 s (Parakeet,
  Cohere nano) to 0.35 s (Qwen3-ASR). Release-to-text is dominated by everything around the model.
- **CPU (Gaming):** Parakeet Unified 0.73 s per 10 s clip, Parakeet TDT 0.60–0.64 s, Cohere nano
  0.49 s. Cohere 2.0 (1.86 s), Qwen3-ASR (3.49 s) and Whisper turbo (7.35 s) are too slow on CPU.
- **CUDA rows: blocked** (no CUDA toolkit / `nvcc`; the app is built with Vulkan only). Not needed:
  Vulkan already transcribes 10 s in under 0.1 s.
- The Parakeet Unified Vulkan row may have overlapped a short crate test run (its 1.39 s load is the
  highest of the small models); its transcription times are in line with the others.

## 3. Quiet / mumbled / HFP accuracy (MEASURED 2026-12-18 on simulated audio, P0-A)

Corpus (built by `scripts/bench/asr/build_corpus.py`, seed 20260101):

- **A. Real AirPods Pro dictations: still needed.** Record 50 or more through SlopFlow with raw audio
  retention on, hand-verify the transcripts, and include quiet, mumbled and trailing-off speech plus
  the dictionary terms (Slopcards, Slopnotes, SlopView, OpenView, Henley, PwC, AC113, AC116, LW1LBS).
- **B. Simulated (measured below):** LibriSpeech test-clean (100 utterances clean, the first 50 under
  each degradation) degraded into 16 kHz mSBC-like (7.5 kHz band), 8 kHz CVSD-like (300–3400 Hz), quiet
  speech at −35 dBFS, mumble (−6 dB/oct tilt above 2 kHz, 0.85× level), 1–3 % packet loss in 7.5 ms
  frames and 5 dB SNR; utterances are joined into ≤ 28 s blocks. Entity clips are **synthetic**
  (Windows SAPI voices). Six silence/static clips (digital silence, −60 dBFS hiss, Bluetooth-like
  crackle): any text output counts as a hallucination.

Metrics: corpus-level WER % after lowercasing and punctuation stripping; entity recall; silence
hallucination; **dropouts** = blocks where the model returned under 75 % of the reference words.
Vulkan, one pass, raw model on degraded audio (no SlopFlow conditioning). Raw data and every
hypothesis: `docs/bench-results/asr-accuracy.json`.

| Model                      | mSBC WER | CVSD WER | Quiet WER | Mumble WER | Entity recall (synthetic) | Silence halluc. | Dropouts        |
| -------------------------- | -------- | -------- | --------- | ---------- | ------------------------- | --------------- | --------------- |
| parakeet-unified-en-0.6b   | 1.9      | 2.0      | 1.9       | 1.6        | 60% all / 61% clean       | 0/6 (0%)        | 0/169           |
| cohere-transcribe-2.0-nano | 2.5      | 2.6      | 2.6       | 2.6        | 65% all / 65% clean       | 2/6 (33%)       | 0/169           |
| cohere-transcribe-2.0      | 2.0      | 2.5      | 2.0       | 2.0        | 61% all / 61% clean       | 0/6 (0%)        | 0/169           |
| Qwen3-ASR-1.7B             | 2.6      | 2.6      | 2.5       | 2.6        | 62% all / 65% clean       | 6/6 (100%)      | 0/169           |
| whisper-large-v3-turbo     | 2.6      | 2.2      | 3.6       | 3.6        | 66% all / 66% clean       | 3/6 (50%)       | 1/169           |
| parakeet-tdt-0.6b-v2       | 6.5      | 2.2      | 1.9       | 2.0        | 61% all / 61% clean       | 0/6 (0%)        | 2/169 (1 empty) |
| parakeet-tdt-0.6b-v3       | 3.3      | 3.1      | 3.3       | 2.3        | 64% all / 65% clean       | 0/6 (0%)        | 1/169           |

Supplementary WER (%):

| Model                      | clean WER (100) | clean WER (first 50) | packet-loss WER | low-SNR 5 dB WER | entity clean WER (synthetic) | entity mSBC WER | entity CVSD WER | entity quiet WER | entity mumble WER |
| -------------------------- | --------------- | -------------------- | --------------- | ---------------- | ---------------------------- | --------------- | --------------- | ---------------- | ----------------- |
| parakeet-unified-en-0.6b   | 2.1             | 1.9                  | 1.9             | 3.1              | 13.5                         | 13.5            | 13.9            | 13.5             | 13.5              |
| cohere-transcribe-2.0-nano | 2.8             | 2.6                  | 2.6             | 3.7              | 12.2                         | 12.2            | 12.2            | 12.7             | 12.2              |
| cohere-transcribe-2.0      | 1.7             | 1.7                  | 1.7             | 2.8              | 13.5                         | 13.5            | 13.7            | 13.5             | 13.5              |
| Qwen3-ASR-1.7B             | 2.6             | 2.6                  | 2.6             | 4.5              | 12.2                         | 11.8            | 12.7            | 13.1             | 12.2              |
| whisper-large-v3-turbo     | 3.2             | 3.4                  | 5.6             | 4.7              | 11.4                         | 11.4            | 11.6            | 11.4             | 11.4              |
| parakeet-tdt-0.6b-v2       | 9.5             | 4.5                  | 3.1             | 4.2              | 13.5                         | 13.1            | 13.9            | 13.9             | 13.9              |
| parakeet-tdt-0.6b-v3       | 7.0             | 3.3                  | 3.9             | 4.8              | 12.2                         | 11.6            | 12.2            | 12.0             | 12.7              |

Entity recall per term (clean synthetic audio; hits/occurrences):

| Model                      | Slopcards | Slopnotes | SlopView | OpenView | Henley | PwC   | AC113 | AC116 | LW1LBS | overall (clean) | overall (all conditions) |
| -------------------------- | --------- | --------- | -------- | -------- | ------ | ----- | ----- | ----- | ------ | --------------- | ------------------------ |
| parakeet-unified-en-0.6b   | 0/10      | 0/8       | 0/8      | 4/8      | 12/12  | 10/10 | 8/8   | 7/8   | 8/8    | 61%             | 60%                      |
| cohere-transcribe-2.0-nano | 0/10      | 0/8       | 0/8      | 6/8      | 12/12  | 10/10 | 8/8   | 8/8   | 8/8    | 65%             | 65%                      |
| cohere-transcribe-2.0      | 0/10      | 0/8       | 0/8      | 3/8      | 12/12  | 10/10 | 8/8   | 8/8   | 8/8    | 61%             | 61%                      |
| Qwen3-ASR-1.7B             | 0/10      | 0/8       | 2/8      | 4/8      | 12/12  | 10/10 | 8/8   | 8/8   | 8/8    | 65%             | 62%                      |
| whisper-large-v3-turbo     | 0/10      | 0/8       | 2/8      | 5/8      | 12/12  | 10/10 | 8/8   | 8/8   | 8/8    | 66%             | 66%                      |
| parakeet-tdt-0.6b-v2       | 0/10      | 0/8       | 0/8      | 3/8      | 12/12  | 10/10 | 8/8   | 8/8   | 8/8    | 61%             | 61%                      |
| parakeet-tdt-0.6b-v3       | 0/10      | 0/8       | 1/8      | 6/8      | 12/12  | 10/10 | 7/8   | 8/8   | 8/8    | 65%             | 64%                      |

Findings:

- **HFP-like audio:** Parakeet Unified is best or tied on every simulated Bluetooth condition (mSBC
  1.9, CVSD 2.0, quiet 1.9, mumble 1.6). Cohere 2.0 is best on clean (1.7) and 5 dB SNR (2.8) speech.
  Differences under ~0.5 points are a handful of words on this corpus.
- **Dropouts are the worst failure for dictation** (words lost without any sign). Parakeet TDT v2
  returned **nothing** for one 21 s block and half of a 25 s block; TDT v3 lost 30 % of a 23 s block;
  Whisper turbo lost 28 % of a packet-loss block. Parakeet Unified, both Cohere models and Qwen3-ASR
  had none in 169 blocks. This is why TDT v2/v3 look much worse on the 100-utterance clean set.
- **Silence hallucination:** Qwen3-ASR wrote text on all 6 silence clips, Whisper turbo on 3, Cohere
  nano on 2. The Parakeet models and Cohere 2.0 stayed silent. (SlopFlow's VAD gate drops silent takes
  before ASR, but static during a hold still reaches the model.)
- **Dictionary terms:** no model spells Slopcards or Slopnotes, and SlopView at most 2/8, so the
  personal dictionary and the cleanup glossary are required (they are on by default).

Still pending: the **real AirPods** column, conditioning on/off and extra denoise (SlopFlow's
conditioning runs in the live capture path, which `--transcribe-file` bypasses), and the VAD sweep
below. All need the real-recordings corpus (A).

VAD sweep on corpus A (pending). Measure clipped trailing words and false triggers on static.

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

### 5b. The app's cleanup path, validator included (MEASURED 2026-12-18)

`cargo run --release -p slopflow-core --example cleanup_probe` runs each corpus item through what
the app does for Polished cleanup: spoken commands, the seeded dictionary, the runtime prompt
(D-19), the model, the production validator and the deterministic fallback.
`scripts/bench/llm/score_app_path.py` scores the **pasted** text with the §5 metrics. Same 147-item
synthetic corpus, CUDA build, `machine busy` (a native build was compiling), so latencies are upper
bounds. Raw results: `docs/bench-results/llm-app-path-*.jsonl`.

| Model                      | LLM text pasted | Trap answers pasted | Hallucination | False flips | Content edits/100 words | Exact match | p50 / p95 ms |
| -------------------------- | --------------- | ------------------- | ------------- | ----------- | ----------------------- | ----------- | ------------ |
| S1-mini Q4_K_M (Balanced)  | 147/147         | 0 %                 | 0 %           | 0 %         | 5.7                     | 53.1 %      | 43 / 113     |
| Qwen3-4B-2507 Q4_K_M (Max) | 143/147         | 0 %                 | 0 %           | 0 %         | 7.7                     | 64.6 %      | 140 / 379    |

- Before the validator fix (same day), S1-mini's text was pasted for only 124/147 items: the
  validator rejected resolved self-corrections ("Tuesday, no wait, Wednesday"), spoken numbers
  ("the sixth", "twelve hundred", "two point four million") and spoken email addresses/URLs, and
  pasted the plainer deterministic text instead (13.2 content edits/100 words).
- Qwen3-4B's four fallbacks were all real catches: two obeyed trap instructions, one phone number
  with a wrong digit, and one 1.2 s timeout on a long paragraph.
- Model load: S1-mini 0.9 s warm (14 s on a cold disk cache), Qwen3-4B 11 s cold.

## 6. End-to-end modes (TO MEASURE on the device): the definition-of-done table

Measure a 10 s dictation from key release to paste.

| Mode         | ASR                               | Cleanup                       | Resident VRAM MB (target) | Release-to-paste p50/p95 ms (target) | Measured VRAM | Measured p50/p95 | Mumble WER | Edits/100 words |
| ------------ | --------------------------------- | ----------------------------- | ------------------------- | ------------------------------------ | ------------- | ---------------- | ---------- | --------------- |
| Balanced     | parakeet-unified-en-0.6b (Vulkan) | S1-mini Q4_K_M                | ≤ 3000 (est. 1717)        | ≤ 500 raw / ≤ 850 cleaned            |               |                  |            |                 |
| Max Quality  | cohere-transcribe-2.0 (Vulkan)    | Qwen3-4B-Instruct-2507 Q4_K_M | 4500–6000 (est. 5527)     | ≤ 1500                               |               |                  |            |                 |
| Gaming (CPU) | parakeet-unified-en-0.6b on 5700X | deterministic                 | ~0                        | measure (ASR alone 0.73 s / 10 s)    |               |                  |            |                 |

Estimates are the §2 and §5 resident VRAM of the two models added together.

## How to reproduce

Run from a terminal outside the Claude app's MSIX sandbox (see `docs/PROGRESS.md`, Environment).

```powershell
# §2–§3 ASR (models, corpus and a portable app copy under C:\dev\slopflow-bench\asr)
.\scripts\bench\asr\run.ps1 -Binary C:\dev\SlopFlow\src-tauri\target\release\slopflow.exe
# §5 cleanup LLM (llama.cpp builds and GGUFs under C:\dev\slopflow-bench\llm)
powershell -File scripts\bench\llm\run.ps1
```

Each results file records the commit, driver, `transcribe-cpp`/llama.cpp version and backend. See
`scripts/bench/asr/README.md` and `scripts/bench/llm/README.md` for parameters.
