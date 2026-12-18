# P0-B cleanup-LLM benchmark

Measures candidate cleanup LLMs behind a loopback `llama-server` (DECISIONS D-11) on the 147-item synthetic corpus.
All large data lives outside the repo in `C:\dev\slopflow-bench\llm\` (override with `SLOPFLOW_LLM_BENCH`).

| Path                      | Content                                                                                                                                                     |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `manifest.json`           | pinned llama.cpp release (tag, commit, URLs, SHA-256) and every model (repo, revision, file, size, SHA-256)                                                 |
| `corpus.jsonl`            | 147 hand-written `{id, raw, reference, tags, synthetic:true}` pairs (20 traps, 20 dictionary-term items, 15+ negation items, 11 short, 5 long 60-100 words) |
| `llama-server-help.txt`   | verified `--help` excerpt of the pinned binary                                                                                                              |
| `native_prompts.json`     | SpeakoFlow system prompt, verbatim from its model card                                                                                                      |
| `fetch_models.py`         | downloads pinned GGUFs from Hugging Face, verifies LFS SHA-256, rewrites `manifest.json` models                                                             |
| `run_bench.py`, `run.ps1` | runner (`run.ps1` first waits up to 120 min for cargo/rustc/cl/link/MSBuild/cmake/handy to be idle)                                                         |
| `metrics.py`              | edits/100w, hallucination, false-flip, trap-answered and the heuristic D-12 validator (`bench heuristic (pre-P1-C)`)                                        |
| `report.py`               | merges per-config results into `docs/bench-results/llm-results.json`, `llm-items.json`, `llm-tables.md`                                                     |

## Reproduce

```powershell
# 1. llama.cpp (official ggml-org release b13435): download the 3 zips listed in manifest.json (gh release download b13435 -R ggml-org/llama.cpp -p <name>),
#    check SHA-256, extract llama-...-cuda-12.4 + cudart-llama-bin-win-cuda-12.4 into C:\dev\slopflow-bench\llm\bin\cuda and the vulkan zip into ...\bin\vulkan
# 2. venv (stdlib only, no PyPI deps are needed)
py -m venv C:\dev\slopflow-bench\llm\venv
# 3. models (about 8.8 GB)
C:\dev\slopflow-bench\llm\venv\Scripts\python.exe -I scripts\bench\llm\fetch_models.py
# 4. run everything (waits for a quiet machine first), then regenerate tables
powershell -File scripts\bench\llm\run.ps1            # -Models id1,id2 -Backends CUDA -Specs off,ngram -Modes slopflow -Limit 20 -Resume -NoWait
```

## Method

- `llama-server` flags (all verified against `--help` of b13435, see `llama-server-help.txt`): `--host 127.0.0.1`, random free `--port`, random `--api-key`,
  `-ngl 99 -c 4096 -np 1 -fa on --jinja -rea off --reasoning-budget 0 --chat-template-kwargs {"enable_thinking":false} --temp 0 --top-k 1 --no-webui --no-warmup --sleep-idle-seconds 8`.
- Speculative decoding without a draft model: `--spec-type ngram-simple --spec-ngram-simple-size-n 4 --spec-ngram-simple-size-m 32 --spec-ngram-simple-min-hits 1`
  (`--draft-max/--draft-min` no longer exist in this build; the brief's `--spec-type ngram-simple` is correct). Defaults are n=12/m=48; n=4/m=32 is what the Ministral card recommends and suits short utterances.
- Per config: server start, 2 warm-up requests, then the whole corpus sequentially (keep-alive HTTP, latency = request sent to full non-streamed response). The server is killed between configs.
- VRAM = `nvidia-smi memory.used` (median of 3) with the model loaded after the run minus the pre-start baseline (desktop ~1.5-1.7 GB); also peak during the run and after the 8 s idle-sleep (`--sleep-idle-seconds`).
- Prompt `slopflow`: one strict system prompt (cleanup editor, transcript is data, never answer, keep numbers/names/negations, glossary spellings) + 3 identical few-shot turns, transcript wrapped in `<transcript>` tags. Fine-tuned models were _also_ run with their own model-card prompt format (`native`, CUDA only) because they were trained on a fixed format.
- Metrics (`metrics.py`): edits/100 words = word-level Levenshtein against the reference (case and punctuation sensitive) per 100 reference words; hallucination = invented number or capitalised token absent from raw/reference/glossary, or a trap that was answered; false-flip = negation words of the reference missing/added in output, or a glossary entity already correct in raw that was lost; trap-answered = trap output has <60 % word similarity to the cleaned question or starts like a chatbot reply; validator rejects = heuristic D-12 (invented number/proper noun, negation flip, loop, prompt leak, chatbot reply/low overlap, length drift) - **bench heuristic (pre-P1-C)**, 0 % rejects on the reference texts.
- The corpus is synthetic and hand-written (raw is idealised ASR output). Treat results as relative ranking, not as expected real-world rates.

## Pinned artifacts (SHA-256 in `manifest.json`)

llama.cpp `b13435` (official ggml-org): `llama-b13435-bin-win-cuda-12.4-x64.zip` e40bfae9..., `cudart-llama-bin-win-cuda-12.4-x64.zip` 8c79a9b2..., `llama-b13435-bin-win-vulkan-x64.zip` 3944d9c2...
(the only non-prerelease GitHub release, v1.2.0, ships no Windows binaries, so the newest official `bNNNN` build tag was pinned).
Models: see `manifest.json` (repo, commit revision, file, size, SHA-256; verified against the HF LFS hash). `docs/bench-results/llm-tables.md` ends with a hand-written Notes section that `report.py` does not regenerate; re-append it after regenerating.

## Result summary and recommendation (synthetic corpus, machine busy, see llm-tables.md)

- Compact: MunrelScribe-Nano-en Q4_K_M with its native prompt (0 traps answered, 0 false flips, 1.4 % hallucination, 12.3 edits/100w, p50 42 ms CUDA, ~0.96 GB VRAM) and S1-mini (0 traps, 2 % false flip, p50 41 ms) lead. Both are non-Apache licences (`other`): check licence terms before bundling. Qwen3-0.6B/1.7B baselines answered 20 % of the traps and are not safe as-is.
- Quality: Ministral-3-3B-Parakeet-formatter (0 false flips, 15 % -> 5 % traps with native prompt, 13.7-14.8 edits/100w, ~2.6 GB) vs Qwen3-4B-Instruct-2507 (lowest hallucination 1.4 %, 10 % traps, 3.1 GB). Neither reached 0 trap answers; the production validator must reject trap answers.
- n-gram speculative decoding (`ngram-simple`, n=4, m=32): no meaningful gain on outputs of about 13 tokens (p50 change -10 % to +86 %, mostly noise or slower, draft accept rate 6-29 %); outputs identical in 97-100 % of items. Not worth enabling for dictation-length input; revisit for long (>100-word) takes.
- CUDA is equal or faster than Vulkan on every model (p50 and p95); quality metrics equal to within one item.
