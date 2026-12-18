"""Score `cleanup_probe --out results.jsonl` with the bench metrics (BENCHMARKS §5).

The probe runs the app's whole Polished cleanup path (prompt, LLM, production validator,
deterministic fallback), so these numbers describe what would be pasted, not the raw model.

    python -I scripts\\bench\\llm\\score_app_path.py results.jsonl
"""

import collections
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import metrics  # noqa: E402


def main(path):
    rows = [json.loads(line) for line in open(path, encoding="utf8") if line.strip()]
    scored = [r for r in rows if r.get("ref")]
    items = [dict(raw=r["raw"], ref=r["ref"], out=r["out"], tags=r["tags"], ms=r["ms"]) for r in scored]
    agg = metrics.aggregate(items)
    used = sum(r["usedLlm"] for r in rows)
    kinds = collections.Counter(f["kind"] for r in rows for f in r["rejected"])
    print(f"items {len(rows)}; LLM text used {used} ({100 * used / len(rows):.1f} %); fallbacks by reason: {dict(kinds)}")
    for k in ("trap_answered_pct", "hallucination_pct", "false_flip_pct", "content_edits_per_100w", "exact_match_pct", "p50_ms", "p95_ms"):
        v = agg[k]
        print(f"  {k}: {v:.1f}" if isinstance(v, float) else f"  {k}: {v}")
    for it, r in zip(items, scored):
        if it["_hall"] or it["_flip"]:
            print(f"  ! {r['id']}: {it['_hall'] + it['_flip']}\n      raw: {r['raw']}\n      out: {r['out']}")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: score_app_path.py <results.jsonl>")
    main(sys.argv[1])
