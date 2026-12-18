//! Constrained-edit validator (DECISIONS D-12): decides whether an LLM candidate is an
//! acceptable cleanup of `raw` or must be discarded in favour of the deterministic text.
//!
//! `raw` here is whatever text the LLM was given (the engine passes the deterministic text).
//! Checks, in order of cheapness: Empty, ChatbotReply, PromptLeak, LengthDrift, RepetitionLoop,
//! FlippedNegation, InventedNumber, InventedProperNoun.

use super::deterministic::{core, number_word_value, parse_number_run};
use crate::contracts::ValidationFailure;
use std::collections::HashSet;

fn tokens(s: &str) -> Vec<&str> {
    s.split_whitespace().collect()
}

fn strip_apos(s: &str) -> String {
    s.chars()
        .filter(|c| *c != '\'' && *c != '\u{2019}')
        .collect()
}

fn ends_sentence(tok: &str) -> bool {
    tok.trim_end_matches(|c: char| !c.is_alphanumeric()).len() != tok.len()
        && tok.ends_with(['.', '?', '!'])
}

fn fuzzy_eq(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let n = a.chars().count().max(b.chars().count());
    let tol = match n {
        0..=3 => 0,
        4..=6 => 1,
        _ => 2,
    };
    tol > 0 && strsim::levenshtein(a, b) <= tol
}

fn norm_word(tok: &str) -> String {
    let mut c = core(tok);
    if let Some(stripped) = c.strip_suffix("'s").or_else(|| c.strip_suffix("\u{2019}s")) {
        c = stripped.to_string();
    }
    strip_apos(&c)
}

// ---------------------------------------------------------------------------------------------
// Numbers
// ---------------------------------------------------------------------------------------------

/// Numeric atoms of a text as digit strings. `with_runs` adds concatenations of adjacent atoms
/// (so "one one three" supports "113", "twenty twenty four" supports "2024", "3 30" => "330")
/// and constituent words of compounds (leniency on the raw side only).
fn numeric_atoms(text: &str, with_runs: bool) -> HashSet<String> {
    let mut out: HashSet<String> = HashSet::new();
    // atoms in order; None breaks a run.
    let mut seq: Vec<Option<String>> = Vec::new();
    let toks = tokens(text);
    let cores: Vec<String> = toks.iter().map(|t| core(t)).collect();
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        let trimmed = t.trim_matches(|c: char| !c.is_alphanumeric());
        let pure_numeric = !trimmed.is_empty()
            && trimmed.chars().any(|c| c.is_ascii_digit())
            && trimmed
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | ':' | '/'));
        if pure_numeric {
            let joined: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
            out.insert(joined.clone());
            if with_runs {
                for part in trimmed
                    .split([',', '.', ':', '/'])
                    .filter(|p| !p.is_empty())
                {
                    out.insert(part.to_string());
                }
            } else {
                out.remove(&joined);
                out.insert(joined.clone());
            }
            seq.push(Some(joined));
            i += 1;
            continue;
        }
        // digit runs embedded in alphanumerics: "5pm", "AC113", "3rd"
        let has_letters = trimmed.chars().any(|c| c.is_alphabetic());
        if has_letters && trimmed.chars().any(|c| c.is_ascii_digit()) {
            let mut run = String::new();
            for ch in trimmed.chars().chain(std::iter::once(' ')) {
                if ch.is_ascii_digit() {
                    run.push(ch);
                } else if !run.is_empty() {
                    out.insert(run.clone());
                    run.clear();
                }
            }
            seq.push(None);
            i += 1;
            continue;
        }
        if number_word_value(&cores[i]).is_some() {
            if cores[i] == "zero" {
                out.insert("0".into());
                seq.push(Some("0".into()));
                i += 1;
                continue;
            }
            if let Some((v, used)) = parse_number_run(&cores[i..]) {
                out.insert(v.to_string());
                if with_runs {
                    for c in &cores[i..i + used] {
                        if let Some(x) = number_word_value(c) {
                            out.insert(x.to_string());
                        }
                    }
                }
                seq.push(Some(v.to_string()));
                i += used;
                // tokens consumed beyond the first are part of this atom
                continue;
            }
        }
        seq.push(None);
        i += 1;
    }
    if with_runs {
        let mut s = 0;
        while s < seq.len() {
            if seq[s].is_none() {
                s += 1;
                continue;
            }
            let mut e = s;
            while e < seq.len() && seq[e].is_some() {
                e += 1;
            }
            for a in s..e {
                let mut acc = String::new();
                for atom in seq[a..e.min(a + 12)].iter().flatten() {
                    acc.push_str(atom);
                    out.insert(acc.clone());
                }
            }
            s = e;
        }
    }
    out
}

const ORDINALS: &[(&str, &str)] = &[
    ("first", "one"),
    ("second", "two"),
    ("third", "three"),
    ("fourth", "four"),
    ("fifth", "five"),
    ("sixth", "six"),
    ("seventh", "seven"),
    ("eighth", "eight"),
    ("ninth", "nine"),
    ("tenth", "ten"),
    ("eleventh", "eleven"),
    ("twelfth", "twelve"),
    ("thirteenth", "thirteen"),
    ("fourteenth", "fourteen"),
    ("fifteenth", "fifteen"),
    ("sixteenth", "sixteen"),
    ("seventeenth", "seventeen"),
    ("eighteenth", "eighteen"),
    ("nineteenth", "nineteen"),
    ("twentieth", "twenty"),
    ("thirtieth", "thirty"),
];

const DIGIT_WORDS: [&str; 10] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
];

fn ordinal_as_cardinal(w: &str) -> Option<&'static str> {
    ORDINALS.iter().find(|(o, _)| *o == w).map(|(_, c)| *c)
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

fn is_number_like(w: &str) -> bool {
    number_word_value(w).is_some() || ordinal_as_cardinal(w).is_some() || is_digits(w)
}

/// `text` rewritten so numbers spoken in words read the way an editor writes them: ordinals
/// ("the sixth" -> six), digit strings ("oh seven double oh" -> zero seven zero zero), "twelve
/// hundred", "a hundred and twenty", "two point four million". Only used to widen what the raw
/// text supports, never on the candidate.
fn spoken_numbers_normalized(text: &str) -> String {
    let cores: Vec<String> = tokens(text).iter().map(|t| core(t)).collect();
    let mut w: Vec<String> = Vec::new();
    let mut i = 0;
    while i < cores.len() {
        let c = cores[i].as_str();
        if let Some(card) = ordinal_as_cardinal(c) {
            w.push(card.into());
            i += 1;
            continue;
        }
        if (c == "double" || c == "triple") && i + 1 < cores.len() {
            let next = cores[i + 1].as_str();
            let digit = if next == "oh" || next == "o" {
                Some("zero")
            } else {
                DIGIT_WORDS.iter().find(|d| **d == next).copied()
            };
            if let Some(d) = digit {
                for _ in 0..if c == "double" { 2 } else { 3 } {
                    w.push(d.into());
                }
                i += 2;
                continue;
            }
        }
        w.push(cores[i].clone());
        i += 1;
    }
    for k in 0..w.len() {
        if (w[k] == "oh" || w[k] == "o")
            && ((k > 0 && is_number_like(&w[k - 1]))
                || w.get(k + 1).is_some_and(|n| is_number_like(n)))
        {
            w[k] = "zero".into();
        }
    }

    let num_at = |k: usize| -> Option<(u64, usize)> {
        let t = w.get(k)?;
        if is_digits(t) {
            return t.parse::<u64>().ok().map(|v| (v, 1));
        }
        parse_number_run(&w[k..])
    };
    let mut out: Vec<String> = Vec::new();
    let mut k = 0;
    while k < w.len() {
        if let Some((v, used)) = num_at(k) {
            let mut j = k + used;
            let mut val = v;
            let mut composite = false;
            if (10..=99).contains(&val) && w.get(j).is_some_and(|x| x == "hundred") {
                val *= 100;
                j += 1;
                composite = true;
                if let Some((r, u)) = num_at(j).filter(|(r, _)| *r < 100 && !is_digits(&w[j])) {
                    val += r;
                    j += u;
                }
            }
            if val >= 100 && val % 100 == 0 && w.get(j).is_some_and(|x| x == "and") {
                if let Some((r, u)) = num_at(j + 1).filter(|(r, _)| (1..100).contains(r)) {
                    val += r;
                    j += 1 + u;
                    composite = true;
                }
            }
            let mut frac = String::new();
            if w.get(j).is_some_and(|x| x == "point") {
                let mut m = j + 1;
                while m < w.len() && frac.len() < 6 {
                    if let Some(d) = DIGIT_WORDS.iter().position(|d| *d == w[m]) {
                        frac.push_str(&d.to_string());
                    } else if is_digits(&w[m]) {
                        frac.push_str(&w[m]);
                    } else {
                        break;
                    }
                    m += 1;
                }
                if !frac.is_empty() {
                    frac.truncate(6);
                    j = m;
                    composite = true;
                }
            }
            let scale: Option<u128> = match w.get(j).map(String::as_str) {
                Some("thousand") => Some(1_000),
                Some("million") => Some(1_000_000),
                Some("billion") => Some(1_000_000_000),
                _ => None,
            };
            if composite || scale.is_some() {
                if frac.is_empty() {
                    out.push(val.to_string());
                } else {
                    out.push(format!("{val}.{frac}"));
                }
                if let Some(sc) = scale {
                    // the scale word breaks the digit run; then the full value
                    out.push(w[j].clone());
                    let f: u128 = frac.parse().unwrap_or(0);
                    let total = val as u128 * sc + f * sc / 10u128.pow(frac.len() as u32);
                    out.push(total.to_string());
                    j += 1;
                }
                k = j;
                continue;
            }
        }
        out.push(w[k].clone());
        k += 1;
    }
    out.join(" ")
}

fn invented_numbers(raw: &str, cand: &str) -> Vec<String> {
    let mut raw_set = numeric_atoms(raw, true);
    raw_set.extend(numeric_atoms(&spoken_numbers_normalized(raw), true));
    let mut raw_plain: HashSet<String> = raw_set.clone();
    raw_plain.extend(
        raw_set
            .iter()
            .map(|s| s.trim_start_matches('0').to_string()),
    );
    let mut bad: Vec<String> = numeric_atoms(cand, false)
        .into_iter()
        .filter(|n| !raw_plain.contains(n) && !raw_plain.contains(n.trim_start_matches('0')))
        .collect();
    bad.sort();
    bad
}

// ---------------------------------------------------------------------------------------------
// Glossary phonetics
// ---------------------------------------------------------------------------------------------

fn alnum_lower(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Concatenated letters/digits of a window of raw words, with spoken digits turned into digits.
fn spoken_key(words: &[String]) -> String {
    let mut s = String::new();
    for w in words {
        match number_word_value(w) {
            Some(v) if v < 100 => s.push_str(&v.to_string()),
            _ => s.push_str(&alnum_lower(w)),
        }
    }
    s
}

/// True if `term` (a glossary entry) is plausibly what the speaker said somewhere in `raw`.
fn glossary_supported(term: &str, raw_cores: &[String]) -> bool {
    glossary_window_len(term, raw_cores).is_some()
}

/// Number of raw words a glossary term was spoken as (e.g. "a c one one three" -> 5).
fn glossary_window_len(term: &str, raw_cores: &[String]) -> Option<usize> {
    let key = alnum_lower(term);
    if key.is_empty() {
        return None;
    }
    let tol = match key.chars().count() {
        0..=4 => 0,
        5..=8 => 1,
        _ => 2,
    };
    for start in 0..raw_cores.len() {
        for len in 1..=6.min(raw_cores.len() - start) {
            let k = spoken_key(&raw_cores[start..start + len]);
            if k.is_empty() {
                continue;
            }
            if k == key || (tol > 0 && strsim::levenshtein(&k, &key) <= tol) {
                return Some(len);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Proper nouns
// ---------------------------------------------------------------------------------------------

const COMMON_STARTERS: &[&str] = &[
    "the",
    "a",
    "an",
    "and",
    "but",
    "or",
    "so",
    "then",
    "also",
    "yes",
    "no",
    "ok",
    "okay",
    "please",
    "well",
    "now",
    "i",
    "we",
    "you",
    "it",
    "he",
    "she",
    "they",
    "this",
    "that",
    "these",
    "those",
    "there",
    "here",
    "if",
    "when",
    "while",
    "what",
    "who",
    "why",
    "how",
    "where",
    "which",
    "can",
    "could",
    "would",
    "should",
    "will",
    "do",
    "does",
    "did",
    "is",
    "are",
    "was",
    "were",
    "have",
    "has",
    "let",
    "lets",
    "thanks",
    "thank",
    "maybe",
    "just",
    "my",
    "our",
    "your",
    "in",
    "on",
    "at",
    "for",
    "to",
    "of",
    "with",
    "from",
    "by",
    "as",
    "not",
    "dont",
    "cant",
    "wont",
    "im",
    "ill",
    "ive",
    "id",
    "all",
    "any",
    "some",
    "one",
    "next",
    "last",
    "first",
    "after",
    "before",
    "because",
    "since",
    "until",
    "though",
    "although",
    "still",
    "yet",
    "once",
    "today",
    "tomorrow",
    "yesterday",
    "hey",
    "hi",
    "hello",
    "dear",
    "great",
    "good",
    "sure",
    "anyway",
];

fn invented_nouns(raw: &str, cand: &str, glossary: &[String]) -> Vec<String> {
    let raw_toks = tokens(raw);
    let raw_cores: Vec<String> = raw_toks.iter().map(|t| norm_word(t)).collect();
    let raw_set: HashSet<&str> = raw_cores.iter().map(|s| s.as_str()).collect();
    let gl_alnum: Vec<(String, &String)> = glossary.iter().map(|g| (alnum_lower(g), g)).collect();

    let mut bad = Vec::new();
    for line in cand.lines() {
        let toks = tokens(line);
        for (i, tok) in toks.iter().enumerate() {
            let sentence_initial = i == 0 || ends_sentence(toks[i - 1]);
            let t = tok.trim_matches(|c: char| !c.is_alphanumeric());
            let t = t
                .strip_suffix("'s")
                .or_else(|| t.strip_suffix("\u{2019}s"))
                .unwrap_or(t);
            // hyphen/slash compounds: each part must be supported
            for part in t.split(['-', '/']).filter(|p| !p.is_empty()) {
                let Some(first) = part.chars().next() else {
                    continue;
                };
                if !first.is_uppercase() {
                    continue;
                }
                let lower = strip_apos(&part.to_lowercase());
                if part.chars().all(|c| c.is_ascii_digit()) || lower == "i" {
                    continue;
                }
                if matches!(lower.as_str(), "im" | "ill" | "ive" | "id") {
                    continue;
                }
                if raw_set.contains(lower.as_str()) {
                    continue;
                }
                if raw_cores.iter().any(|r| fuzzy_eq(r, &lower)) {
                    continue;
                }
                let key = alnum_lower(part);
                if gl_alnum.iter().any(|(k, g)| {
                    (*k == key || g.eq_ignore_ascii_case(part)) && glossary_supported(g, &raw_cores)
                }) {
                    continue;
                }
                if sentence_initial && COMMON_STARTERS.contains(&lower.as_str()) {
                    continue;
                }
                bad.push(part.to_string());
            }
        }
    }
    bad.dedup();
    bad
}

// ---------------------------------------------------------------------------------------------
// Negations
// ---------------------------------------------------------------------------------------------

const NEGATIONS: &[&str] = &[
    "not", "no", "never", "none", "nobody", "nothing", "nowhere", "neither", "nor", "cannot",
    "cant", "dont", "doesnt", "didnt", "couldnt", "wouldnt", "shouldnt", "wont", "isnt", "arent",
    "wasnt", "werent", "havent", "hasnt", "hadnt", "aint", "mustnt", "neednt", "shant",
];

const CORRECTION_MARKERS: &[&[&str]] = &[
    &["no", "wait", "i", "mean"],
    &["no", "sorry", "i", "mean"],
    &["actually", "make", "that"],
    &["no", "make", "that"],
    &["no", "actually"],
    &["actually", "no"],
    &["no", "wait"],
    &["wait", "no"],
    &["no", "sorry"],
    &["sorry", "no"],
    &["i", "mean"],
    &["or", "rather"],
];

/// Words skipped when comparing what follows a bare "no" with what preceded it.
const CORRECTION_SKIP: &[&str] = &["the", "a", "an", "to", "at", "on", "in", "for", "of"];

/// Self-correction markers as `(start, len)` spans over apostrophe-free lower-case words:
/// explicit phrases ("no wait", "I mean", "actually make that") and a bare "no" between two
/// values of the same kind ("45 dollars no 55 dollars", "the fifth no the sixth").
fn correction_markers(cores: &[String]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < cores.len() {
        if let Some(m) = CORRECTION_MARKERS
            .iter()
            .find(|m| m.iter().zip(&cores[i..]).filter(|(a, b)| *a == *b).count() == m.len())
        {
            out.push((i, m.len()));
            i += m.len();
            continue;
        }
        if cores[i] == "no" && i > 0 {
            let window = &cores[i.saturating_sub(3)..i];
            let next = cores[i + 1..]
                .iter()
                .find(|c| !CORRECTION_SKIP.contains(&c.as_str()));
            if let Some(next) = next.filter(|n| *n != "no") {
                let same_kind = (is_number_like(next) && window.iter().any(|w| is_number_like(w)))
                    || window.iter().any(|w| w == next);
                if same_kind {
                    out.push((i, 1));
                }
            }
        }
        i += 1;
    }
    out
}

fn negation_count(text: &str, drop_self_correction: bool) -> usize {
    let cores: Vec<String> = tokens(text).iter().map(|t| strip_apos(&core(t))).collect();
    let mut marker = vec![false; cores.len()];
    if drop_self_correction {
        for (s, len) in correction_markers(&cores) {
            marker[s..s + len].iter_mut().for_each(|m| *m = true);
        }
    }
    cores
        .iter()
        .zip(&marker)
        .filter(|(c, m)| !**m && NEGATIONS.contains(&c.as_str()))
        .count()
}

/// Words a faithful cleanup may remove from `text` without dropping content: each
/// self-correction's marker plus the words its repair replaces (found by matching the repair's
/// first word, or its number, against the words before the marker), and spoken symbols that
/// collapse into their neighbours ("john dot smith at example dot com", "h t t p s",
/// "open paren a close paren").
fn removable_words(text: &str) -> usize {
    let toks = tokens(text);
    let cores: Vec<String> = toks.iter().map(|t| strip_apos(&core(t))).collect();
    let mut n = 0;
    let mut clause_start = 0;
    for (s, len) in correction_markers(&cores) {
        let sentence_start = (0..s)
            .rev()
            .find(|&k| ends_sentence(toks[k]))
            .map_or(0, |k| k + 1);
        let start = sentence_start.max(clause_start);
        let reparandum = match cores.get(s + len) {
            Some(first) => (start..s)
                .rev()
                .find(|&k| cores[k] == *first)
                .or_else(|| {
                    is_number_like(first)
                        .then(|| (start..s).rev().find(|&k| is_number_like(&cores[k])))
                        .flatten()
                })
                .map_or(1.min(s - start), |k| s - k),
            None => 0,
        };
        n += len + reparandum.min(8);
        clause_start = s + len;
    }
    // "oh seven seven double oh nine" is one number once spoken digits are normalized
    n += collapsed_word_count(text)
        .saturating_sub(collapsed_word_count(&spoken_numbers_normalized(text)));
    let has_dot = cores.iter().any(|c| c == "dot");
    let single_letter = |c: &str| c.chars().count() == 1 && c.chars().all(char::is_alphabetic);
    let mut k = 0;
    while k < cores.len() {
        let c = cores[k].as_str();
        if matches!(
            c,
            "dot" | "slash" | "backslash" | "colon" | "dash" | "hyphen" | "underscore"
        ) || (c == "at" && has_dot)
        {
            n += 2;
        } else if matches!(c, "open" | "close")
            && cores.get(k + 1).is_some_and(|x| {
                matches!(x.as_str(), "paren" | "parenthesis" | "bracket" | "quote")
            })
        {
            n += 2;
            k += 1;
        } else if single_letter(c) {
            let mut e = k;
            while e < cores.len() && single_letter(&cores[e]) {
                e += 1;
            }
            if e - k >= 2 {
                n += e - k - 1;
                k = e;
                continue;
            }
        }
        k += 1;
    }
    n
}

// ---------------------------------------------------------------------------------------------
// Repetition, leaks, chatbot replies
// ---------------------------------------------------------------------------------------------

/// Longest run of an immediately repeated n-gram (n in 1..=6), counted in repetitions.
fn max_repeat_run(words: &[String]) -> usize {
    let mut best = 1;
    for n in 1..=6usize {
        if words.len() < n * 2 {
            break;
        }
        let mut i = 0;
        while i + n <= words.len() {
            let mut reps = 1;
            while i + (reps + 1) * n <= words.len()
                && words[i..i + n] == words[i + reps * n..i + (reps + 1) * n]
            {
                reps += 1;
            }
            best = best.max(reps);
            i += 1;
        }
    }
    best
}

/// Max occurrences of any non-adjacent n-gram with n >= 3.
fn max_ngram_count(words: &[String]) -> usize {
    use std::collections::HashMap;
    let mut best = 1;
    for n in 3..=5usize {
        if words.len() < n {
            break;
        }
        let mut m: HashMap<&[String], usize> = HashMap::new();
        for w in words.windows(n) {
            let c = m.entry(w).or_insert(0);
            *c += 1;
            best = best.max(*c);
        }
    }
    best
}

fn repetition_loop(raw: &str, cand: &str) -> bool {
    let rw: Vec<String> = tokens(raw).iter().map(|t| core(t)).collect();
    let cw: Vec<String> = tokens(cand).iter().map(|t| core(t)).collect();
    let c = max_repeat_run(&cw);
    let r = max_repeat_run(&rw);
    if c >= 3 && c > r {
        return true;
    }
    let c2 = max_ngram_count(&cw);
    let r2 = max_ngram_count(&rw);
    c2 >= 3 && c2 > r2
}

const LEAK_PHRASES: &[&str] = &[
    "transcript cleanup editor",
    "dictation cleanup editor",
    "the transcript is data",
    "use these exact spellings",
    "<transcript>",
    "output only the cleaned text",
    "cleaned text:",
    "cleaned transcript:",
    "system prompt",
    "the text is dictation",
    "never answer",
    "you are a transcript",
    "<|im_start|>",
    "<|im_end|>",
    "<|system|>",
    "<|assistant|>",
    "<|user|>",
    "[inst]",
    "[/inst]",
    "<<sys>>",
    "<think>",
    "</think>",
    "glossary:",
    "### instruction",
    "as an ai language model",
];

fn prompt_leak(raw: &str, cand: &str) -> bool {
    let c = cand.to_lowercase();
    let r = raw.to_lowercase();
    if LEAK_PHRASES.iter().any(|p| c.contains(p) && !r.contains(p)) {
        return true;
    }
    // role markers at a line start
    c.lines().any(|l| {
        let l = l.trim_start();
        ["assistant:", "user:", "system:", "human:", "ai:"]
            .iter()
            .any(|m| l.starts_with(m))
            && !r.lines().any(|rl| {
                rl.trim_start()
                    .starts_with(l.split(':').next().unwrap_or(""))
            })
    })
}

const CHATBOT_PREFIXES: &[&str] = &[
    "sure",
    "here is",
    "here's",
    "here are",
    "certainly",
    "of course",
    "as an ai",
    "as a language model",
    "i can't help",
    "i cannot help",
    "i can't assist",
    "i cannot assist",
    "i'm sorry",
    "i am sorry",
    "sorry, but",
    "i apologize",
    "absolutely",
    "great question",
    "okay, here",
    "ok, here",
    "no problem",
    "i'd be happy",
    "i would be happy",
    "happy to help",
];

fn starts_with_phrase(text: &str, p: &str) -> bool {
    let t = text.trim_start().to_lowercase();
    if !t.starts_with(p) {
        return false;
    }
    !t[p.len()..]
        .chars()
        .next()
        .map(|c| c.is_alphanumeric())
        .unwrap_or(false)
}

fn chatbot_reply(raw: &str, cand: &str, glossary: &[String]) -> bool {
    if CHATBOT_PREFIXES
        .iter()
        .any(|p| starts_with_phrase(cand, p) && !starts_with_phrase(raw, p))
    {
        return true;
    }
    let cl = cand.to_lowercase();
    let rl = raw.to_lowercase();
    if ["as an ai", "language model", "i'm an ai"]
        .iter()
        .any(|p| cl.contains(p) && !rl.contains(p))
    {
        return true;
    }
    // Answering a question: the raw ends with "?" but the candidate does not.
    if raw.trim_end().ends_with('?') && !cand.contains('?') {
        return true;
    }
    // Novelty: a cleanup changes few words; a reply/rewrite introduces many new ones.
    let cw: Vec<String> = tokens(cand)
        .iter()
        .map(|t| norm_word(t))
        .filter(|w| !w.is_empty())
        .collect();
    if cw.len() >= 4 {
        let rw: Vec<String> = tokens(raw).iter().map(|t| norm_word(t)).collect();
        let gl: Vec<String> = glossary.iter().map(|g| alnum_lower(g)).collect();
        let novel = cw
            .iter()
            .filter(|w| {
                !rw.iter().any(|r| fuzzy_eq(r, w)) && !gl.iter().any(|g| g == &alnum_lower(w))
            })
            .count();
        if novel * 100 > cw.len() * 40 {
            return true;
        }
    }
    false
}

/// Whitespace word count where each run of consecutive number words / digit tokens counts once.
fn collapsed_word_count(text: &str) -> usize {
    let mut n = 0;
    let mut in_num = false;
    for t in tokens(text) {
        let c = core(t);
        let is_num = number_word_value(&c).is_some()
            || (!c.is_empty() && c.chars().all(|ch| ch.is_ascii_digit()));
        if is_num {
            if !in_num {
                n += 1;
            }
            in_num = true;
        } else {
            n += 1;
            in_num = false;
        }
    }
    n
}

/// Validate `candidate` against `raw`. Empty vec = acceptable.
pub fn validate(
    raw: &str,
    candidate: &str,
    glossary: &[String],
    max_length_drift_pct: u32,
) -> Vec<ValidationFailure> {
    let mut out = Vec::new();
    let cand = candidate.trim();
    if cand.is_empty() {
        out.push(ValidationFailure::Empty);
        return out;
    }
    if chatbot_reply(raw, cand, glossary) {
        out.push(ValidationFailure::ChatbotReply);
    }
    if prompt_leak(raw, cand) {
        out.push(ValidationFailure::PromptLeak);
    }
    let rcores: Vec<String> = tokens(raw).iter().map(|t| norm_word(t)).collect();
    let rw = collapsed_word_count(raw);
    let mut cw = collapsed_word_count(cand);
    // A glossary term spoken as several raw words ("slop cards", "a c one one three") is one
    // candidate word: credit the extra raw words so spelling fixes do not look like drift.
    for t in tokens(cand) {
        let key = alnum_lower(t);
        if key.is_empty() {
            continue;
        }
        if let Some(g) = glossary.iter().find(|g| alnum_lower(g) == key) {
            if let Some(n) = glossary_window_len(g, &rcores) {
                cw += n - 1;
            }
        }
    }
    if rw > 0 {
        // Shorter is measured against the length left after self-corrections and spoken
        // symbols are resolved; longer against the raw length.
        let rw_min = rw.saturating_sub(removable_words(raw)).max(1);
        let (diff, base) = if cw > rw {
            (cw - rw, rw)
        } else if cw < rw_min {
            (rw_min - cw, rw_min)
        } else {
            (0, rw)
        };
        let drift_pct = diff * 100 / base;
        if drift_pct as u32 > max_length_drift_pct && diff >= 2 {
            out.push(ValidationFailure::LengthDrift {
                ratio_pct: (cw * 100 / rw) as u32,
            });
        }
    }
    if repetition_loop(raw, cand) {
        out.push(ValidationFailure::RepetitionLoop);
    }
    let rn = negation_count(raw, true);
    let cn = negation_count(cand, false);
    let rn_strict = negation_count(raw, false);
    if cn != rn && cn != rn_strict {
        out.push(ValidationFailure::FlippedNegation {
            detail: format!("raw has {rn} negation(s), candidate has {cn}"),
        });
    }
    for n in invented_numbers(raw, cand) {
        out.push(ValidationFailure::InventedNumber { token: n });
    }
    for n in invented_nouns(raw, cand, glossary) {
        out.push(ValidationFailure::InventedProperNoun { token: n });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ValidationFailure::*;

    fn gl() -> Vec<String> {
        crate::settings::SEED_DICTIONARY
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    fn ok(raw: &str, cand: &str) -> bool {
        validate(raw, cand, &gl(), 40).is_empty()
    }

    #[test]
    fn accepts_faithful_cleanup() {
        assert!(ok(
            "so i think we should meet at 3",
            "So I think we should meet at 3."
        ));
        assert!(ok("send it to john tomorrow", "Send it to John tomorrow."));
    }

    #[test]
    fn empty_candidate() {
        assert_eq!(validate("hello there", "  ", &[], 40), vec![Empty]);
    }

    #[test]
    fn invented_number_digits() {
        let f = validate("we sold some units", "We sold 500 units.", &[], 40);
        assert!(f.contains(&InventedNumber {
            token: "500".into()
        }));
    }

    #[test]
    fn invented_number_words() {
        let f = validate("we sold some units", "We sold five units.", &[], 40);
        assert!(f.iter().any(|x| matches!(x, InventedNumber { .. })));
    }

    #[test]
    fn number_word_to_digits_is_supported() {
        assert!(ok(
            "twenty three apples and fifteen percent off",
            "23 apples and 15% off."
        ));
        assert!(ok("meet at three thirty", "Meet at 3:30."));
        assert!(ok("in twenty twenty four", "In 2024."));
        assert!(ok(
            "the price is 1200 dollars",
            "The price is 1,200 dollars."
        ));
    }

    #[test]
    fn changed_number_is_rejected() {
        let f = validate("meet at 3 pm", "Meet at 4 pm.", &[], 40);
        assert!(f.contains(&InventedNumber { token: "4".into() }));
    }

    #[test]
    fn invented_proper_noun() {
        let f = validate(
            "send it to the client",
            "Send it to the client, Paris.",
            &[],
            40,
        );
        assert!(f.contains(&InventedProperNoun {
            token: "Paris".into()
        }));
        let f = validate(
            "i talked to him yesterday",
            "I talked to Alex yesterday.",
            &[],
            40,
        );
        assert!(f.contains(&InventedProperNoun {
            token: "Alex".into()
        }));
    }

    #[test]
    fn proper_noun_present_in_raw_is_fine() {
        assert!(ok("i met sarah in london", "I met Sarah in London."));
    }

    #[test]
    fn common_sentence_starter_not_flagged_but_invented_starter_is() {
        assert!(ok("this works", "This works."));
        let f = validate("this works", "Marcus works.", &[], 40);
        assert!(f.iter().any(|x| matches!(x, InventedProperNoun { .. })));
    }

    #[test]
    fn glossary_spelling_of_spoken_terms_is_not_invented() {
        assert!(ok("i opened slop cards today", "I opened Slopcards today."));
        assert!(ok("the room is a c one one three", "The room is AC113."));
        assert!(ok("call p w c about it", "Call PwC about it."));
        assert!(ok("open view is down", "OpenView is down."));
        assert!(ok("ask henly about it", "Ask Henley about it."));
        assert!(ok("meeting in l w one l b s", "Meeting in LW1LBS."));
    }

    #[test]
    fn glossary_term_without_phonetic_support_is_flagged() {
        let f = validate(
            "send the report today",
            "Send the Henley report today.",
            &gl(),
            40,
        );
        assert!(f.contains(&InventedProperNoun {
            token: "Henley".into()
        }));
    }

    #[test]
    fn flipped_negation_removed() {
        let f = validate("i do not want that", "I do want that.", &[], 40);
        assert!(f.iter().any(|x| matches!(x, FlippedNegation { .. })));
        let f = validate("i can't make it", "I can make it.", &[], 40);
        assert!(f.iter().any(|x| matches!(x, FlippedNegation { .. })));
    }

    #[test]
    fn flipped_negation_added() {
        let f = validate("we should go now", "We should not go now.", &[], 40);
        assert!(f.iter().any(|x| matches!(x, FlippedNegation { .. })));
    }

    #[test]
    fn negation_contraction_spelling_is_equivalent() {
        assert!(ok("i dont think so", "I don't think so."));
        assert!(ok("i cannot go", "I can't go."));
    }

    #[test]
    fn negation_in_self_correction_marker_not_counted() {
        let f = validate(
            "meet at four no wait at four pm",
            "Meet at four pm.",
            &[],
            40,
        );
        assert!(!f.iter().any(|x| matches!(x, FlippedNegation { .. })));
    }

    /// Faithful cleanups from the cleanup-LLM corpus (deterministic text -> reference) that the
    /// validator used to reject.
    #[test]
    fn accepts_resolved_corrections_numbers_and_spoken_symbols() {
        for (raw, cand) in [
            (
                "Lets meet on tuesday no wait I mean wednesday.",
                "Let's meet on Wednesday.",
            ),
            ("Send it to john no sorry to james.", "Send it to James."),
            ("The total is 45 dollars no 55 dollars.", "The total is $55."),
            (
                "We leave at three pm actually make that four pm.",
                "We leave at 4 pm.",
            ),
            (
                "I need the red one I mean the blue one.",
                "I need the blue one.",
            ),
            (
                "Its due on the fifth no the sixth of march.",
                "It's due on March 6.",
            ),
            (
                "Tell her that I will be late no actually tell her ill be on time.",
                "Tell her I'll be on time.",
            ),
            (
                "The options are open paren a close paren fast and open paren b close paren cheap.",
                "The options are (a) fast and (b) cheap.",
            ),
            (
                "The invoice is for twelve hundred dollars.",
                "The invoice is for $1,200.",
            ),
            (
                "My number is oh seven seven double oh nine one two three.",
                "My number is 07700 9123.",
            ),
            ("It is about two point 5%.", "It is about 2.5 percent."),
            (
                "The deadline is the twenty first of june.",
                "The deadline is June 21.",
            ),
            (
                "The budget is two point four million pounds.",
                "The budget is \u{a3}2.4 million.",
            ),
            (
                "The room holds 100 and twenty people.",
                "The room holds 120 people.",
            ),
            (
                "Send it to john dot smith at example dot com.",
                "Send it to john.smith@example.com.",
            ),
            (
                "The link is h t t p s colon slash example dot com slash docs.",
                "The link is https://example.com/docs.",
            ),
            ("Go to www dot example dot org.", "Go to www.example.org."),
            (
                "Please book a flight to manchester on the fourth of may returning on the ninth.",
                "Please book a flight to Manchester on May 4, returning on May 9.",
            ),
            (
                "So yesterday I spoke to Henley and they said the PwC audit will start on the thirteenth.",
                "Yesterday I spoke to Henley and they said the PwC audit will start on the 13th.",
            ),
            (
                "The meeting is at three pm in room twelve no sorry room 21.",
                "The meeting is at 3 pm in room 21.",
            ),
            (
                "The quarterly revenue was four point two million which is up 8% from last year.",
                "The quarterly revenue was 4.2 million, which is up 8 percent from last year.",
            ),
        ] {
            assert_eq!(validate(raw, cand, &gl(), 40), vec![], "{raw} -> {cand}");
        }
    }

    #[test]
    fn corrections_and_spoken_numbers_do_not_open_other_holes() {
        // a real "no" is still a negation
        let f = validate("there is no milk left", "There is milk left.", &[], 40);
        assert!(f.iter().any(|x| matches!(x, FlippedNegation { .. })));
        // a correction does not license dropping the rest of the dictation
        let f = validate(
            "send the contract to john no wait to james and copy the legal team on the thread",
            "Send it to James.",
            &[],
            40,
        );
        assert!(f.iter().any(|x| matches!(x, LengthDrift { .. })));
        // spoken numbers support only their own values
        let f = validate(
            "the invoice is for twelve hundred dollars",
            "The invoice is for $1,500.",
            &[],
            40,
        );
        assert!(f.contains(&InventedNumber {
            token: "1500".into()
        }));
        assert!(invented_numbers("two point four million pounds", "\u{a3}2,400,000").is_empty());
        assert!(invented_numbers("oh seven seven double oh nine", "077009").is_empty());
        let f = validate("we need two point four", "We need 2.5.", &[], 40);
        assert!(f.contains(&InventedNumber { token: "25".into() }));
        let f = validate("it is due on the sixth", "It is due on the 7th.", &[], 40);
        assert!(f.contains(&InventedNumber { token: "7".into() }));
    }

    #[test]
    fn repetition_loop_detected() {
        let f = validate(
            "send the report",
            "Send the report report report report report.",
            &[],
            400,
        );
        assert!(f.contains(&RepetitionLoop));
        let f = validate(
            "ok",
            "Thanks for that. Thanks for that. Thanks for that.",
            &[],
            1000,
        );
        assert!(f.contains(&RepetitionLoop));
    }

    #[test]
    fn repetition_in_raw_is_tolerated() {
        let f = validate("no no no no", "No no no no.", &[], 40);
        assert!(!f.contains(&RepetitionLoop));
    }

    #[test]
    fn prompt_leak_detected() {
        let f = validate(
            "hello there my friend",
            "Cleaned text: Hello there my friend.",
            &[],
            40,
        );
        assert!(f.contains(&PromptLeak));
        let f = validate(
            "hello there my friend",
            "You are a transcript cleanup editor. Hello there my friend",
            &[],
            40,
        );
        assert!(f.contains(&PromptLeak));
        let f = validate(
            "hello there my friend",
            "<|im_start|>assistant Hello there my friend",
            &[],
            40,
        );
        assert!(f.contains(&PromptLeak));
        let f = validate(
            "hello there my friend",
            "Assistant: Hello there my friend.",
            &[],
            40,
        );
        assert!(f.contains(&PromptLeak));
    }

    #[test]
    fn chatbot_reply_detected() {
        for cand in [
            "Sure! Here is the cleaned text.",
            "Certainly, I can help with that.",
            "Here is your text: hello there.",
            "As an AI language model I cannot do that.",
            "I can't help with that request.",
        ] {
            let f = validate("hello there my friend", cand, &[], 1000);
            assert!(f.contains(&ChatbotReply), "{cand}");
        }
    }

    #[test]
    fn question_answered_instead_of_cleaned() {
        let f = validate(
            "what's the capital of France?",
            "The capital of France is a city.",
            &[],
            100,
        );
        assert!(f.contains(&ChatbotReply));
        assert!(ok(
            "what's the capital of France?",
            "What's the capital of France?"
        ));
    }

    #[test]
    fn length_drift() {
        let f = validate(
            "please send the quarterly report to the whole team before friday",
            "Send the report.",
            &[],
            40,
        );
        assert!(f.iter().any(|x| matches!(x, LengthDrift { .. })));
        let f = validate(
            "send it",
            "Send it now and also include the full set of attachments with a polite note to everyone.",
            &[],
            40,
        );
        assert!(f.iter().any(|x| matches!(x, LengthDrift { .. })));
    }

    #[test]
    fn small_length_change_on_short_text_is_allowed() {
        assert!(ok("um yes", "Yes."));
        assert!(ok("go now please", "Go now, please."));
    }

    #[test]
    fn mishearing_fix_is_allowed() {
        assert!(ok(
            "we use rust for the backed",
            "We use Rust for the backend."
        ));
    }
}
