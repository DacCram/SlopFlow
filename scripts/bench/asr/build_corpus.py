"""Build the ASR benchmark corpus under <bench>/corpus (audio) and write text manifests.

Real speech: deterministic ~100-utterance subset of LibriSpeech test-clean.
Entity clips: SYNTHETIC (Windows SAPI), see synth_sapi.ps1.
Utterances are degraded individually, then joined with 0.5 s digital-silence gaps into
<=28 s blocks (the CLI transcribes one WAV per process, so blocks amortize model load).
"""
import json, sys, subprocess, hashlib, argparse
from pathlib import Path
import numpy as np, soundfile as sf
from scipy import signal
from common import *
import degrade

SEED = 20260101
N_UTT = 100
UTT_MIN, UTT_MAX = 2.0, 10.0
BLOCK_MAX = 28.0
GAP = 0.5
DEGRADED_REAL_UTTS = 50          # degraded conditions use the first 50 utterances
LS_ROOT = DL_DIR / "librispeech" / "LibriSpeech" / "test-clean"


def load16k(path):
    x, sr = sf.read(path, dtype="float32", always_2d=False)
    if x.ndim > 1:
        x = x.mean(axis=1)
    if sr != 16000:
        g = np.gcd(sr, 16000)
        x = signal.resample_poly(x, 16000 // g, sr // g).astype(np.float32)
    return x


def write16(path, x):
    path.parent.mkdir(parents=True, exist_ok=True)
    sf.write(path, np.clip(x, -1, 1), 16000, subtype="PCM_16")


def pick_librispeech(rng):
    cands = []
    for trans in sorted(LS_ROOT.glob("*/*/*.trans.txt")):
        for line in trans.read_text(encoding="utf8").splitlines():
            uid, text = line.split(" ", 1)
            flac = trans.parent / f"{uid}.flac"
            info = sf.info(flac)
            dur = info.frames / info.samplerate
            if UTT_MIN <= dur <= UTT_MAX:
                cands.append((uid, text, flac, dur))
    idx = rng.choice(len(cands), size=N_UTT, replace=False)
    sel = [cands[i] for i in sorted(idx)]
    rng.shuffle(sel)                                  # speaker mix within blocks
    return sel


def make_blocks(name, utts, cond, rng_seed, outdir):
    """utts: list of (id, text, audio float32). Returns list of block dicts."""
    fn = degrade.CONDITIONS[cond]
    gap = np.zeros(int(GAP * 16000), np.float32)
    blocks, cur, cur_len = [], [], 0.0

    def flush():
        nonlocal cur, cur_len
        if not cur:
            return
        audio = np.concatenate([a if i == 0 else np.concatenate([gap, a]) for i, (_, _, a) in enumerate(cur)])
        bid = f"{name}_{cond}_{len(blocks):02d}"
        path = outdir / f"{bid}.wav"
        write16(path, audio)
        blocks.append({"id": bid, "path": str(path), "audio_secs": round(len(audio) / 16000, 2),
                       "utts": [u for u, _, _ in cur], "ref": " ".join(t for _, t, _ in cur),
                       "sha256": sha256_file(path)})
        cur, cur_len = [], 0.0

    for k, (uid, text, audio) in enumerate(utts):
        rng = np.random.default_rng([rng_seed, k])
        d = fn(audio, rng)
        dur = len(d) / 16000
        if cur and cur_len + GAP + dur > BLOCK_MAX:
            flush()
        cur.append((uid, text, d))
        cur_len += dur + (GAP if len(cur) > 1 else 0)
    flush()
    return blocks


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--force-synth", action="store_true")
    args = ap.parse_args()
    out = CORPUS_DIR
    rng = np.random.default_rng(SEED)

    # ---- real speech
    sel = pick_librispeech(rng)
    real = [(u, t, load16k(f)) for u, t, f, _ in sel]
    (MANIFEST_DIR / "librispeech_subset.tsv").write_text(
        "\n".join(f"{u}\t{t}" for u, t, _ in real) + "\n", encoding="utf8")

    # ---- latency clips (clean real speech, exact lengths)
    lat = {}
    long_audio = np.concatenate([np.concatenate([np.zeros(int(0.3 * 16000), np.float32), a]) for _, _, a in real])
    for secs in (3, 10, 30):
        a = long_audio[: secs * 16000]
        p = out / "latency" / f"lat_{secs}s.wav"
        write16(p, a)
        lat[str(secs)] = {"path": str(p), "audio_secs": secs, "sha256": sha256_file(p)}

    # ---- entity clips (SYNTHETIC)
    ent_raw = out / "entity_raw"
    if args.force_synth or not (ent_raw / "manifest.json").exists():
        subprocess.check_call(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                               str(Path(__file__).with_name("synth_sapi.ps1")),
                               "-Sentences", str(MANIFEST_DIR / "entity_sentences.json"),
                               "-OutDir", str(ent_raw)])
    em = json.loads((ent_raw / "manifest.json").read_text(encoding="utf-8-sig"))
    ent = [(e["file"], e["text"], load16k(ent_raw / e["file"])) for e in em]
    # one voice after the other (no back-to-back repeats of the same sentence)
    ent.sort(key=lambda t: (t[0].split("_")[1], t[0].split("_")[2]))

    corpus = {"seed": SEED, "librispeech_tarball_sha256": (DL_DIR / "test-clean.sha256").read_text().split()[0]
              if (DL_DIR / "test-clean.sha256").exists() else None,
              "latency": lat, "sets": {}, "silence": {}}
    bdir = out / "blocks"
    for cond in degrade.CONDITIONS:
        use = real if cond == "clean" else real[:DEGRADED_REAL_UTTS]
        corpus["sets"][f"real/{cond}"] = {"synthetic": False,
            "blocks": make_blocks("real", use, cond, SEED + 1, bdir)}
        corpus["sets"][f"entity/{cond}"] = {"synthetic": True,
            "blocks": make_blocks("ent", ent, cond, SEED + 2, bdir)}
    # clean-50 reference subset for paired comparison
    corpus["sets"]["real/clean50"] = {"synthetic": False,
        "blocks": make_blocks("real50", real[:DEGRADED_REAL_UTTS], "clean", SEED + 1, bdir)}

    for name, a in degrade.silence_clips(np.random.default_rng(SEED + 3)).items():
        p = out / "silence" / f"{name}.wav"
        write16(p, a)
        corpus["silence"][name] = {"path": str(p), "audio_secs": len(a) / 16000, "sha256": sha256_file(p)}

    (out / "corpus.json").write_text(json.dumps(corpus, indent=1), encoding="utf8")
    n_blocks = sum(len(s["blocks"]) for s in corpus["sets"].values())
    print(f"corpus ok: {len(real)} real utts, {len(ent)} entity clips, {n_blocks} blocks, "
          f"{len(corpus['silence'])} silence clips -> {out / 'corpus.json'}")
    for k, s in corpus["sets"].items():
        print(f"  {k:18s} {len(s['blocks']):2d} blocks, {sum(b['audio_secs'] for b in s['blocks']):6.0f} s")


if __name__ == "__main__":
    main()
