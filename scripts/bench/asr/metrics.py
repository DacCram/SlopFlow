"""WER / entity recall / hallucination scoring."""
import re

_PUNCT = re.compile(r"[^\w\s']", re.UNICODE)


def normalize(s):
    s = s.lower().replace("-", " ").replace("\u2019", "'")
    s = _PUNCT.sub(" ", s)
    s = re.sub(r"(?<![a-z0-9])'|'(?![a-z0-9])", " ", s)
    return s.split()


def edit_distance(r, h):
    prev = list(range(len(h) + 1))
    for i in range(1, len(r) + 1):
        cur = [i] + [0] * len(h)
        for j in range(1, len(h) + 1):
            cur[j] = min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (r[i - 1] != h[j - 1]))
        prev = cur
    return prev[-1]


def wer_counts(ref, hyp):
    r, h = normalize(ref), normalize(hyp)
    return edit_distance(r, h), len(r)


def corpus_wer(pairs):
    e = n = 0
    for ref, hyp in pairs:
        a, b = wer_counts(ref, hyp)
        e += a
        n += b
    return (100.0 * e / n) if n else None


def entity_recall(pairs, entities):
    """Exact spelling (case-insensitive) occurrences recovered / occurrences in references."""
    tot = {t: 0 for t in entities}
    hit = {t: 0 for t in entities}
    for ref, hyp in pairs:
        rt, ht = [w.replace("'", "") for w in normalize(ref)], [w.replace("'", "") for w in normalize(hyp)]
        for t in entities:
            tl = t.lower()
            nr, nh = rt.count(tl), ht.count(tl)
            tot[t] += nr
            hit[t] += min(nr, nh)
    n = sum(tot.values())
    return (100.0 * sum(hit.values()) / n if n else None), {t: (hit[t], tot[t]) for t in entities}


def is_hallucination(text):
    return len(normalize(text)) > 0
