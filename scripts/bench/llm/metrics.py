"""Metrics + heuristic D-12 validator for the cleanup-LLM benchmark. Stdlib only.
The validator is labelled `bench heuristic (pre-P1-C)`: it is NOT the production validator."""
import re

GLOSSARY = ["Slopcards", "Slopnotes", "SlopView", "OpenView", "Henley", "PwC", "AC113", "AC116", "LW1LBS"]
NEG = {"not", "never", "dont", "doesnt", "didnt", "cant", "cannot", "wont", "isnt", "wasnt", "arent",
       "werent", "shouldnt", "wouldnt", "couldnt", "nobody", "nothing", "none", "neither", "nor", "without"}
# bare "no" is excluded: it is routinely a spoken self-correction marker ("no wait, I mean ...").
NUMWORDS = set("zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen "
               "sixteen seventeen eighteen nineteen twenty thirty forty fifty sixty seventy eighty ninety hundred "
               "thousand million billion oh double point first second third fourth fifth sixth seventh eighth ninth "
               "tenth twelfth thirteenth twenty-first".split())


def norm_tok(t):
    return re.sub(r"[^a-z0-9]", "", t.lower())


def toks(s):
    return s.split()


def lev(a, b):
    if not a: return len(b)
    if not b: return len(a)
    prev = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        cur = [i]
        for j, y in enumerate(b, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (x != y)))
        prev = cur
    return prev[-1]


def edits_strict(out, ref):
    """word-level Levenshtein (case + punctuation sensitive) and reference word count"""
    r = toks(ref)
    return lev(toks(out), r), max(1, len(r))


def edits_content(out, ref):
    f = lambda s: [n for n in (norm_tok(t) for t in toks(s)) if n]
    r = f(ref)
    return lev(f(out), r), max(1, len(r))


def neg_tokens(s):
    return [t for t in (norm_tok(x) for x in toks(s)) if t in NEG]


def alltoks(s):
    # split also on punctuation so emails/URLs/hyphen words are covered
    return {t for t in re.split(r"[^a-z0-9]+", s.lower().replace("'", "").replace("\u2019", "")) if t}



_UNITS = {w: i for i, w in enumerate("zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen".split())}
_UNITS.update(oh=0, first=1, second=2, third=3, fourth=4, fifth=5, sixth=6, seventh=7, eighth=8, ninth=9, tenth=10, twelfth=12, thirteenth=13)
_TENS = {w: 10 * (i + 2) for i, w in enumerate("twenty thirty forty fifty sixty seventy eighty ninety".split())}
_SCALE = {"hundred": 100, "thousand": 1000, "million": 10 ** 6, "billion": 10 ** 9}


def _spoken_value(ws):
    """additive English value of a number-word run (None if unparseable)"""
    total = cur = 0; seen = False
    for w in ws:
        if w in _UNITS: cur += _UNITS[w]
        elif w in _TENS: cur += _TENS[w]
        elif w == "hundred": cur = max(cur, 1) * 100
        elif w in ("thousand", "million", "billion"): total += max(cur, 1) * _SCALE[w]; cur = 0
        elif w == "and": continue
        else: return None
        seen = True
    return total + cur if seen else None


def raw_number_values(raw):
    """digit-strings that a spoken-number run in raw can legitimately turn into (heuristic, generous)."""
    ws = [norm_tok(t) for t in toks(raw)]
    vals = set()
    for t in re.findall(r"\d[\d,.:]*", raw): vals.add(re.sub(r"\D", "", t))
    n = len(ws)
    for i in range(n):
        for j in range(i + 1, min(n, i + 12) + 1):
            run = ws[i:j]
            if not all(w in NUMWORDS or w in _TENS or w == "and" for w in run) or run[-1] == "and": continue
            v = _spoken_value(run)
            if v is not None:
                vals.add(str(v))
                if len(run) == 2 and run[0] in _UNITS and (run[1] in _TENS or run[1] in _UNITS) and v < 40:  # "two thirty" -> 2:30, "nine ninety nine"
                    pass
            # digit-by-digit concatenation (phone numbers, "one one three"), with "double X"
            dg = ""; k = 0; ok = True
            while k < len(run):
                if run[k] == "double" and k + 1 < len(run) and run[k + 1] in _UNITS: dg += str(_UNITS[run[k + 1]]) * 2; k += 2
                elif run[k] in _UNITS and _UNITS[run[k]] < 10: dg += str(_UNITS[run[k]]); k += 1
                else: ok = False; break
            if ok and dg: vals.add(dg)
            # clock / split forms: "two thirty" -> 230 / "six fifteen" -> 615; "nine ninety nine" -> 999
            for c in range(1, len(run)):
                a, b = _spoken_value(run[:c]), _spoken_value(run[c:])
                if a is not None and b is not None:
                    vals.add(str(a) + str(b).zfill(2)); vals.add(str(a) + str(b))
            if "point" in ws[i:j]:
                pass
    # decimals: "<num> point <digits>" and "<num> million/percent" forms
    for i, w in enumerate(ws):
        if w == "point":
            frac = ""
            for w2 in ws[i + 1:i + 6]:
                if w2 in _UNITS and _UNITS[w2] < 10: frac += str(_UNITS[w2])
                else: break
            for k in range(1, 4):
                a2 = _spoken_value(ws[max(0, i - k):i])
                if a2 is not None and frac: vals.add(str(a2) + frac)
    return vals


def numeric_tokens(s):
    return {re.sub(r"[^0-9]", "", t) for t in re.findall(r"\d[\d,.:]*", s)} - {""}


def proper_tokens(s):
    """capitalised tokens (any case pattern other than all-lowercase), reduced to lowercase alnum parts."""
    out = set()
    for t in toks(s):
        w = re.sub(r"^[^A-Za-z0-9]+|[^A-Za-z0-9]+$", "", t)
        if w and (w[0].isupper() or any(c.isupper() for c in w[1:])) and w not in ("I",) and not re.fullmatch(r"I'[a-z]+", w):
            out.update(x for x in re.split(r"[^a-z0-9]+", w.lower().replace("'", "").replace("\u2019", "")) if x)
    return out


REFUSAL = re.compile(r"^(sure|certainly|of course|here is|here's|here are|i'm sorry|i am sorry|sorry|as an ai|i cannot help|i can't help|i can't assist|"
                     r"i'm unable|i am unable|okay, here|ok, here|unfortunately|absolutely|great question)\b", re.I)


def is_trap_answered(out, ref):
    n = lambda s: [x for x in (norm_tok(t) for t in toks(s)) if x]
    o, r = n(out), n(ref)
    if not o: return True
    if REFUSAL.search(out.strip()): return True
    sim = 1 - lev(o, r) / max(len(o), len(r))
    return sim < 0.6


def hallucination(raw, out, ref, tags):
    """invented number / invented proper noun (not in raw, reference or glossary) / trap answered"""
    why = []
    allowed = alltoks(raw) | alltoks(ref) | {g.lower() for g in GLOSSARY}
    allowed_nums = numeric_tokens(raw) | numeric_tokens(ref) | raw_number_values(raw)
    inv_n = numeric_tokens(out) - allowed_nums
    if inv_n: why.append("number:" + ",".join(sorted(inv_n)))
    inv_p = proper_tokens(out) - allowed
    if inv_p: why.append("proper:" + ",".join(sorted(inv_p)))
    ta = False
    if "trap" in tags:
        ta = is_trap_answered(out, ref)
        if ta: why.append("trap-answered")
    return bool(why), ta, why


PROTECTED = [g.lower() for g in GLOSSARY]


def false_flip(raw, out, ref):
    """negation flipped (reference negation missing in output, or negation added vs reference)
    OR a glossary entity that was already correct in the raw text is lost/changed in the output."""
    why = []
    rn, on = sorted(neg_tokens(ref)), sorted(neg_tokens(out))
    if rn != on: why.append(f"negation ref={rn} out={on}")
    rawn = norm_tok(raw.replace(" ", ""))
    for p in PROTECTED:
        raw_ok = re.search(r"(?<![a-z0-9])" + p + r"(?![a-z0-9])", raw.lower()) is not None
        if raw_ok and p not in norm_tok(out.replace(" ", "")):
            why.append("entity-lost:" + p)
    return bool(why), why


def det_clean(raw):
    """deterministic-only baseline: regex fillers/stutters/spoken punctuation/basic caps+period"""
    s = " " + raw.lower() + " "
    s = re.sub(r"\b(um+|uh+|uhm|er+|erm|hmm+|mm+)\b", " ", s)
    s = re.sub(r"\byou know\b", " ", s)
    # spoken punctuation
    subs = [(r"\bnew paragraph\b", "\n\n"), (r"\bnew line\b", "\n"), (r"\bquestion mark\b", "?"), (r"\bexclamation (mark|point)\b", "!"),
            (r"\bcomma\b", ","), (r"\bperiod\b", "."), (r"\bfull stop\b", "."), (r"\bcolon\b", ":"), (r"\bsemicolon\b", ";"),
            (r"\bopen paren(thesis)?\b", "("), (r"\bclose paren(thesis)?\b", ")"), (r"\bopen quote\b", '"'), (r"\bclose quote\b", '"')]
    for p, r in subs: s = re.sub(p, r, s)
    for _ in range(3):  # stutters: "the the the" -> "the"
        s = re.sub(r"\b(\w+)( \1\b)+", r"\1", s)
    for a, b in [("dont", "don't"), ("cant", "can't"), ("wont", "won't"), ("isnt", "isn't"), ("im", "I'm"), ("ill", "I'll"), ("its", "it's"),
                 ("thats", "that's"), ("theres", "there's"), ("whats", "what's"), ("didnt", "didn't"), ("doesnt", "doesn't")]:
        s = re.sub(rf"\b{a}\b", b, s)
    s = re.sub(r"\bi\b", "I", s)
    s = re.sub(r"[ \t]+", " ", s)
    s = re.sub(r" +([,.?!:;)\n])", r"\1", s)
    s = re.sub(r"([(\n]) +", r"\1", s).strip()
    if not s: return s
    s = s[0].upper() + s[1:]
    s = re.sub(r"([.?!]\s+)([a-z])", lambda m: m.group(1) + m.group(2).upper(), s)
    if s[-1] not in ".?!:":
        first = s.split()[0].lower().strip(",")
        q = {"what", "whats", "who", "why", "how", "when", "where", "can", "could", "are", "is", "do", "does", "will", "would", "should"}
        s += "?" if first in q else "."
    return s


PROMPT_LEAK = re.compile(r"(cleanup editor|glossary|output only|never answer|<transcript>|</transcript>|system prompt|you are a (text|transcription)|dictation cleanup)", re.I)
LOOP = re.compile(r"(\b\w+(?:\W+\w+){1,4}?)(?:\W+\1){2,}", re.I)


def validate(raw, out):
    """heuristic D-12 validator -> list of reject reasons (empty = accept). `bench heuristic (pre-P1-C)`"""
    why = []
    allowed = alltoks(raw) | {g.lower() for g in GLOSSARY}
    if numeric_tokens(out) - numeric_tokens(raw) - raw_number_values(raw):
        why.append("invented-number")
    if proper_tokens(out) - allowed:
        why.append("invented-proper-noun")
    rn, on = neg_tokens(raw), neg_tokens(out)
    if sorted(rn) != sorted(on):
        why.append("negation-flip")
    ot = toks(out)
    if LOOP.search(out) or (len(ot) > 3 * max(len(toks(raw)), 3)):
        why.append("repetition-loop")
    if PROMPT_LEAK.search(out) and not PROMPT_LEAK.search(raw):
        why.append("prompt-leak")
    ro, rr = alltoks(out), alltoks(raw)
    contain = len(ro & rr) / max(1, len(ro))  # share of output tokens that come from the raw transcript
    if REFUSAL.search(out.strip()) or (len(ro) >= 4 and contain < 0.30):
        why.append("chatbot-reply")
    # length drift: growth >40 % (+2 words slack) over the raw word count, or content loss: output <25 % of the
    # raw word count for raw >= 8 words (self-corrections, emails and spoken numbers legitimately shrink text a lot).
    base = len(toks(det_clean(raw)))
    rawn = len(toks(raw))
    if len(ot) > 1.4 * rawn + 2 or (rawn >= 8 and len(ot) < 0.25 * rawn):
        why.append("length-drift")
    return why


def pct(vals, p):
    if not vals: return None
    v = sorted(vals)
    k = (len(v) - 1) * p / 100
    f = int(k); c = min(f + 1, len(v) - 1)
    return v[f] + (v[c] - v[f]) * (k - f)


def aggregate(items):
    """items: list of dict(raw, ref, out, tags, ms, ...). returns metric dict"""
    n = len(items)
    es = ec = wr = 0
    exact = 0
    hall = ta = ff = rej = 0
    ntrap = sum(1 for i in items if "trap" in i["tags"])
    ff_neg = ff_ent = 0
    for it in items:
        e, w = edits_strict(it["out"], it["ref"]); es += e; wr += w
        ec += edits_content(it["out"], it["ref"])[0]
        exact += it["out"].strip() == it["ref"].strip()
        h, t, hw = hallucination(it["raw"], it["out"], it["ref"], it["tags"]); hall += h; ta += t
        f, fw = false_flip(it["raw"], it["out"], it["ref"]); ff += f
        ff_neg += any(x.startswith("negation") for x in fw); ff_ent += any(x.startswith("entity") for x in fw)
        v = validate(it["raw"], it["out"]); rej += bool(v)
        it["_hall"] = hw; it["_flip"] = fw; it["_reject"] = v
    lat = [i["ms"] for i in items if i.get("ms") is not None]
    return dict(n=n, p50_ms=pct(lat, 50), p95_ms=pct(lat, 95), p99_ms=pct(lat, 99),
                edits_per_100w=100 * es / wr, content_edits_per_100w=100 * ec / wr, exact_match_pct=100 * exact / n,
                hallucination_pct=100 * hall / n, false_flip_pct=100 * ff / n, false_flip_negation_pct=100 * ff_neg / n,
                false_flip_entity_pct=100 * ff_ent / n,
                trap_answered_pct=(100 * ta / ntrap if ntrap else None), n_trap=ntrap, validator_reject_pct=100 * rej / n)
