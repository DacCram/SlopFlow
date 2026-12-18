# SlopFlow trainer

Isolated QLoRA trainer for the cleanup LLM (D-16). Never needed at dictation runtime; a real run is
an explicit on-device step. ASR adaptation is **out of scope**: `transcribe-cpp` GGUF LoRA support is
unverified (see D-16); ASR personalisation stays in the fast loop (few-shot + confusion store).

The system prompt text lives in `slopflow_trainer/prompt.txt` and must equal
`cleanup::prompt::build` for category `Other` (checked by a Rust test in `core::training`).

## Setup (on device, Windows 11, Python 3.11-3.13)

    py -3.12 -m venv "%LOCALAPPDATA%\SlopFlow\trainer\venv"
    "%LOCALAPPDATA%\SlopFlow\trainer\venv\Scripts\python" -m pip install -e ".[train]"
    # torch needs the CUDA wheel index: pip install torch --index-url https://download.pytorch.org/whl/cu124

`prepare` and the tests need only the standard library (+ pytest).

## Commands (`python -m slopflow_trainer ...`)

- `prepare --export export.jsonl --out data/ --holdout 0.18 --seed 1`
  Writes `train.jsonl`, `holdout.jsonl`, `data_manifest.json`. A row is held out iff
  `int.from_bytes(sha256(f"{seed}:{id}")[:8], "big") / 2**64 < holdout`. Drops rows without verified
  text, with >50 % words changed, flagged sensitive, or duplicate ids.
- `train --data data/ --base <HF dir, safetensors> --out adapters/ [--epochs 3]`
  4-bit NF4, r=16, alpha=32, dropout 0.05, q/k/v/o + gate/up/down, lr 2e-4 cosine, max seq 1024,
  batch 1 x grad-accum 16, gradient checkpointing. `trust_remote_code=False`; `.bin`/pickle refused.
  Writes the adapter and `slopflow_manifest.json`.
- `eval --data data/ --adapter adapters/ --out holdout_out.jsonl`
  Rows `{rawAsr, candidate, reference, glossary, latencyMs}`; metrics and the gate come from Rust `core::eval`.
- `export --adapter adapters/ --out model.gguf --llama-cpp <llama.cpp checkout>`
  Merges the adapter (fp16, CPU) and runs `convert_hf_to_gguf.py`. The checkout is not downloaded by this tool.

## Tests

    python -m venv .venv && .venv\Scripts\python -m pip install pytest
    .venv\Scripts\python -m pytest tests -q
