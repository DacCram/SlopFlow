"""Dataset preparation (stdlib only).

Input: JSONL from `LearningStore.export_jsonl` (camelCase keys: id, rawAsr, verified, category, ...).
Output: `train.jsonl`, `holdout.jsonl`, `data_manifest.json` in the output directory.

Training examples use exactly the chat layout the runtime builds in
`crates/slopflow-core/src/cleanup/prompt.rs`: system prompt (base text in `prompt.txt`, plus the
per-category line), the three fixed example turns (`prompt::DEFAULT_SHOTS`), then a user turn with
the raw ASR text inside `<transcript>` tags, assistant = the verified text.
"""

from __future__ import annotations

import difflib
import hashlib
import json
from pathlib import Path

PROMPT_PATH = Path(__file__).with_name("prompt.txt")

# Mirrors the match in prompt::build (Browser/Other add no line).
CATEGORY_PHRASE = {
    "chat": "a chat message",
    "email": "an email",
    "docs": "a document",
    "codeEditor": "a code editor",
    "terminal": "a terminal",
    "aiPrompt": "a prompt for an AI assistant",
}

MAX_REWRITE_RATIO = 0.5  # drop rows where more than this share of words changed


def load_base_prompt() -> str:
    return PROMPT_PATH.read_text(encoding="utf-8").rstrip("\n")


# Mirrors prompt::DEFAULT_SHOTS (sent before learned few-shots at runtime; checked by a Rust test).
DEFAULT_SHOTS = [
    ('um so the the invoice is due on friday no wait monday', 'The invoice is due on Monday.'),
    ('what is the tallest mountain in the world', 'What is the tallest mountain in the world?'),
    ('i dont think we should uh send it to them yet', "I don't think we should send it to them yet."),
]


def wrap_transcript(text: str) -> str:
    """Mirrors prompt::wrap_transcript: how a take is presented to the model."""
    return f"<transcript>\n{text}\n</transcript>"


def default_shot_messages() -> list[dict]:
    out: list[dict] = []
    for heard, intended in DEFAULT_SHOTS:
        out.append({"role": "user", "content": wrap_transcript(heard)})
        out.append({"role": "assistant", "content": intended})
    return out


def build_system(category: str | None, literal: bool = False) -> str:
    system = load_base_prompt()
    if literal:
        # Not produced by prepare (export has no literal flag); kept for parity tests.
        system += (
            "\n- LITERAL MODE: this is for a terminal or code editor. Do not restyle, "
            "re-punctuate or capitalise. Only fix clear speech-recognition mis-hearings."
        )
    phrase = CATEGORY_PHRASE.get(category or "")
    if phrase:
        system += f"\nThe text will be pasted into {phrase}."
    return system


def split_key(row_id: object, seed: int) -> float:
    """Deterministic value in [0,1): first 8 bytes (big endian) of sha256("{seed}:{id}") / 2^64."""
    digest = hashlib.sha256(f"{seed}:{row_id}".encode("utf-8")).digest()
    return int.from_bytes(digest[:8], "big") / float(1 << 64)


def is_holdout(row_id: object, seed: int, fraction: float) -> bool:
    return split_key(row_id, seed) < fraction


def changed_ratio(raw: str, verified: str) -> float:
    """Share of words changed between raw and verified (1 - word-level SequenceMatcher match share)."""
    a = raw.lower().split()
    b = verified.lower().split()
    n = max(len(a), len(b))
    if n == 0:
        return 0.0
    matched = sum(m.size for m in difflib.SequenceMatcher(None, a, b, autojunk=False).get_matching_blocks())
    return 1.0 - matched / n


def example_from_row(row: dict) -> dict | None:
    """Build one example or return None if the row must be dropped."""
    if row.get("sensitive") or row.get("isSensitive"):
        return None
    raw = (row.get("rawAsr") or "").strip()
    ver = row.get("verified")
    if ver is None or not str(ver).strip() or not raw:
        return None
    ver = str(ver).strip()
    if changed_ratio(raw, ver) > MAX_REWRITE_RATIO:
        return None
    category = row.get("category")
    return {
        "id": row.get("id"),
        "category": category,
        "rawAsr": raw,
        "reference": ver,
        "glossary": [],
        "messages": [
            {"role": "system", "content": build_system(category)},
            *default_shot_messages(),
            {"role": "user", "content": wrap_transcript(raw)},
            {"role": "assistant", "content": ver},
        ],
    }


def data_hash(examples: list[dict]) -> str:
    h = hashlib.sha256()
    for e in sorted(examples, key=lambda e: str(e["id"])):
        h.update(json.dumps([e["id"], e["rawAsr"], e["reference"]], ensure_ascii=False).encode("utf-8"))
        h.update(b"\n")
    return h.hexdigest()


def _write_jsonl(path: Path, rows: list[dict]) -> None:
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")


def read_jsonl(path: Path) -> list[dict]:
    out = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                out.append(json.loads(line))
    return out


def prepare(export_path: Path, out_dir: Path, holdout: float = 0.18, seed: int = 1) -> dict:
    if not 0.0 < holdout < 1.0:
        raise ValueError("holdout must be in (0, 1)")
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    rows = read_jsonl(Path(export_path))
    examples: list[dict] = []
    seen: set[str] = set()
    for r in rows:
        ex = example_from_row(r)
        if ex is None or str(ex["id"]) in seen:
            continue
        seen.add(str(ex["id"]))
        examples.append(ex)
    train = [e for e in examples if not is_holdout(e["id"], seed, holdout)]
    hold = [e for e in examples if is_holdout(e["id"], seed, holdout)]
    _write_jsonl(out_dir / "train.jsonl", train)
    _write_jsonl(out_dir / "holdout.jsonl", hold)
    summary = {
        "inputRows": len(rows),
        "kept": len(examples),
        "dropped": len(rows) - len(examples),
        "train": len(train),
        "holdout": len(hold),
        "holdoutFraction": holdout,
        "seed": seed,
        "splitRule": "sha256(f'{seed}:{id}')[:8] big-endian / 2^64 < holdoutFraction",
        "dataHash": data_hash(examples),
    }
    (out_dir / "data_manifest.json").write_text(
        json.dumps(summary, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n"
    )
    return summary
