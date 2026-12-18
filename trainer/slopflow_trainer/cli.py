"""`python -m slopflow_trainer <prepare|train|eval|export>`."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="slopflow_trainer", description="SlopFlow cleanup-LLM QLoRA trainer")
    sub = p.add_subparsers(dest="cmd", required=True)

    a = sub.add_parser("prepare", help="build SFT chat data + deterministic hold-out split")
    a.add_argument("--export", required=True, type=Path, help="JSONL from LearningStore.export_jsonl")
    a.add_argument("--out", required=True, type=Path)
    a.add_argument("--holdout", type=float, default=0.18)
    a.add_argument("--seed", type=int, default=1)

    t = sub.add_parser("train", help="QLoRA fine-tune (needs the heavy deps + GPU)")
    t.add_argument("--data", required=True, type=Path)
    t.add_argument("--base", required=True, type=Path, help="HF-format dir with safetensors weights")
    t.add_argument("--out", required=True, type=Path, help="adapters output dir")
    t.add_argument("--epochs", type=int, default=None)
    t.add_argument("--seed", type=int, default=1)

    e = sub.add_parser("eval", help="generate hold-out outputs as JSONL for core::eval")
    e.add_argument("--data", required=True, type=Path)
    e.add_argument("--adapter", required=True, type=Path)
    e.add_argument("--out", required=True, type=Path, help="output JSONL path")
    e.add_argument("--base", type=Path, default=None, help="override base dir from the manifest")

    x = sub.add_parser("export", help="merge adapter and convert to GGUF")
    x.add_argument("--adapter", required=True, type=Path)
    x.add_argument("--out", required=True, type=Path, help="output .gguf path")
    x.add_argument("--llama-cpp", required=True, type=Path, help="local llama.cpp checkout (not downloaded here)")
    x.add_argument("--outtype", default="f16")
    return p


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    if args.cmd == "prepare":
        from .data import prepare

        print(json.dumps(prepare(args.export, args.out, args.holdout, args.seed), indent=2))
    elif args.cmd == "train":
        from .train import run_train

        m = run_train(args.data, args.base, args.out, args.epochs, args.seed)
        print(m.to_json())
    elif args.cmd == "eval":
        from .train import run_eval

        n = run_eval(args.data, args.adapter, args.out, args.base)
        print(json.dumps({"samples": n, "out": str(args.out)}))
    elif args.cmd == "export":
        from .export import run_export

        print(str(run_export(args.adapter, args.out, args.llama_cpp, args.outtype)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
