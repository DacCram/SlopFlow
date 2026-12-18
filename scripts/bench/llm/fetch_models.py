"""Download pinned GGUF candidates from Hugging Face into C:\\dev\\slopflow-bench\\llm\\models,
verify against the LFS sha256 reported by the HF API, and write the model entries into manifest.json.
GGUF files only. No trust_remote_code, no scripts from model repos. Stdlib only."""
import json, hashlib, os, sys, urllib.request

MODELS_DIR = os.environ.get("SLOPFLOW_LLM_BENCH", r"C:\dev\slopflow-bench\llm") + r"\models"
HERE = os.path.dirname(os.path.abspath(__file__))

# id, repo, file, tier, size class
CANDIDATES = [
    ("qwen3-0.6b-q8",        "Qwen/Qwen3-0.6B-GGUF",                          "Qwen3-0.6B-Q8_0.gguf",                    "compact-baseline"),
    ("qwen3-1.7b-q8",        "Qwen/Qwen3-1.7B-GGUF",                          "Qwen3-1.7B-Q8_0.gguf",                    "compact-baseline"),
    ("qwen3-4b-2507-q4km",   "unsloth/Qwen3-4B-Instruct-2507-GGUF",           "Qwen3-4B-Instruct-2507-Q4_K_M.gguf",      "quality-baseline"),
    ("s1-mini-q4km",         "superwhisper/s1-mini-GGUF",                     "s1-mini-q4_k_m.gguf",                     "compact-finetune"),
    ("speakoflow-mini-q8",   "SpeakoFlow/speakoflow-mini",                    "SpeakoFlow-Mini-0.8B-Q8_0.gguf",          "compact-finetune"),
    ("munrelscribe-nano-en-q4km", "flowcorp-ch/MunrelScribe-Nano-en",         "MunrelScribe-Nano-en-Q4_K_M.gguf",        "compact-finetune"),
    ("ministral3-3b-formatter-q4km", "justusraw/Ministral-3-3B-Parakeet-formatter", "Ministral-3-3B-dictation-v4-Q4_K_M.gguf", "quality-finetune"),
]

def api(repo):
    with urllib.request.urlopen(f"https://huggingface.co/api/models/{repo}?blobs=true") as r:
        return json.load(r)

def main():
    os.makedirs(MODELS_DIR, exist_ok=True)
    out = []
    for mid, repo, fname, tier in CANDIDATES:
        meta = api(repo)
        sib = next(s for s in meta["siblings"] if s["rfilename"] == fname)
        want = (sib.get("lfs") or {}).get("sha256")
        rev = meta["sha"]
        dest = os.path.join(MODELS_DIR, fname)
        url = f"https://huggingface.co/{repo}/resolve/{rev}/{fname}"
        if not (os.path.exists(dest) and os.path.getsize(dest) == sib["size"]):
            print("downloading", url, sib["size"], flush=True)
            urllib.request.urlretrieve(url, dest + ".part")
            os.replace(dest + ".part", dest)
        h = hashlib.sha256()
        with open(dest, "rb") as f:
            for chunk in iter(lambda: f.read(1 << 20), b""):
                h.update(chunk)
        got = h.hexdigest()
        ok = (got == want)
        print(mid, "sha256", got, "OK" if ok else f"MISMATCH want={want}", flush=True)
        if not ok:
            sys.exit(f"hash mismatch for {fname}")
        out.append(dict(id=mid, tier=tier, repo=repo, revision=rev, file=fname, size_bytes=sib["size"],
                        sha256=got, url=url, license=meta.get("cardData", {}).get("license") or meta.get("license")))
    mp = os.path.join(HERE, "manifest.json")
    man = json.load(open(mp)) if os.path.exists(mp) else {}
    man["models"] = out
    json.dump(man, open(mp, "w"), indent=2)

if __name__ == "__main__":
    main()
