//! Deterministic transcript cleanup: fillers, stutters, false starts, spoken self-corrections,
//! spoken punctuation, sentence capitalisation, final punctuation, unambiguous numbers.
//!
//! Everything is intentionally conservative: when a rule is ambiguous the text is left alone.
//! Negations are never removed by filler/stutter rules. `literal == true` (terminals/code)
//! restricts the pass to whitespace + stutter fixes (no restyling, no punctuation, no caps).

const NL: &str = "\u{0}NL";
const PARA: &str = "\u{0}PARA";

/// Lower-case word core: trims non-alphanumerics from both ends (inner apostrophes kept).
pub(crate) fn core(tok: &str) -> String {
    tok.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

fn trailing(tok: &str) -> &str {
    let end = tok.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
    &tok[end..]
}

fn ends_sentence(tok: &str) -> bool {
    let t = trailing(tok);
    t.contains('.') || t.contains('?') || t.contains('!')
}

fn is_nl(tok: &str) -> bool {
    tok == NL || tok == PARA
}

// ---------------------------------------------------------------------------------------------
// Number words (shared with the validator)
// ---------------------------------------------------------------------------------------------

/// Value of a single number word (`zero`..`nineteen`, tens, `hundred`, `thousand`).
pub(crate) fn number_word_value(w: &str) -> Option<u64> {
    Some(match w {
        "zero" => 0,
        "one" => 1,
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        "eleven" => 11,
        "twelve" => 12,
        "thirteen" => 13,
        "fourteen" => 14,
        "fifteen" => 15,
        "sixteen" => 16,
        "seventeen" => 17,
        "eighteen" => 18,
        "nineteen" => 19,
        "twenty" => 20,
        "thirty" => 30,
        "forty" => 40,
        "fifty" => 50,
        "sixty" => 60,
        "seventy" => 70,
        "eighty" => 80,
        "ninety" => 90,
        "hundred" => 100,
        "thousand" => 1000,
        _ => return None,
    })
}

/// Greedy parse of a valid compound number at the start of `words` (lower-case cores).
/// Returns `(value, words_consumed)`. `zero` is never part of a compound.
pub(crate) fn parse_number_run(words: &[String]) -> Option<(u64, usize)> {
    let mut total = 0u64;
    let mut cur = 0u64;
    let mut used = 0usize;
    let mut seen_thousand = false;
    for w in words {
        let Some(v) = number_word_value(w) else { break };
        let ok = match v {
            0 => false,
            1..=19 => {
                (cur % 100 == 0) || (cur % 10 == 0 && cur % 100 >= 20 && (1..=9).contains(&v))
            }
            20..=90 => cur % 100 == 0,
            100 => (1..=9).contains(&cur),
            1000 => cur > 0 && !seen_thousand,
            _ => false,
        };
        if !ok {
            break;
        }
        match v {
            100 => cur *= 100,
            1000 => {
                total += cur * 1000;
                cur = 0;
                seen_thousand = true;
            }
            _ => cur += v,
        }
        used += 1;
    }
    if used == 0 {
        None
    } else {
        Some((total + cur, used))
    }
}

// ---------------------------------------------------------------------------------------------
// Pipeline
// ---------------------------------------------------------------------------------------------

/// Clean a raw ASR transcript. See module docs.
pub fn clean(raw: &str, literal: bool) -> String {
    let mut toks: Vec<String> = raw.split_whitespace().map(|s| s.to_string()).collect();
    if toks.is_empty() {
        return String::new();
    }
    if literal {
        remove_stutters(&mut toks);
        return toks.join(" ");
    }
    resolve_self_corrections(&mut toks);
    remove_fillers(&mut toks);
    remove_stutters(&mut toks);
    apply_spoken_punctuation(&mut toks);
    format_numbers(&mut toks);
    finalize(&mut toks);
    join(&toks)
}

fn join(toks: &[String]) -> String {
    let mut out = String::new();
    for t in toks {
        if t == NL {
            out = out.trim_end().to_string();
            out.push('\n');
        } else if t == PARA {
            out = out.trim_end().to_string();
            out.push_str("\n\n");
        } else {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            out.push_str(t);
        }
    }
    out.trim().to_string()
}

// --- self corrections ------------------------------------------------------------------------

fn class_of(c: &str) -> Option<&'static str> {
    const DAYS: &[&str] = &[
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    const MONTHS: &[&str] = &[
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    if c.is_empty() {
        None
    } else if c.chars().all(|x| x.is_ascii_digit()) || number_word_value(c).is_some() {
        Some("num")
    } else if DAYS.contains(&c) {
        Some("day")
    } else if MONTHS.contains(&c) {
        Some("month")
    } else {
        None
    }
}

/// Marker kinds: (cores, needs_alignment_strict)
const MARKERS: &[(&[&str], bool)] = &[
    (&["scratch", "that"], false),
    (&["no", "wait"], false),
    (&["wait", "no"], false),
    (&["i", "mean"], true),
];

fn resolve_self_corrections(toks: &mut Vec<String>) {
    for _ in 0..6 {
        let cores: Vec<String> = toks.iter().map(|t| core(t)).collect();
        let mut changed = false;
        'scan: for i in 0..cores.len() {
            for (m, strict) in MARKERS {
                if i + m.len() > cores.len()
                    || !m.iter().enumerate().all(|(k, w)| cores[i + k] == *w)
                {
                    continue;
                }
                let m_end = i + m.len(); // first token of the correction
                                         // Segment start: after the last sentence boundary before the marker.
                let seg_start = (0..i)
                    .rev()
                    .find(|&k| ends_sentence(&toks[k]) || is_nl(&toks[k]))
                    .map(|k| k + 1)
                    .unwrap_or(0);
                let is_scratch = m[0] == "scratch";
                if is_scratch {
                    // Drop the marker and the clause before it.
                    toks.drain(seg_start..m_end);
                    changed = true;
                    break 'scan;
                }
                if m_end >= cores.len() || i == seg_start {
                    continue; // nothing to align against
                }
                let y0 = &cores[m_end];
                let y1 = cores.get(m_end + 1);
                // 1. anchor: last same word within the last 6 words of the segment.
                let lo = i.saturating_sub(6).max(seg_start);
                let anchor = (lo..i).rev().find(|&k| cores[k] == *y0);
                if let Some(a) = anchor {
                    let class_ok = if *strict {
                        match (
                            y1.and_then(|c| class_of(c)),
                            cores.get(a + 1).and_then(|c| class_of(c)),
                        ) {
                            (Some(x), Some(y)) => x == y,
                            _ => false,
                        }
                    } else {
                        true
                    };
                    if class_ok {
                        toks.drain(a..m_end);
                        changed = true;
                        break 'scan;
                    }
                }
                // 2. same-class substitution of the single previous word.
                if let (Some(cy), Some(cp)) = (class_of(y0), class_of(&cores[i - 1])) {
                    if cy == cp && i > seg_start {
                        toks.drain(i - 1..m_end);
                        changed = true;
                        break 'scan;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
}

// --- fillers ---------------------------------------------------------------------------------

/// Hesitation sounds, in any stretched spelling ASR produces: um/umm/ummm, uh/uhh/uhm,
/// er/err/erm/errm, ah/ahh/ahm, eh, hm/hmm, mm/mmm.
fn is_filler(word: &str) -> bool {
    fn shape(w: &str, first: char, rest: &[char], tail: &[char]) -> bool {
        let mut it = w.chars().peekable();
        let mut n = 0;
        while it.peek() == Some(&first) {
            it.next();
            n += 1;
        }
        if n == 0 {
            return false;
        }
        let mut body = 0;
        while it.peek().is_some_and(|c| rest.contains(c)) {
            it.next();
            body += 1;
        }
        if body == 0 {
            return false;
        }
        it.all(|c| tail.contains(&c))
    }
    if word.is_empty() || !word.chars().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    shape(word, 'u', &['h', 'm'], &['m'])
        || shape(word, 'e', &['r'], &['m'])
        || shape(word, 'a', &['h'], &['m'])
        || shape(word, 'e', &['h'], &[])
        || shape(word, 'h', &['m'], &[])
        || (word.len() >= 2 && word.chars().all(|c| c == 'm'))
}

fn carry_terminal(toks: &mut [String], idx_prev: Option<usize>, removed: &str) {
    let tr = trailing(removed);
    let term: String = tr
        .chars()
        .filter(|c| matches!(c, '.' | '?' | '!'))
        .collect();
    if let (Some(p), false) = (idx_prev, term.is_empty()) {
        if !ends_sentence(&toks[p]) {
            let base = toks[p].trim_end_matches([',', ';']).to_string();
            toks[p] = format!("{base}{}", &term[..1]);
        }
    }
}

fn remove_fillers(toks: &mut Vec<String>) {
    let mut i = 0;
    while i < toks.len() {
        let c = core(&toks[i]);
        // "to err" is the verb, not a hesitation.
        let verb_err = c == "err" && i > 0 && core(&toks[i - 1]) == "to";
        if is_filler(&c) && !verb_err {
            let removed = toks.remove(i);
            carry_terminal(toks, i.checked_sub(1), &removed);
            continue;
        }
        // ", you know," (comma-delimited only)
        if c == "you" && i + 1 < toks.len() && core(&toks[i + 1]) == "know" {
            let know_tr = trailing(&toks[i + 1]).to_string();
            let prev_ok = i == 0 || {
                let p = trailing(&toks[i - 1]);
                p.contains(',') || ends_sentence(&toks[i - 1])
            };
            let you_clean = trailing(&toks[i]).is_empty();
            if prev_ok && you_clean && (know_tr.contains(',') || ends_sentence(&toks[i + 1])) {
                let removed = toks[i + 1].clone();
                toks.drain(i..i + 2);
                carry_terminal(toks, i.checked_sub(1), &removed);
                continue;
            }
        }
        // ", like," (comma on both sides)
        if c == "like"
            && i > 0
            && trailing(&toks[i - 1]).contains(',')
            && trailing(&toks[i]).contains(',')
            && i + 1 < toks.len()
        {
            toks.remove(i);
            continue;
        }
        i += 1;
    }
}

// --- stutters --------------------------------------------------------------------------------

/// Words that may legitimately repeat; never de-duplicated (includes all negations).
const KEEP_REPEAT: &[&str] = &[
    "that", "had", "no", "not", "never", "very", "so", "bye", "ha", "haha", "really", "yeah",
    "yes", "okay", "ok", "tick", "knock", "blah", "far", "long", "much", "many", "more", "little",
    "nope", "please", "thank", "thanks", "boom",
];

fn remove_stutters(toks: &mut Vec<String>) {
    // Partial-word stutters: "wh- what", "I- I".
    let mut i = 0;
    while i + 1 < toks.len() {
        let t = &toks[i];
        if t.ends_with('-') && t.len() > 1 && t[..t.len() - 1].chars().all(|c| c.is_alphabetic()) {
            let stem = core(&t[..t.len() - 1]);
            if core(&toks[i + 1]).starts_with(&stem) && !stem.is_empty() {
                toks.remove(i);
                continue;
            }
        }
        i += 1;
    }
    // Repeated 3- and 2-grams ("we should we should go").
    for n in [3usize, 2] {
        let mut i = 0;
        while i + 2 * n <= toks.len() {
            let a: Vec<String> = toks[i..i + n].iter().map(|t| core(t)).collect();
            let b: Vec<String> = toks[i + n..i + 2 * n].iter().map(|t| core(t)).collect();
            let clean_boundary = !toks[i..i + n - 1].iter().any(|t| ends_sentence(t))
                && !ends_sentence(&toks[i + n - 1]);
            let all_keep = a.iter().all(|w| KEEP_REPEAT.contains(&w.as_str()));
            let has_digit = a.iter().any(|w| w.chars().any(|c| c.is_ascii_digit()));
            if a == b
                && a.iter().all(|w| !w.is_empty())
                && clean_boundary
                && !all_keep
                && !has_digit
            {
                toks.drain(i..i + n);
                continue;
            }
            i += 1;
        }
    }
    // Repeated single words.
    let mut i = 0;
    while i + 1 < toks.len() {
        let a = core(&toks[i]);
        let b = core(&toks[i + 1]);
        if !a.is_empty()
            && a == b
            && !a.chars().any(|c| c.is_ascii_digit())
            && !KEEP_REPEAT.contains(&a.as_str())
            && number_word_value(&a).is_none()
            && !ends_sentence(&toks[i])
            && (a.chars().count() > 1 || a == "i" || a == "a")
        {
            toks.remove(i);
            continue;
        }
        i += 1;
    }
}

// --- spoken punctuation ----------------------------------------------------------------------

/// If the previous word is one of these, "period"/"comma"/... is a noun, not a command.
const NOUN_CONTEXT: &[&str] = &[
    "the", "a", "an", "this", "that", "these", "those", "my", "your", "our", "their", "his", "her",
    "its", "of", "for", "in", "during", "every", "each", "last", "first", "second", "third",
    "next", "same", "whole", "one", "no", "any", "some", "which", "what", "time", "trial", "grace",
    "that's", "is", "was", "are", "to", "with", "and", "or", "full",
];

fn apply_spoken_punctuation(toks: &mut Vec<String>) {
    let mut i = 0;
    while i < toks.len() {
        let c0 = core(&toks[i]);
        let c1 = toks.get(i + 1).map(|t| core(t)).unwrap_or_default();
        let c2 = toks.get(i + 2).map(|t| core(t)).unwrap_or_default();
        // (tokens consumed, replacement)
        let m: Option<(usize, &str)> = match (c0.as_str(), c1.as_str()) {
            ("new", "paragraph") => Some((2, PARA)),
            ("newline", _) => Some((1, NL)),
            ("new", "line") => Some((2, NL)),
            ("full", "stop") => Some((2, ".")),
            ("question", "mark") => Some((2, "?")),
            ("exclamation", "point") | ("exclamation", "mark") => Some((2, "!")),
            ("period", _) => Some((1, ".")),
            ("comma", _) => Some((1, ",")),
            _ => None,
        };
        let Some((used, rep)) = m else {
            i += 1;
            continue;
        };
        let next_core = if used == 1 { &c1 } else { &c2 };
        let is_nl_cmd = rep == NL || rep == PARA;
        let prev = i.checked_sub(1).map(|p| core(&toks[p]));
        let has_prev_word = prev.is_some() && !is_nl(&toks[i - 1]);
        // Noun usage checks.
        let noun_ctx = prev
            .as_deref()
            .map(|p| NOUN_CONTEXT.contains(&p) && !(rep == "." && p == "full"))
            .unwrap_or(false);
        let followed_by_of = next_core == "of" || next_core == "splice" || next_core == "separated";
        let ok = if is_nl_cmd {
            // "a new line" / "the new line" are nouns
            !noun_ctx && (rep == PARA || next_core != "item" && next_core != "of")
        } else {
            has_prev_word && !noun_ctx && !followed_by_of
        };
        if !ok {
            i += 1;
            continue;
        }
        if is_nl_cmd {
            if i > 0 {
                // swallow stray trailing comma on the previous token
                let p = toks[i - 1].trim_end_matches(',').to_string();
                toks[i - 1] = p;
            }
            toks.splice(i..i + used, [rep.to_string()]);
            i += 1;
        } else {
            let base = toks[i - 1]
                .trim_end_matches([',', ';', '.', '?', '!'])
                .to_string();
            toks[i - 1] = format!("{base}{rep}");
            // keep trailing punctuation the command token itself carried ("period.")
            toks.drain(i..i + used);
        }
    }
}

// --- numbers ---------------------------------------------------------------------------------

fn format_numbers(toks: &mut Vec<String>) {
    // Expand hyphenated number words: "twenty-three" -> "twenty" "three".
    let mut expanded: Vec<String> = Vec::with_capacity(toks.len());
    for t in toks.drain(..) {
        let parts: Vec<&str> = t.split('-').collect();
        if parts.len() == 2
            && number_word_value(&core(parts[0])).is_some()
            && number_word_value(&core(parts[1])).is_some()
            && trailing(parts[0]).is_empty()
        {
            expanded.push(parts[0].to_string());
            expanded.push(parts[1].to_string());
        } else {
            expanded.push(t);
        }
    }
    *toks = expanded;

    let mut i = 0;
    while i < toks.len() {
        if is_nl(&toks[i]) || number_word_value(&core(&toks[i])).is_none() {
            i += 1;
            continue;
        }
        // Collect the run; punctuation is only allowed on the last token.
        let mut cores: Vec<String> = Vec::new();
        let mut j = i;
        while j < toks.len() && !is_nl(&toks[j]) {
            let c = core(&toks[j]);
            if number_word_value(&c).is_none() {
                break;
            }
            cores.push(c);
            j += 1;
            if !trailing(&toks[j - 1]).is_empty() {
                break;
            }
        }
        let Some((val, used)) = parse_number_run(&cores) else {
            i += 1;
            continue;
        };
        let last = i + used - 1;
        let tr = trailing(&toks[last]).to_string();
        let pct = used >= 1
            && tr.is_empty()
            && toks
                .get(last + 1)
                .map(|t| core(t) == "percent")
                .unwrap_or(false);
        if used >= 2 || pct {
            let mut text = val.to_string();
            let mut end = last;
            let mut tail = tr;
            if pct {
                text.push('%');
                end = last + 1;
                tail = trailing(&toks[end]).to_string();
            }
            toks.splice(i..=end, [format!("{text}{tail}")]);
        }
        i += 1;
    }
}

// --- capitalisation + final punctuation ----------------------------------------------------

const ABBREV: &[&str] = &["e.g", "i.e", "etc", "vs", "mr", "mrs", "ms", "dr", "inc"];

fn capitalise(tok: &str) -> String {
    let mut chars = tok.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let rest: String = chars.collect();
    if !first.is_alphabetic()
        || !first.is_lowercase()
        || rest.chars().any(|c| c.is_uppercase())
        || tok.contains('@')
        || tok.contains('/')
        || tok.contains('\\')
        || tok
            .trim_end_matches(|c: char| !c.is_alphanumeric())
            .contains('.')
    {
        return tok.to_string();
    }
    first.to_uppercase().collect::<String>() + &rest
}

fn is_question(words: &[String]) -> bool {
    if words.len() < 2 || words.len() > 20 {
        return false;
    }
    const WH: &[&str] = &[
        "who", "what", "when", "where", "why", "how", "which", "whose",
    ];
    const AUX: &[&str] = &[
        "is", "are", "was", "were", "do", "does", "did", "can", "could", "would", "should", "will",
    ];
    const PRON: &[&str] = &[
        "i", "you", "we", "they", "he", "she", "there", "anyone", "someone", "anybody",
    ];
    let w0 = words[0].as_str();
    let w1 = words[1].as_str();
    let wh_contr = WH
        .iter()
        .any(|w| w0 == format!("{w}'s") || w0 == format!("{w}s"));
    (WH.contains(&w0) && AUX.contains(&w1)) || wh_contr || (AUX.contains(&w0) && PRON.contains(&w1))
}

fn looks_like_url_or_path(tok: &str) -> bool {
    let t = tok.trim_end_matches(|c: char| !c.is_alphanumeric());
    t.contains('@')
        || t.contains('/')
        || t.contains('\\')
        || t.contains("://")
        || t.split('.').count() > 1 && t.split('.').all(|p| !p.is_empty())
}

fn finalize(toks: &mut [String]) {
    let mut cap_next = true;
    for t in toks.iter_mut() {
        if is_nl(t) {
            cap_next = true;
            continue;
        }
        let c = core(t);
        // Pronoun "I" and its contractions.
        if c == "i" || ["i'm", "i'll", "i've", "i'd"].contains(&c.as_str()) {
            let tr = trailing(t).to_string();
            let body = t[..t.len() - tr.len()].to_string();
            let fixed = format!(
                "I{}",
                &body[body
                    .char_indices()
                    .nth(1)
                    .map(|x| x.0)
                    .unwrap_or(body.len())..]
            );
            *t = format!("{fixed}{tr}");
        } else if cap_next {
            *t = capitalise(t);
        }
        let stripped = core(t.trim_end_matches('.'));
        cap_next = ends_sentence(t) && !ABBREV.contains(&stripped.as_str());
    }
    // Final punctuation.
    let Some(last_idx) = toks.iter().rposition(|t| !is_nl(t)) else {
        return;
    };
    let tr = trailing(&toks[last_idx]).to_string();
    if tr.contains('.')
        || tr.contains('?')
        || tr.contains('!')
        || tr.contains(':')
        || tr.contains(';')
    {
        return;
    }
    if looks_like_url_or_path(&toks[last_idx]) && !tr.contains(',') {
        return;
    }
    // Last sentence words for the question heuristic.
    let start = (0..last_idx)
        .rev()
        .find(|&k| is_nl(&toks[k]) || ends_sentence(&toks[k]))
        .map(|k| k + 1)
        .unwrap_or(0);
    let words: Vec<String> = toks[start..=last_idx]
        .iter()
        .filter(|t| !is_nl(t))
        .map(|t| core(t))
        .collect();
    let mark = if is_question(&words) { "?" } else { "." };
    let base = toks[last_idx].trim_end_matches(',').to_string();
    toks[last_idx] = format!("{base}{mark}");
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn empty_and_whitespace() {
        assert_eq!(clean("", false), "");
        assert_eq!(clean("   \n ", false), "");
    }

    #[test]
    fn removes_fillers() {
        assert_eq!(
            clean("um so uh I think we should go", false),
            "So I think we should go."
        );
        assert_eq!(clean("well, um, that works", false), "Well, that works.");
        assert_eq!(
            clean("erm so err I was ummm going to ahh say", false),
            "So I was going to say."
        );
        assert_eq!(clean("Uhh, hmm, eh, call Sam", false), "Call Sam.");
    }

    #[test]
    fn filler_shapes_do_not_eat_words() {
        for w in [
            "um", "ummm", "uhm", "uh", "er", "err", "errm", "ah", "ahh", "eh", "hmm", "mm",
        ] {
            assert!(super::is_filler(w), "{w}");
        }
        for w in [
            "a", "am", "art", "era", "ear", "umbrella", "hum", "ham", "her", "uber", "aha", "huh",
            "m", "e", "u", "ahead", "erase", "emm a",
        ] {
            assert!(!super::is_filler(w), "{w}");
        }
        assert_eq!(clean("to err is human", false), "To err is human.");
    }

    #[test]
    fn removes_comma_delimited_you_know_and_like() {
        assert_eq!(
            clean("it was, you know, pretty good", false),
            "It was, pretty good."
        );
        assert_eq!(
            clean("it was, like, pretty good", false),
            "It was, pretty good."
        );
    }

    #[test]
    fn keeps_meaningful_like_and_you_know() {
        assert_eq!(clean("i like pizza", false), "I like pizza.");
        assert_eq!(
            clean("do you know the answer", false),
            "Do you know the answer?"
        );
        assert_eq!(
            clean("you know what i mean", false),
            "You know what I mean."
        );
    }

    #[test]
    fn removes_stutters() {
        assert_eq!(
            clean("I I think we we should go", false),
            "I think we should go."
        );
        assert_eq!(clean("wh- what time is it", false), "What time is it.");
        assert_eq!(clean("we should we should go", false), "We should go.");
    }

    #[test]
    fn keeps_legit_repeats_and_negations() {
        assert_eq!(
            clean("i know that that is wrong", false),
            "I know that that is wrong."
        );
        assert_eq!(
            clean("no no no that is not it", false),
            "No no no that is not it."
        );
        assert_eq!(
            clean("I do not not want it", false),
            "I do not not want it."
        );
    }

    #[test]
    fn self_correction_anchor() {
        assert_eq!(
            clean("let's meet at 3, no wait, at 4", false),
            "Let's meet at 4."
        );
        assert_eq!(
            clean("send it to John no wait to Mary", false),
            "Send it to Mary."
        );
    }

    #[test]
    fn self_correction_class_substitution() {
        assert_eq!(
            clean("the meeting is on tuesday no wait wednesday", false),
            "The meeting is on wednesday."
        );
    }

    #[test]
    fn scratch_that_drops_clause() {
        assert_eq!(
            clean("we ship friday. buy milk scratch that call mom", false),
            "We ship friday. Call mom."
        );
    }

    #[test]
    fn i_mean_is_conservative() {
        assert_eq!(clean("i mean it was fine", false), "I mean it was fine.");
        assert_eq!(clean("at 3 i mean at 4", false), "At 4.");
    }

    #[test]
    fn spoken_punctuation() {
        assert_eq!(
            clean("hello comma how are you question mark", false),
            "Hello, how are you?"
        );
        assert_eq!(
            clean("first line new line second line", false),
            "First line\nSecond line."
        );
        assert_eq!(
            clean("done full stop next thing", false),
            "Done. Next thing."
        );
        assert_eq!(clean("a b new paragraph c", false), "A b\n\nC.");
    }

    #[test]
    fn spoken_punctuation_noun_usage_untouched() {
        assert_eq!(
            clean("a period of rest is needed", false),
            "A period of rest is needed."
        );
        assert_eq!(clean("use the comma here", false), "Use the comma here.");
    }

    #[test]
    fn capitalisation_and_final_punctuation() {
        assert_eq!(
            clean("hello there. how are you", false),
            "Hello there. How are you?"
        );
        assert_eq!(clean("i'm sure i'll go", false), "I'm sure I'll go.");
        assert_eq!(clean("already done!", false), "Already done!");
        assert_eq!(
            clean("see https://example.com/a", false),
            "See https://example.com/a"
        );
    }

    #[test]
    fn preserves_mixed_case_tokens() {
        assert_eq!(clean("iPhone is great", false), "iPhone is great.");
        assert_eq!(clean("ask PwC about AC113", false), "Ask PwC about AC113.");
    }

    #[test]
    fn number_formatting_only_when_unambiguous() {
        assert_eq!(clean("twenty three apples", false), "23 apples.");
        assert_eq!(clean("one hundred and five", false), "100 and five.");
        assert_eq!(clean("fifteen percent off", false), "15% off.");
        assert_eq!(clean("one of them", false), "One of them.");
        assert_eq!(clean("a c one one three", false), "A c one one three.");
        assert_eq!(clean("twenty-three", false), "23.");
        assert_eq!(clean("two thousand twenty four", false), "2024.");
    }

    #[test]
    fn literal_mode_only_whitespace_and_stutters() {
        assert_eq!(clean("git  commit  commit -m um", true), "git commit -m um");
        assert_eq!(clean("ls   -la", true), "ls -la");
        assert_eq!(clean("hello comma world", true), "hello comma world");
    }

    #[test]
    fn never_drops_negations_in_filler_pass() {
        assert_eq!(clean("um I do not like it", false), "I do not like it.");
        assert_eq!(
            clean("I can't, you know, do that", false),
            "I can't, do that."
        );
    }
}
