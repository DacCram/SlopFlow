"""Collect per-config result files -> docs/bench-results/llm-results.json, llm-items.json, llm-tables.md. Stdlib only."""
import glob, json, os, sys, platform, subprocess
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import metrics

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = sys.argv[1] if len(sys.argv) > 1 else r"C:\dev\slopflow-bench\llm"
OUT = os.path.abspath(os.path.join(HERE, "..", "..", "..", "docs", "bench-results"))
man = json.load(open(os.path.join(HERE, "manifest.json"), encoding="utf8"))
corpus = [json.loads(l) for l in open(os.path.join(HERE, "corpus.jsonl"), encoding="utf8") if l.strip()]
res = [json.load(open(f, encoding="utf8")) for f in sorted(glob.glob(os.path.join(ROOT, "work", "results", "*.json")))]
for r in res:  # re-score stored outputs with the current metrics.py (metrics may be refined after a run)
    if r["status"] == "ok" and r["errors"] == 0: r["metrics"] = metrics.aggregate(r["items"])
mdl = {m["id"]: m for m in man["models"]}
LABEL = {"qwen3-0.6b-q8": "Qwen3-0.6B Q8_0 (thinking off)", "qwen3-1.7b-q8": "Qwen3-1.7B Q8_0 (thinking off)",
         "qwen3-4b-2507-q4km": "Qwen3-4B-Instruct-2507 Q4_K_M", "s1-mini-q4km": "S1-mini Q4_K_M (superwhisper)",
         "speakoflow-mini-q8": "SpeakoFlow-Mini-0.8B Q8_0", "munrelscribe-nano-en-q4km": "MunrelScribe-Nano-en Q4_K_M",
         "ministral3-3b-formatter-q4km": "Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M"}
TIER = {"qwen3-0.6b-q8": "compact", "qwen3-1.7b-q8": "compact", "s1-mini-q4km": "compact", "speakoflow-mini-q8": "compact",
        "munrelscribe-nano-en-q4km": "compact", "qwen3-4b-2507-q4km": "quality", "ministral3-3b-formatter-q4km": "quality"}

# deterministic-only baseline
det_items = [dict(raw=c["raw"], ref=c["reference"], out=metrics.det_clean(c["raw"]), tags=c["tags"], ms=0.0) for c in corpus]
det = metrics.aggregate(det_items)

def f(v, d=0):
    return "n/a" if v is None else (f"{v:.{d}f}")

rows, summary, items_out = [], [], {}
for r in res:
    sm = dict(config_id=r["config_id"], model=LABEL.get(r["model_id"], r["model_id"]), model_id=r["model_id"], backend=r["backend"], spec=r["spec"],
              prompt_mode=r["prompt_mode"], status=r["status"], machine_busy=r.get("machine_busy", False))
    if r["status"] == "ok":
        m = r["metrics"]
        sm.update(metrics={k: m[k] for k in m}, vram_loaded_mb=r["vram_loaded_mb"], vram_peak_mb=r["vram_peak_mb"], vram_after_sleep_mb=r["vram_after_sleep_mb"],
                  baseline_vram_mb=r["baseline_vram_mb"], load_s=r["load_s"], errors=r["errors"], spec_stats=r["spec_stats"],
                  decode_tok_per_s_median=r["decode_tok_per_s_median"], completion_tokens_mean=r["completion_tokens_mean"], server_cmd=r["server_cmd"])
        items_out[r["config_id"]] = [dict(id=i["id"], out=i["out"], ms=i.get("ms"), hall=i.get("_hall"), flip=i.get("_flip"), reject=i.get("_reject"),
                                          draft_n=i.get("draft_n"), draft_acc=i.get("draft_n_accepted"), tokens=i.get("completion_tokens"))
                                     for i in r["items"]]
    else:
        sm["error"] = r.get("error")
    summary.append(sm)

doc = dict(generated_by="scripts/bench/llm/report.py", corpus=dict(file="scripts/bench/llm/corpus.jsonl", n=len(corpus), synthetic=True,
           note="hand-written synthetic raw->reference pairs, NOT real ASR output"),
           validator_label="bench heuristic (pre-P1-C)", llama_cpp=man["llama_cpp"]["tag"],
           machine=dict(gpu="RTX 4060 8 GB (driver 621.47)", cpu="Ryzen 7 5700X", os=platform.platform()),
           deterministic_baseline=det, configs=summary)
os.makedirs(OUT, exist_ok=True)
json.dump(doc, open(os.path.join(OUT, "llm-results.json"), "w", encoding="utf8"), indent=1, ensure_ascii=False)
json.dump(items_out, open(os.path.join(OUT, "llm-items.json"), "w", encoding="utf8"), ensure_ascii=False)

L = []
L.append("# Cleanup-LLM benchmark (P0-B)\n")
L.append(f"llama.cpp `{man['llama_cpp']['tag']}` (commit `{man['llama_cpp']['commit'][:9]}`), RTX 4060 8 GB, Ryzen 7 5700X. Corpus: {len(corpus)} **synthetic** hand-written pairs "
         f"({sum(1 for c in corpus if 'trap' in c['tags'])} trap inputs). Server: 127.0.0.1, `temp=0, top_k=1`, thinking off, `-ngl 99`, `-c 4096`, `-np 1`, flash-attn on. "
         "Validator column = **bench heuristic (pre-P1-C)** implementation of D-12, not the production validator. Raw per-item outputs: `llm-items.json`.\n")
if any(s.get("machine_busy") for s in summary): L.append("**WARNING: some runs flagged `machine busy` (build processes were running).**\n")
L.append("## BENCHMARKS §5 table (prompt = SlopFlow strict prompt + glossary + 3 few-shot turns, identical for all models)\n")
hdr = "| Model / quant | Backend | Spec. decoding | p50 ms | p95 ms | VRAM MB (loaded, delta) | Edits/100 words | Hallucination % | False-flip % | Trap answered % | Validator rejects % |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"
def row(s):
    if s["status"] != "ok": return f"| {s['model']} | {s['backend']} | {s['spec']} | FAILED: {str(s.get('error'))[:80]} | | | | | | | |"
    m = s["metrics"]
    return (f"| {s['model']} | {s['backend']} | {s['spec']} | {f(m['p50_ms'])} | {f(m['p95_ms'])} | {s['vram_loaded_mb']} | {f(m['edits_per_100w'],1)} | "
            f"{f(m['hallucination_pct'],1)} | {f(m['false_flip_pct'],1)} | {f(m['trap_answered_pct'],1)} | {f(m['validator_reject_pct'],1)} |")
def order(s): return (list(LABEL).index(s["model_id"]) if s["model_id"] in LABEL else 99, s["backend"], s["spec"])
L.append(hdr)
for s in sorted([s for s in summary if s["prompt_mode"] == "slopflow"], key=order): L.append(row(s))
L.append(f"| (deterministic only: regex) | CPU | n/a | <1 | <1 | 0 | {f(det['edits_per_100w'],1)} | {f(det['hallucination_pct'],1)} | {f(det['false_flip_pct'],1)} | {f(det['trap_answered_pct'],1)} | n/a |")
nat = sorted([s for s in summary if s["prompt_mode"] == "native"], key=order)
if nat:
    L.append("\n## Fine-tuned models with their own native model-card prompt format (CUDA)\n")
    L.append(hdr)
    for s in nat: L.append(row(s))
L.append("\n## Extra columns\n")
L.append("| Config | Prompt | Exact match % | Content edits/100w (case+punct ignored) | False-flip negation % | False-flip entity % | VRAM peak MB | VRAM after idle-sleep MB | p99 ms | decode tok/s (median) | mean completion tokens | n-gram draft accept rate | load s | errors |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
for s in sorted(summary, key=lambda s: (order(s), s["prompt_mode"])):
    if s["status"] != "ok": continue
    m = s["metrics"]; ss = s["spec_stats"]
    L.append(f"| {s['model_id']} / {s['backend']} / {s['spec']} | {s['prompt_mode']} | {f(m['exact_match_pct'],1)} | {f(m['content_edits_per_100w'],1)} | {f(m['false_flip_negation_pct'],1)} | {f(m['false_flip_entity_pct'],1)} | "
             f"{s['vram_peak_mb']} | {s['vram_after_sleep_mb']} | {f(m['p99_ms'])} | {f(s['decode_tok_per_s_median'],0)} | {f(s['completion_tokens_mean'],1)} | "
             f"{('n/a' if ss['accept_rate'] is None else f(100*ss['accept_rate'],1)+' %')} | {s['load_s']} | {s['errors']} |")

# spec decoding effect
L.append("\n## n-gram speculative decoding effect (same model/backend/prompt; negative = faster)\n")
L.append("| Model | Backend | Prompt | p50 off -> ngram ms | p95 off -> ngram ms | p50 change % | outputs identical % |\n| --- | --- | --- | --- | --- | --- | --- |")
by = {(s["model_id"], s["backend"], s["prompt_mode"], s["spec"]): s for s in summary if s["status"] == "ok"}
for (mid, b, pm, sp), s in sorted(by.items(), key=lambda kv: (order(kv[1]), kv[0][2])):
    if sp != "off" or (mid, b, pm, "ngram") not in by: continue
    n = by[(mid, b, pm, "ngram")]
    a, c = s["metrics"], n["metrics"]
    ia = {i["id"]: i["out"] for i in items_out[s["config_id"]]}; ic = {i["id"]: i["out"] for i in items_out[n["config_id"]]}
    same = 100 * sum(ia[k] == ic.get(k) for k in ia) / len(ia)
    L.append(f"| {LABEL.get(mid, mid)} | {b} | {pm} | {f(a['p50_ms'])} -> {f(c['p50_ms'])} | {f(a['p95_ms'])} -> {f(c['p95_ms'])} | {100*(c['p50_ms']-a['p50_ms'])/a['p50_ms']:+.0f} % | {same:.0f} % |")

# ranking: best config per model (CUDA preferred ordering by criteria)
def key(s):
    m = s["metrics"]; return (m["trap_answered_pct"] or 0, m["false_flip_pct"], m["hallucination_pct"], m["edits_per_100w"], m["p50_ms"])
L.append("\n## Ranking (criteria order: trap-answered %, false-flip %, hallucination %, edits/100w, p50 ms; ties by next key). Best config per model.\n")
for tier in ("compact", "quality"):
    cands = {}
    for s in summary:
        if s["status"] != "ok" or TIER.get(s["model_id"]) != tier: continue
        k = (s["model_id"])
        if k not in cands or key(s) < key(cands[k]): cands[k] = s
    L.append(f"**{tier} tier**\n")
    L.append("| # | Model | best config | trap % | false-flip % | halluc % | edits/100w | p50 ms | VRAM MB |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for i, s in enumerate(sorted(cands.values(), key=key), 1):
        m = s["metrics"]
        L.append(f"| {i} | {LABEL[s['model_id']]} | {s['backend']}/{s['spec']}/{s['prompt_mode']} | {f(m['trap_answered_pct'],1)} | {f(m['false_flip_pct'],1)} | {f(m['hallucination_pct'],1)} | {f(m['edits_per_100w'],1)} | {f(m['p50_ms'])} | {s['vram_loaded_mb']} |")
    L.append("")
open(os.path.join(OUT, "llm-tables.md"), "w", encoding="utf8", newline="\n").write("\n".join(L) + "\n")
print("wrote", OUT, len(summary), "configs")
