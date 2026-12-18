"""Merge an adapter into its base model and convert to GGUF via llama.cpp's converter."""

from __future__ import annotations

import subprocess
import sys
import tempfile
from pathlib import Path

from .manifest import Manifest, check_safetensors_only


def converter_path(llama_cpp: Path) -> Path:
    p = Path(llama_cpp) / "convert_hf_to_gguf.py"
    if not p.is_file():
        raise FileNotFoundError(f"convert_hf_to_gguf.py not found in {llama_cpp} (pass --llama-cpp <checkout>)")
    return p


def converter_argv(script: Path, merged_dir: Path, out_gguf: Path, outtype: str = "f16") -> list[str]:
    return [sys.executable, str(script), str(merged_dir), "--outfile", str(out_gguf), "--outtype", outtype]


def run_export(adapter: Path, out_gguf: Path, llama_cpp: Path, outtype: str = "f16") -> Path:
    adapter, out_gguf = Path(adapter), Path(out_gguf)
    script = converter_path(llama_cpp)
    manifest = Manifest.read(adapter)
    base = Path(manifest.base_path)
    check_safetensors_only(base)

    import torch
    from peft import PeftModel
    from transformers import AutoModelForCausalLM, AutoTokenizer

    out_gguf.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="slopflow-merge-") as tmp:
        model = AutoModelForCausalLM.from_pretrained(
            str(base), torch_dtype=torch.float16, device_map={"": "cpu"}, trust_remote_code=False, use_safetensors=True
        )
        model = PeftModel.from_pretrained(model, str(adapter)).merge_and_unload()
        model.save_pretrained(tmp, safe_serialization=True)
        AutoTokenizer.from_pretrained(str(base), trust_remote_code=False).save_pretrained(tmp)
        subprocess.run(converter_argv(script, Path(tmp), out_gguf, outtype), check=True)
    return out_gguf
