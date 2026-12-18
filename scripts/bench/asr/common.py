"""Shared paths/constants for the SlopFlow ASR benchmark harness."""
import json, hashlib, os
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
BENCH_ROOT = Path(os.environ.get("SLOPFLOW_BENCH_ROOT", r"C:\dev\slopflow-bench\asr"))
MODELS_DIR = BENCH_ROOT / "models"
CORPUS_DIR = BENCH_ROOT / "corpus"
DL_DIR = BENCH_ROOT / "dl"
APP_DIR = BENCH_ROOT / "app"
RESULTS_DIR = REPO / "docs" / "bench-results"
CATALOG = REPO / "src-tauri" / "src" / "catalog" / "catalog.json"
MANIFEST_DIR = REPO / "scripts" / "bench" / "corpus"

DEFAULT_MODELS = [
    "parakeet-unified-en-0.6b",
    "cohere-transcribe-2.0-nano",
    "cohere-transcribe-2.0",
    "Qwen3-ASR-1.7B",
    "whisper-large-v3-turbo",
    "parakeet-tdt-0.6b-v2",
    "parakeet-tdt-0.6b-v3",
]
QUANT = "Q8_0"

# Dictionary / entity terms (BENCHMARKS §3)
ENTITIES = ["Slopcards", "Slopnotes", "SlopView", "OpenView", "Henley", "PwC",
            "AC113", "AC116", "LW1LBS"]


def catalog_models():
    cat = json.loads(CATALOG.read_text(encoding="utf8"))
    return {m["id"]: m for m in cat["models"]}


def model_file(model_id):
    m = catalog_models()[model_id]
    f = m["files"][QUANT]
    return {"id": model_id, "repo": m["repository"], "revision": m["revision"],
            "filename": f["filename"], "sha256": f["sha256"], "size": f["size"],
            "url": f"https://huggingface.co/{m['repository']}/resolve/{m['revision']}/{f['filename']}"}


def sha256_file(path, chunk=1 << 22):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        while True:
            b = fh.read(chunk)
            if not b:
                break
            h.update(b)
    return h.hexdigest()


def cli_model_id(model_id):
    """The CLI/registry id for the pinned Q8_0 GGUF: '<repo>/<filename>' (not the bare catalog id)."""
    mf = model_file(model_id)
    return f"{mf['repo']}/{mf['filename']}"
