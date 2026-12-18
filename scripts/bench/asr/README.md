# ASR benchmark harness (P0-A)

One command regenerates BENCHMARKS sections 2 (latency / VRAM / RAM) and 3 (accuracy):

```powershell
.\scripts\bench\asr\run.ps1 -Binary C:\dev\SlopFlow\src-tauri\target\release\slopflow.exe
.\scripts\bench\asr\run.ps1 -Binary ...\target\debug\slopflow.exe -Quick   # smoke test (debug ggml is far too slow to time)
```

Params: `-Binary`, `-Models a,b,c`, `-Backends vulkan,cpu,cuda`, `-Quick`, `-Force` (ignore cached results),
`-SkipLatency`, `-SkipAccuracy`. Outputs (committed): `docs/bench-results/asr-latency.json`,
`asr-accuracy.json`, `asr-tables.md` (`-quick` suffix for `-Quick` runs).

## How it works

- Drives the app's own headless CLI: `slopflow.exe --transcribe-file <wav> --model <id> [--device-index N] --repeat N --json`
  (no separate ggml build). Vulkan = `--device-index` of the RTX 4060 from `--list-devices`;
  CPU = persisted setting `transcribe_accelerator = "cpu"` (strict CPU). Each row records the CLI's `bound_backend`.
- Runs from a **portable copy** (`C:\dev\slopflow-bench\asr\app\`, `portable` marker, data in `app\Data\`) so the real
  SlopFlow settings are never touched. The harness writes `Data\settings_store.json` with `selected_language = "en"`
  (Cohere never runs on auto), `model_unload_timeout = "never"`, filler-word removal off, no custom words.
- Models: catalog Q8_0 GGUF at the catalog's pinned revision from huggingface.co, SHA-256 verified against
  `src-tauri/src/catalog/catalog.json` (`fetch_models.py`), hard-linked into `app\Data\models\`.
- Latency: 3/10/30 s clean LibriSpeech clips, `--repeat 22` (2 warm-up dropped, 20 timed). CPU runs of the heavy models
  (Qwen3-ASR, cohere 2.0, whisper-large-v3-turbo) use `--repeat 6` (4 timed); `n_timed` is recorded per row.
  VRAM = median `nvidia-smi memory.used` over the 2nd half of the 10 s-clip process minus the pre-launch baseline
  (system-wide number, so other GPU users add noise). RAM = peak summed RSS of the process tree (the
  `--transcribe-worker` child holds the model). Before timed runs the harness waits (60 s polls, max 120 min) for
  `cargo/rustc/cl/link/MSBuild/cmake` to go idle; otherwise rows are flagged `machine busy`.
- Accuracy: Vulkan, `--repeat 1`. The CLI takes one WAV per process, so utterances are degraded individually and joined
  with 0.5 s digital-silence gaps into <=28 s blocks; WER is corpus-level over blocks.
- CUDA rows are emitted as `blocked: CUDA toolkit (nvcc) not installed`. Conditioning on/off, extra denoise, VAD sweep and
  real AirPods columns are `pending` (SlopFlow conditioning is P1-B; needs recordings).

## Corpus (built by `build_corpus.py` into `C:\dev\slopflow-bench\asr\corpus`; seed 20260101)

| Set                         | Source                                                                                                                                                                                                                   | Notes                                                                                                                                                                                                                                                                 |
| --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Real speech                 | LibriSpeech `test-clean` (https://www.openslr.org/resources/12/test-clean.tar.gz, 346,663,984 bytes, SHA-256 `39fde525e59672dc6d1551919b1478f724438a95aa55f874b576be21967e6c23`, MD5 `32fa31d27d2e1cad72775fee3f4849a9`) | 100 utterances 2-10 s; ids + refs in `scripts/bench/corpus/librispeech_subset.tsv`. Clean on all 100, degraded conditions on the first 50 (plus a `clean50` set for paired comparison).                                                                               |
| Entity clips                | **SYNTHETIC**: Windows SAPI voices (Hazel en-GB, Zira en-US) via `synth_sapi.ps1`                                                                                                                                        | 24 sentences x 2 voices = 48 clips containing Slopcards, Slopnotes, SlopView, OpenView, Henley, PwC, AC113, AC116, LW1LBS (`scripts/bench/corpus/entity_sentences.json`).                                                                                             |
| Degradations (`degrade.py`) | applied per utterance                                                                                                                                                                                                    | mSBC-like (7.5 kHz low-pass), CVSD-like (300-3400 Hz band-pass via 8 kHz), quiet (-35 dBFS speech RMS), mumble (-6 dB/oct above 2 kHz, 0.85x), packet loss (1-3 % of 7.5 ms frames zeroed), low-SNR (pink noise at 5 dB SNR). These are simulations, not real codecs. |
| Silence                     | generated                                                                                                                                                                                                                | digital silence, -60 dBFS hiss, Bluetooth-like crackle; 5 s and 10 s each. Any text output = hallucination.                                                                                                                                                           |

Metrics (`metrics.py`): WER after lowercasing and stripping punctuation (hyphens split; numbers/entities compared as written, so a model that
prints digits for a spelled-out reference is penalised); entity recall = recovered / occurrences in references with exact spelling, case-insensitive.

Python deps live in `C:\dev\slopflow-bench\asr\venv` (numpy, scipy, soundfile, jiwer, psutil, requests; PyPI only).
Results are cached per binary under `C:\dev\slopflow-bench\asr\results\` so an interrupted run resumes; use `-Force` to redo.
