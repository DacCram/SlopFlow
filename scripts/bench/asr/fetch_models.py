"""Download the catalog's Q8_0 GGUFs (pinned revision) and verify catalog SHA-256.

Files land in <bench>/models/. Resumable. Only huggingface.co URLs from the catalog.
"""
import sys, argparse, requests
from common import *


def fetch(mid):
    mf = model_file(mid)
    dest = MODELS_DIR / mf["filename"]
    MODELS_DIR.mkdir(parents=True, exist_ok=True)
    if dest.exists() and dest.stat().st_size == mf["size"] and sha256_file(dest) == mf["sha256"]:
        print(f"[ok] {mid}: already present and verified"); return dest
    part = dest.with_suffix(".gguf.part")
    have = part.stat().st_size if part.exists() else 0
    hdr = {"Range": f"bytes={have}-"} if have else {}
    print(f"[dl] {mid}: {mf['url']} ({mf['size']/1e6:.0f} MB, resume at {have})", flush=True)
    with requests.get(mf["url"], headers=hdr, stream=True, timeout=60) as r:
        if r.status_code == 416:
            have = 0
        r.raise_for_status()
        mode = "ab" if (have and r.status_code == 206) else "wb"
        with open(part, mode) as fh:
            for chunk in r.iter_content(1 << 20):
                fh.write(chunk)
    got = sha256_file(part)
    if got != mf["sha256"]:
        part.unlink()
        raise SystemExit(f"SHA-256 mismatch for {mid}: {got} != {mf['sha256']}")
    part.replace(dest)
    print(f"[ok] {mid}: sha256 verified {got}")
    return dest


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("models", nargs="*", default=DEFAULT_MODELS)
    for m in ap.parse_args().models:
        fetch(m)
