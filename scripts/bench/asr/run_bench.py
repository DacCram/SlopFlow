"""SlopFlow ASR benchmark driver (see README.md). Drives the app's headless CLI:
   handy.exe --transcribe-file <wav> --model <id> [--device-index N] [--repeat N] --json
"""
import argparse, json, os, re, shutil, statistics, subprocess, sys, threading, time, datetime
from pathlib import Path
import psutil
from common import *
import metrics

BLOCKED_CUDA = "blocked: CUDA toolkit (nvcc) not installed"
HEAVY_CPU = {"Qwen3-ASR-1.7B", "cohere-transcribe-2.0", "whisper-large-v3-turbo"}
BUSY = ("cargo", "rustc", "cl", "link", "MSBuild", "cmake")


# --------------------------------------------------------------------------- helpers
def sh(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, **kw)


def git_sha():
    r = sh(["git", "-C", str(REPO), "rev-parse", "HEAD"])
    return r.stdout.strip() if r.returncode == 0 else None


def driver_version():
    r = sh(["nvidia-smi", "--query-gpu=driver_version,name", "--format=csv,noheader"])
    return r.stdout.strip().splitlines()[0] if r.returncode == 0 and r.stdout.strip() else None


def transcribe_cpp_version():
    for lock in (REPO / "src-tauri" / "Cargo.lock",):
        if lock.exists():
            m = re.search(r'name = "transcribe-cpp"\s+version = "([^"]+)"', lock.read_text(encoding="utf8"))
            if m:
                return m.group(1)
    return None


def vram_used():
    r = sh(["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader,nounits"])
    try:
        return int(r.stdout.strip().splitlines()[0])
    except Exception:
        return None


def busy_procs():
    names = {p.info["name"].lower().removesuffix(".exe") for p in psutil.process_iter(["name"]) if p.info["name"]}
    return sorted(n for n in names if n in {b.lower() for b in BUSY})


STATE = {"busy_timeout": False}


def wait_idle(max_min=120):
    """Block until no build tools run (check every 60 s). After max_min run anyway."""
    t0 = time.time()
    while True:
        b = busy_procs()
        if not b:
            return False
        if time.time() - t0 > max_min * 60:
            print(f"  [busy] still running after {max_min} min: {b}; proceeding (machine busy)", flush=True)
            return True
        print(f"  [wait] build tools running {b}; sleeping 60 s", flush=True)
        time.sleep(60)


# --------------------------------------------------------------------------- app dir
def setup_app(binary: Path, force=False):
    binary = binary.resolve()
    src = binary.parent
    APP_DIR.mkdir(parents=True, exist_ok=True)
    exe = APP_DIR / binary.name
    stamp = APP_DIR / ".source.json"
    cur = {"binary": str(binary), "mtime": binary.stat().st_mtime, "size": binary.stat().st_size}
    if force or not stamp.exists() or json.loads(stamp.read_text()) != cur:
        for f in src.iterdir():
            if f.is_file() and f.suffix.lower() in (".exe", ".dll") and "deps" not in f.name:
                if f.suffix.lower() == ".exe" and f.name != binary.name:
                    continue
                shutil.copy2(f, APP_DIR / f.name)
        for resdir in (src / "resources", REPO / "src-tauri" / "resources"):
            if resdir.is_dir():
                dst = APP_DIR / "resources"
                if dst.exists():
                    shutil.rmtree(dst)
                shutil.copytree(resdir, dst)
                break
        stamp.write_text(json.dumps(cur))
    (APP_DIR / "portable").write_text("SlopFlow Portable Mode")
    models_dir = APP_DIR / "Data" / "models"
    models_dir.mkdir(parents=True, exist_ok=True)
    return exe


def link_model(mid):
    mf = model_file(mid)
    src = MODELS_DIR / mf["filename"]
    dst = APP_DIR / "Data" / "models" / mf["filename"]
    if not src.exists():
        raise SystemExit(f"model file missing: {src} (run fetch_models.py)")
    if not dst.exists():
        try:
            os.link(src, dst)
        except OSError:
            shutil.copy2(src, dst)


SETTINGS_OVERRIDES = {
    "selected_language": "en",            # Cohere models must never run on 'auto'
    "spoken_languages": ["en"],
    "translate_to_english": False,
    "model_unload_timeout": "never",      # never unload between repeats
    "filler_word_removal_enabled": False,
    "custom_words": [],
    "debug_mode": False,
    "update_checks_enabled": False,
}


def write_settings(accelerator):
    p = APP_DIR / "Data" / "settings_store.json"
    data = json.loads(p.read_text(encoding="utf8")) if p.exists() else {}
    s = data.get("settings", {})
    s.update(SETTINGS_OVERRIDES)
    s["transcribe_accelerator"] = accelerator    # "cpu" strict CPU; "auto" lets --device-index pick
    data["settings"] = s
    p.write_text(json.dumps(data, indent=1), encoding="utf8")


# --------------------------------------------------------------------------- CLI runner
class Result(dict):
    pass


def run_cli(exe, wav, model, device_index=None, repeat=1, timeout=1800, sample=False):
    cmd = [str(exe), "--transcribe-file", str(wav), "--model", cli_model_id(model), "--repeat", str(repeat), "--json"]
    if device_index is not None:
        cmd += ["--device-index", str(device_index)]
    base = vram_used() if sample else None
    samples, stop = [], threading.Event()
    t0 = time.time()
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, cwd=str(APP_DIR))

    def sampler():
        tick = 0
        while not stop.is_set():
            try:
                ps = psutil.Process(p.pid)
                procs = [ps] + ps.children(recursive=True)
                rss = 0
                for q in procs:
                    try:
                        rss += q.memory_info().rss
                    except psutil.Error:
                        pass
            except psutil.Error:
                rss = 0
            v = vram_used() if tick % 2 == 0 else None
            samples.append((time.time() - t0, rss / 1048576, v))
            tick += 1
            stop.wait(0.25)

    th = None
    if sample:
        th = threading.Thread(target=sampler, daemon=True)
        th.start()
    try:
        out, err = p.communicate(timeout=timeout)
        timed_out = False
    except subprocess.TimeoutExpired:
        p.kill()
        try:
            for c in psutil.Process(p.pid).children(recursive=True):
                c.kill()
        except psutil.Error:
            pass
        out, err = p.communicate()
        timed_out = True
    stop.set()
    if th:
        th.join()
    wall = time.time() - t0
    res = Result(rc=p.returncode, wall_s=round(wall, 2), timed_out=timed_out, stderr_tail=err[-600:] if err else "")
    js = None
    for line in reversed((out or "").splitlines()):
        line = line.strip()
        if line.startswith("{") and line.endswith("}"):
            try:
                js = json.loads(line)
                break
            except json.JSONDecodeError:
                pass
    res["json"] = js
    if sample and samples:
        half = [s for s in samples if s[0] >= 0.5 * wall]
        vr = [s[2] for s in half if s[2] is not None]
        allv = [s[2] for s in samples if s[2] is not None]
        res["ram_peak_mb"] = round(max(s[1] for s in samples), 1)
        res["vram_baseline_mb"] = base
        if vr and base is not None:
            res["vram_resident_mb"] = int(statistics.median(vr) - base)
            res["vram_peak_delta_mb"] = int(max(allv) - base)
    return res


# --------------------------------------------------------------------------- devices
def discover_devices(exe):
    r = sh([str(exe), "--list-devices"], cwd=str(APP_DIR), timeout=180)
    devs = []
    for line in (r.stdout + r.stderr).splitlines():
        m = re.search(r"index=(\S+) kind=(\S+) name=(.*?) vram=(\d+)MB", line)
        if m:
            devs.append({"index": None if m.group(1) == "-" else int(m.group(1)),
                         "kind": m.group(2), "name": m.group(3), "vram_mb": int(m.group(4))})
    return devs, (r.stdout + r.stderr)


def pick_vulkan_gpu(devs):
    for d in devs:
        if d["index"] is not None and "4060" in d["name"] and "vulkan" in d["name"].lower():
            return d
    for d in devs:
        if d["index"] is not None and "4060" in d["name"]:
            return d
    for d in devs:
        if d["index"] is not None and d["kind"].lower() in ("gpu", "igpu"):
            return d
    return None


# --------------------------------------------------------------------------- phases
def pct(vals, p):
    s = sorted(vals)
    k = (len(s) - 1) * p / 100
    f, c = int(k), min(int(k) + 1, len(s) - 1)
    return s[f] + (s[c] - s[f]) * (k - f)


def bench_latency(exe, corpus, model, backend, devidx, quick, cache):
    key = f"lat__{model}__{backend}"
    if key in cache and not ARGS.force:
        return cache[key]
    link_model(model)
    write_settings("cpu" if backend == "cpu" else "auto")
    busy = bool(busy_procs()) if quick else wait_idle()   # -Quick is a smoke test: never wait
    heavy = backend == "cpu" and model in HEAVY_CPU
    rep = 4 if quick else (6 if heavy else 22)
    warm = 1 if quick else 2
    out = {"model": model, "backend": backend, "machine_busy": busy, "repeat": rep, "warmup": warm, "clips": {}}
    for secs in ("3", "10", "30"):
        clip = corpus["latency"][secs]
        r = run_cli(exe, clip["path"], model, devidx if backend == "vulkan" else None, repeat=rep,
                    timeout=3600, sample=(secs == "10"))
        j = r["json"]
        if not j:
            out["clips"][secs] = {"error": f"rc={r['rc']} timed_out={r['timed_out']} {r['stderr_tail']}"}
            continue
        times = j["transcribe_ms"][warm:]
        c = {"load_ms": j["load_ms"], "n_timed": len(times), "p50_ms": statistics.median(times),
             "p95_ms": pct(times, 95), "min_ms": min(times), "max_ms": max(times),
             "bound_backend": j.get("bound_backend"), "requested_device": j.get("requested_device"),
             "text": j["text"][:200], "wall_s": r["wall_s"]}
        for k in ("ram_peak_mb", "vram_resident_mb", "vram_peak_delta_mb", "vram_baseline_mb"):
            if k in r:
                c[k] = r[k]
        out["clips"][secs] = c
        print(f"  {model} {backend} {secs}s: p50={c['p50_ms']} ms p95={c['p95_ms']:.0f} load={c['load_ms']} ms "
              f"backend={c['bound_backend']}", flush=True)
    return out


def bench_accuracy(exe, corpus, model, backend, devidx, quick, cachedir):
    """Accuracy over blocks + silence clips, --repeat 1."""
    link_model(model)
    write_settings("cpu" if backend == "cpu" else "auto")
    res = {"model": model, "backend": backend, "sets": {}, "silence": {}}
    dev = devidx if backend == "vulkan" else None

    def one(path, tag):
        cf = cachedir / f"{model}__{backend}__{tag}.json"
        if cf.exists() and not ARGS.force:
            return json.loads(cf.read_text(encoding="utf8"))
        r = run_cli(exe, path, model, dev, repeat=1, timeout=900)
        j = r["json"]
        d = {"text": j["text"], "ms": j["best_ms"], "bound_backend": j.get("bound_backend")} if j else \
            {"error": f"rc={r['rc']} to={r['timed_out']} {r['stderr_tail']}"}
        if j:
            cf.write_text(json.dumps(d), encoding="utf8")
        return d

    for sname, s in corpus["sets"].items():
        blocks = s["blocks"]
        if quick:
            if sname not in ("real/clean", "entity/clean", "real/mSBC"):
                continue
            blocks = blocks[:2] if sname.startswith("real") else blocks[:1]
        rows = []
        for b in blocks:
            d = one(b["path"], f"{b['id']}_{b['sha256'][:8]}")
            rows.append({"id": b["id"], "ref": b["ref"], "hyp": d.get("text"), "error": d.get("error"),
                         "ms": d.get("ms"), "audio_secs": b["audio_secs"]})
        res["sets"][sname] = {"synthetic": s["synthetic"], "blocks": rows}
        ok = [(r["ref"], r["hyp"]) for r in rows if r["hyp"] is not None]
        w = metrics.corpus_wer(ok)
        print(f"  {model} {backend} {sname}: WER={w if w is None else round(w,2)} ({len(ok)}/{len(rows)} blocks)", flush=True)
    for name, c in corpus["silence"].items():
        if quick and "5s" not in name:
            continue
        d = one(c["path"], f"{name}_{c['sha256'][:8]}")
        res["silence"][name] = {"hyp": d.get("text"), "error": d.get("error")}
    return res


# --------------------------------------------------------------------------- tables
def fmt(v, nd=0):
    if v is None:
        return ""
    return f"{v:.{nd}f}" if isinstance(v, float) else str(v)


def build_tables(lat, acc, meta):
    L = []
    L.append(f"<!-- generated by scripts/bench/asr/run.ps1 on {meta['timestamp']} | commit {meta['commit']} | "
             f"binary {meta['binary']} (mtime {meta['binary_mtime']}) | driver {meta['driver']} | "
             f"transcribe-cpp {meta['transcribe_cpp']} -->\n")
    L.append("## 2. ASR latency / VRAM (measured)\n")
    L.append("Method: portable copy of the app, `--transcribe-file ... --repeat N --json`; timed runs = repeats minus warm-up. "
             "VRAM = median `nvidia-smi memory.used` over the second half of the 10 s-clip process minus the pre-launch "
             "baseline (system-wide, includes any other GPU use). RAM = peak summed RSS of the process tree. "
             "p50/p95 = transcribe call wall time, excluding model load.\n")
    L.append("| Model | Backend | Load s | 3 s p50 | 10 s p50 | 10 s p95 | 30 s p50 | Resident VRAM MB | RAM MB | Notes |")
    L.append("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for r in lat:
        if r.get("blocked"):
            L.append(f"| {r['model']} | {r['backend'].upper()} | | | | | | | | {r['blocked']} |")
            continue
        c = r["clips"]
        g = lambda s, k: c.get(s, {}).get(k)
        loads = [c[s]["load_ms"] for s in c if "load_ms" in c[s]]
        load = statistics.median(loads) / 1000 if loads else None
        notes = []
        n10 = g("10", "n_timed")
        if n10 is not None:
            notes.append(f"n={n10} timed")
        if r.get("machine_busy"):
            notes.append("machine busy")
        for s in ("3", "10", "30"):
            if "error" in c.get(s, {}):
                notes.append(f"{s}s error")
        bb = g("10", "bound_backend")
        if bb:
            notes.append(f"bound={bb}")
        sec = lambda v: fmt(v / 1000, 2) if v is not None else ""
        L.append(f"| {r['model']} | {r['backend'].capitalize() if r['backend']!='cpu' else 'CPU (5700X)'} | {fmt(load,2)} | "
                 f"{sec(g('3','p50_ms'))} | {sec(g('10','p50_ms'))} | {sec(g('10','p95_ms'))} | {sec(g('30','p50_ms'))} | "
                 f"{'n/a (CPU)' if r['backend']=='cpu' else fmt(g('10','vram_resident_mb'))} | {fmt(g('10','ram_peak_mb'))} | {'; '.join(notes)} |")
    L.append("\n(latency values in seconds)\n")

    L.append("## 3. Accuracy (measured; Vulkan, `--repeat 1`)\n")
    L.append("WER = corpus-level word error rate % after lowercasing/punctuation stripping (numbers and entities compared as written). "
             "Real = LibriSpeech test-clean subset (clean on 100 utterances, degraded conditions on the first 50); "
             "entity clips are **SYNTHETIC** (Windows SAPI). Conditioning/extra-denoise columns: SlopFlow conditioning is not "
             "implemented yet, so rows are raw model-on-degraded-audio (`pending P1-B` for conditioning on/denoise on). "
             "Real AirPods WER needs recorded clips: pending.\n")
    L.append("| Model | Conditioning | Extra denoise | Real AirPods WER | mSBC WER | CVSD WER | Quiet WER | Mumble WER | Entity recall (synthetic) | Silence halluc. |")
    L.append("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    sup = ["| Model | clean WER (100) | clean WER (first 50) | packet-loss WER | low-SNR 5 dB WER | entity clean WER (synthetic) | entity mSBC WER | entity CVSD WER | entity quiet WER | entity mumble WER |",
           "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"]
    ent_rows = ["| Model | " + " | ".join(ENTITIES) + " | overall (clean) | overall (all conditions) |",
                "| --- |" + " --- |" * (len(ENTITIES) + 2)]
    for a in acc:
        S = a["sets"]

        def w(name):
            if name not in S:
                return None
            ok = [(b["ref"], b["hyp"]) for b in S[name]["blocks"] if b["hyp"] is not None]
            return metrics.corpus_wer(ok) if ok else None
        ent_pairs_all = [(b["ref"], b["hyp"]) for k, v in S.items() if k.startswith("entity/") for b in v["blocks"] if b["hyp"] is not None]
        ent_clean = [(b["ref"], b["hyp"]) for b in S.get("entity/clean", {"blocks": []})["blocks"] if b["hyp"] is not None]
        er_all, _ = metrics.entity_recall(ent_pairs_all, ENTITIES) if ent_pairs_all else (None, {})
        er_clean, per = metrics.entity_recall(ent_clean, ENTITIES) if ent_clean else (None, {})
        sil = a["silence"]
        nh = sum(1 for v in sil.values() if v["hyp"] is not None and metrics.is_hallucination(v["hyp"]))
        ns = sum(1 for v in sil.values() if v["hyp"] is not None)
        halluc = f"{nh}/{ns}" + (f" ({100*nh/ns:.0f}%)" if ns else "")
        L.append(f"| {a['model']} | off (raw; on = pending P1-B) | off (pending P1-B) | pending (needs recordings) | {fmt(w('real/mSBC'),1)} | "
                 f"{fmt(w('real/CVSD'),1)} | {fmt(w('real/quiet'),1)} | {fmt(w('real/mumble'),1)} | "
                 f"{fmt(er_all,0)}% all / {fmt(er_clean,0)}% clean | {halluc} |")
        sup.append(f"| {a['model']} | {fmt(w('real/clean'),1)} | {fmt(w('real/clean50'),1)} | {fmt(w('real/packetloss'),1)} | "
                   f"{fmt(w('real/lowsnr5'),1)} | {fmt(w('entity/clean'),1)} | {fmt(w('entity/mSBC'),1)} | {fmt(w('entity/CVSD'),1)} | "
                   f"{fmt(w('entity/quiet'),1)} | {fmt(w('entity/mumble'),1)} |")
        ent_rows.append(f"| {a['model']} | " + " | ".join(f"{per[t][0]}/{per[t][1]}" if per else "" for t in ENTITIES) +
                        f" | {fmt(er_clean,0)}% | {fmt(er_all,0)}% |")
    L += ["\n### 3b. Supplementary WER (%)\n"] + sup
    L += ["\n### 3c. Entity recall per term (clean synthetic audio; hits/occurrences)\n"] + ent_rows
    L.append("\nSilence/static: 6 clips (digital silence, -60 dBFS hiss, Bluetooth-like crackle; 5 s and 10 s); any text output counts as hallucination.")
    L.append("\nConditioning-on / extra-denoise rows and the VAD sweep: `pending P1-B` (SlopFlow conditioning and VAD sweep are not implemented in the app yet).")
    L.append("\nCUDA: " + BLOCKED_CUDA + " (app compiled without the CUDA feature).")
    return "\n".join(L) + "\n"


# --------------------------------------------------------------------------- main
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True)
    ap.add_argument("--models", default=",".join(DEFAULT_MODELS))
    ap.add_argument("--backends", default="vulkan,cpu,cuda")
    ap.add_argument("--quick", action="store_true")
    ap.add_argument("--force", action="store_true", help="ignore cached results")
    ap.add_argument("--skip-latency", action="store_true")
    ap.add_argument("--skip-accuracy", action="store_true")
    ap.add_argument("--no-fetch", action="store_true")
    global ARGS
    ARGS = ap.parse_args()
    models = [m for m in re.split(r"[,\s]+", ARGS.models) if m]
    backends = [b for b in re.split(r"[,\s]+", ARGS.backends.lower()) if b]
    binary = Path(ARGS.binary)
    if not binary.exists():
        raise SystemExit(f"binary not found: {binary}")
    sfx = "-quick" if ARGS.quick else ""

    if not ARGS.no_fetch:
        import fetch_models
        for m in models:
            fetch_models.fetch(m)
    if not (CORPUS_DIR / "corpus.json").exists():
        import build_corpus
        build_corpus.main()
    corpus = json.loads((CORPUS_DIR / "corpus.json").read_text(encoding="utf8"))

    exe = setup_app(binary, ARGS.force)
    for m in models:
        link_model(m)
    write_settings("auto")
    r = sh([str(exe), "--list-models", "--json"], cwd=str(APP_DIR), timeout=180)
    reg = {x["id"]: x for x in json.loads(r.stdout[r.stdout.index("[\n"):])}
    for m in models:
        if not reg.get(cli_model_id(m), {}).get("is_downloaded"):
            raise SystemExit(f"app does not see {m} as installed (id {cli_model_id(m)}); check Data/models")
    devs, devtxt = discover_devices(exe)
    print("devices:\n" + "\n".join(l for l in devtxt.splitlines() if l.startswith("  index=")))
    gpu = pick_vulkan_gpu(devs)
    bin_hash = f"{int(binary.stat().st_mtime)}-{binary.stat().st_size}"
    cache_root = BENCH_ROOT / "results" / bin_hash
    cache_root.mkdir(parents=True, exist_ok=True)
    RESULTS_DIR.mkdir(parents=True, exist_ok=True)

    meta = {"timestamp": datetime.datetime.now().isoformat(timespec="seconds"), "commit": git_sha(),
            "driver": driver_version(), "transcribe_cpp": transcribe_cpp_version(), "binary": str(binary),
            "binary_mtime": datetime.datetime.fromtimestamp(binary.stat().st_mtime).isoformat(timespec="seconds"),
            "devices": devs, "vulkan_gpu_device": gpu, "quick": ARGS.quick, "models": models,
            "settings_overrides": SETTINGS_OVERRIDES,
            "librispeech_tarball_sha256": corpus.get("librispeech_tarball_sha256"),
            "model_files": {m: {k: model_file(m)[k] for k in ("repo", "revision", "filename", "sha256")} for m in models},
            "cuda": BLOCKED_CUDA}
    devidx = gpu["index"] if gpu else None
    if "vulkan" in backends and devidx is None:
        print("WARNING: no Vulkan RTX 4060 device found; Vulkan rows will use settings auto")

    t_start = time.time()
    lat, acc = [], []
    lat_cache = {}
    lf = cache_root / f"latency{sfx}.json"
    if lf.exists() and not ARGS.force:
        lat_cache = {f"lat__{r['model']}__{r['backend']}": r for r in json.loads(lf.read_text())}

    def save(sfx_):
        txt = ""
        for lg in (APP_DIR / "Data" / "logs").glob("*.log"):
            if lg.stat().st_mtime >= t_start:
                txt += lg.read_text(encoding="utf8", errors="replace")
        meta["languages_seen_in_log"] = sorted(set(re.findall(r"transcribe-cpp run: task=\w+, language=(\S+?),", txt)))
        (RESULTS_DIR / f"asr-latency{sfx_}.json").write_text(json.dumps({"meta": meta, "rows": lat}, indent=1), encoding="utf8")
        (RESULTS_DIR / f"asr-accuracy{sfx_}.json").write_text(json.dumps({"meta": meta, "rows": acc}, indent=1), encoding="utf8")
        (RESULTS_DIR / f"asr-tables{sfx_}.md").write_text(build_tables(lat, acc, meta), encoding="utf8")

    for skip, name, dst in ((ARGS.skip_latency, "latency", lat), (ARGS.skip_accuracy, "accuracy", acc)):
        prev = RESULTS_DIR / f"asr-{name}{sfx}.json"
        if skip and prev.exists():
            dst.extend(json.loads(prev.read_text(encoding="utf8"))["rows"])   # keep the other phase's results

    if not ARGS.skip_latency:
        lat.clear()
        for m in models:
            for b in backends:
                if b == "cuda":
                    lat.append({"model": m, "backend": "cuda", "blocked": BLOCKED_CUDA})
                    continue
                print(f"[latency] {m} / {b}", flush=True)
                r = bench_latency(exe, corpus, m, b, devidx, ARGS.quick, lat_cache)
                lat.append(r)
                lf.write_text(json.dumps(lat))
                save(sfx)
    if not ARGS.skip_accuracy:
        acc.clear()
        for m in models:
            print(f"[accuracy] {m} / vulkan", flush=True)
            cd = cache_root / "acc"
            cd.mkdir(exist_ok=True)
            acc.append(bench_accuracy(exe, corpus, m, "vulkan", devidx, ARGS.quick, cd))
            save(sfx)
    save(sfx)
    print(f"done -> {RESULTS_DIR}")


if __name__ == "__main__":
    main()
