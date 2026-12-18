"""Training manifest + file hashing + weight-format safety checks (stdlib only)."""

from __future__ import annotations

import hashlib
import json
from dataclasses import asdict, dataclass, field
from datetime import datetime, timezone
from pathlib import Path

MANIFEST_NAME = "slopflow_manifest.json"
MANIFEST_VERSION = 1

# Pickle-based formats: never loaded (arbitrary code execution on load).
FORBIDDEN_SUFFIXES = {".bin", ".pt", ".pth", ".pkl", ".pickle", ".ckpt"}


class UnsafeWeightsError(RuntimeError):
    pass


def sha256_file(path: Path, chunk: int = 1 << 20) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while True:
            b = f.read(chunk)
            if not b:
                break
            h.update(b)
    return h.hexdigest()


def check_safetensors_only(model_dir: Path) -> list[Path]:
    """Return the *.safetensors files in model_dir; refuse pickle weights or empty dirs."""
    model_dir = Path(model_dir)
    if not model_dir.is_dir():
        raise UnsafeWeightsError(f"not a directory: {model_dir}")
    bad = sorted(p.name for p in model_dir.iterdir() if p.suffix.lower() in FORBIDDEN_SUFFIXES)
    if bad:
        raise UnsafeWeightsError(
            f"refusing pickle-format weight files in {model_dir}: {', '.join(bad)} (safetensors only)"
        )
    st = sorted(model_dir.glob("*.safetensors"))
    if not st:
        raise UnsafeWeightsError(f"no .safetensors files in {model_dir}")
    return st


def hash_model_dir(model_dir: Path) -> dict[str, str]:
    """sha256 of every safetensors/config/tokenizer file that defines the base model."""
    model_dir = Path(model_dir)
    out: dict[str, str] = {}
    for p in sorted(model_dir.iterdir()):
        if p.is_file() and (p.suffix == ".safetensors" or p.suffix == ".json" or p.name.endswith(".model")):
            out[p.name] = sha256_file(p)
    return out


def utc_now_iso() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


@dataclass
class Manifest:
    base_model: str  # directory name / HF id as given
    base_path: str
    base_files_sha256: dict[str, str]
    data_hash: str
    hyperparams: dict
    created_at: str = field(default_factory=utc_now_iso)
    metrics: dict = field(default_factory=dict)
    version: int = MANIFEST_VERSION

    def to_json(self) -> str:
        return json.dumps(asdict(self), indent=2, sort_keys=True)

    @classmethod
    def from_json(cls, text: str) -> "Manifest":
        d = json.loads(text)
        return cls(**d)

    def write(self, directory: Path) -> Path:
        p = Path(directory) / MANIFEST_NAME
        p.write_text(self.to_json() + "\n", encoding="utf-8", newline="\n")
        return p

    @classmethod
    def read(cls, directory: Path) -> "Manifest":
        return cls.from_json((Path(directory) / MANIFEST_NAME).read_text(encoding="utf-8"))
