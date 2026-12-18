"""Deterministic audio degradations (float32, 16 kHz mono). See BENCHMARKS section 3."""
import numpy as np
from scipy import signal

SR = 16000


def speech_rms(x, frame=320):
    """RMS over active frames (frames within 40 dB of the loudest frame)."""
    n = len(x) // frame
    if n == 0:
        return float(np.sqrt(np.mean(x ** 2) + 1e-12))
    f = x[: n * frame].reshape(n, frame)
    r = np.sqrt((f ** 2).mean(axis=1) + 1e-14)
    act = r > r.max() * 10 ** (-40 / 20)
    return float(np.sqrt((f[act] ** 2).mean() + 1e-14))


def to_dbfs_rms(x, target_dbfs):
    cur = speech_rms(x)
    return x * (10 ** (target_dbfs / 20) / max(cur, 1e-9))


def msbc_like(x, rng):
    sos = signal.butter(8, 7500, btype="low", fs=SR, output="sos")
    return signal.sosfiltfilt(sos, x).astype(np.float32)


def cvsd_like(x, rng):
    sos = signal.butter(6, [300, 3400], btype="band", fs=SR, output="sos")
    y = signal.sosfiltfilt(sos, x)
    y8 = signal.resample_poly(y, 1, 2)          # 16 kHz -> 8 kHz
    y16 = signal.resample_poly(y8, 2, 1)        # back to 16 kHz
    return y16[: len(x)].astype(np.float32)


def quiet(x, rng, dbfs=-35.0):
    return to_dbfs_rms(x, dbfs).astype(np.float32)


def mumble(x, rng):
    """About -6 dB/oct tilt above 2 kHz and 0.85x level."""
    X = np.fft.rfft(x)
    f = np.fft.rfftfreq(len(x), 1 / SR)
    g = np.ones_like(f)
    hi = f > 2000
    g[hi] = 2000.0 / f[hi]                       # amplitude ~1/f == -6 dB/oct
    return (np.fft.irfft(X * g, n=len(x)) * 0.85).astype(np.float32)


def packet_loss(x, rng, frame_ms=7.5):
    fl = int(round(SR * frame_ms / 1000))
    y = x.copy()
    nfr = len(x) // fl
    rate = rng.uniform(0.01, 0.03)
    k = max(1, int(round(nfr * rate)))
    for i in rng.choice(nfr, size=min(k, nfr), replace=False):
        y[i * fl:(i + 1) * fl] = 0
    return y


def pink_noise(n, rng):
    w = rng.standard_normal(n)
    W = np.fft.rfft(w)
    f = np.fft.rfftfreq(n, 1 / SR)
    f[0] = f[1]
    W /= np.sqrt(f)
    p = np.fft.irfft(W, n=n)
    return p / (np.sqrt((p ** 2).mean()) + 1e-12)


def low_snr(x, rng, snr_db=5.0):
    s = speech_rms(x)
    noise = pink_noise(len(x), rng) * s / (10 ** (snr_db / 20))
    return (x + noise).astype(np.float32)


CONDITIONS = {
    "clean": lambda x, rng: x.astype(np.float32),
    "mSBC": msbc_like,
    "CVSD": cvsd_like,
    "quiet": quiet,
    "mumble": mumble,
    "packetloss": packet_loss,
    "lowsnr5": low_snr,
}


def silence_clips(rng, secs=(5, 10)):
    out = {}
    for s in secs:
        n = int(s * SR)
        out[f"silence_digital_{s}s"] = np.zeros(n, np.float32)
        hiss = rng.standard_normal(n)
        out[f"silence_hiss60_{s}s"] = (hiss / np.sqrt((hiss ** 2).mean()) * 10 ** (-60 / 20)).astype(np.float32)
        # Bluetooth-like crackle: faint hiss with sparse short clicks and dropouts
        base = rng.standard_normal(n) * 10 ** (-66 / 20)
        for _ in range(int(s * 6)):
            p = rng.integers(0, n - 200)
            L = rng.integers(8, 80)
            base[p:p + L] += rng.standard_normal(L) * 10 ** (-24 / 20)
        out[f"silence_crackle_{s}s"] = np.clip(base, -1, 1).astype(np.float32)
    return out
