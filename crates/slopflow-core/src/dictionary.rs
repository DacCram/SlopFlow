//! Personal dictionary with phonetic-gated ranking (work package P2-A). Pure.
//!
//! # What it does
//! * [`Dictionary::propose`] finds spans of raw ASR text that sound like a dictionary term
//!   ("slap cards" -> `Slopcards`, "a c one one three" -> `AC113`, "hendley" -> `Henley`) and
//!   gives each a [`TermMatch::confidence`] in `0.0..=1.0`.
//! * [`Dictionary::glossary`] ranks the terms by relevance to an utterance, for the cleanup
//!   LLM prompt (most relevant first, padded with the remaining terms up to `k`).
//! * [`Dictionary::apply_confident`] rewrites only the spans at or above
//!   [`APPLY_THRESHOLD`] (deterministic application, no LLM involved).
//!
//! # Term kinds
//! * **Code** (contains an ASCII digit, e.g. `AC113`, `LW1LBS`): matched by *spelling out*. A
//!   span of 1..=8 words matches when its spoken expansion equals the code exactly: digit and
//!   number words ("one one three", "sixteen", "twenty three"), letter names ("pee", "see",
//!   "double you"), single letters and literal fragments ("AC", "ac113"). Exact equality means
//!   ordinary prose can never match by accident. Confidence 0.98.
//! * **Acronym** (<= 5 letters, >= 2 upper-case letters, e.g. `PwC`): same spell-out matcher.
//!   Single literal word 0.97, spelled out 0.95; terms of <= 2 letters are capped at 0.8
//!   because "a b" is ordinary prose.
//! * **Word / compound** (`Slopcards`, `OpenView`, `Henley`): 1..=4 alphabetic words whose
//!   concatenation is phonetically ([`phonetic_similarity`], vowel-insensitive) *and*
//!   orthographically close to the term. Spans containing stop words ("the", "of", ...) never
//!   match. Score = `0.5 + 0.5 * mean(phonetic, orthographic)`, requiring phonetic >= 0.75 and
//!   orthographic >= 0.7.
//!
//! (The brief says 1-4 words; codes and acronyms may need up to 8 spoken words, e.g.
//! "L W one L B S" is six.)
//!
//! # The gate (why ordinary words are not rewritten)
//! A match is only *applied* deterministically when `confidence >= APPLY_THRESHOLD` (0.85):
//! * A span made only of very common English words ("open view", "slow notes") loses
//!   [`COMMON_PENALTY`] (0.25) because it is probably literal prose. The penalty is waived
//!   only when every word is Capitalised and the span is not at a sentence start
//!   ("... the Open View menu"), the ASR's own hint that it is a proper name.
//! * A single common word is never fuzzily matched at all.
//! * Terms of <= 4 letters are capped at 0.7 unless the span equals the term (case aside).
//! * Spans that already equal the term verbatim are not reported (nothing to change).
//!
//! Recommended deterministic threshold: **0.85** ([`APPLY_THRESHOLD`]). Matches in
//! `0.6..0.85` are still returned by `propose` as hints (e.g. for the LLM prompt).

use crate::text::{phonetic_similarity, words};
use std::collections::HashSet;

/// Confidence at or above which a match may be applied without asking an LLM.
pub const APPLY_THRESHOLD: f32 = 0.85;
/// Minimum confidence for `propose` to report a match at all.
pub const MIN_PROPOSE: f32 = 0.6;
/// Penalty for a multi-word span consisting only of very common English words.
pub const COMMON_PENALTY: f32 = 0.25;
/// Default glossary size for the cleanup prompt.
pub const DEFAULT_GLOSSARY_K: usize = 40;

const MAX_CODE_WORDS: usize = 8;
const MAX_WORD_SPAN: usize = 4;

/// A span of the raw ASR text that sounds like a dictionary term.
#[derive(Debug, Clone, PartialEq)]
pub struct TermMatch {
    /// Index (in `text::words(raw_asr)`) of the first word of the span.
    pub start_word: usize,
    /// Index one past the last word of the span (exclusive).
    pub end_word: usize,
    /// The span exactly as it appears in the raw text.
    pub heard: String,
    /// The dictionary term it maps to.
    pub term: String,
    pub confidence: f32,
}

impl TermMatch {
    /// Confident enough to apply deterministically ([`APPLY_THRESHOLD`]).
    pub fn is_confident(&self) -> bool {
        self.confidence >= APPLY_THRESHOLD
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Code,
    Acronym,
    Word,
}

#[derive(Debug, Clone)]
struct Entry {
    term: String,
    /// Lower-case letters+digits only.
    compact: String,
    kind: Kind,
}

#[derive(Debug, Clone)]
pub struct Dictionary {
    entries: Vec<Entry>,
}

struct Tok {
    start: usize,
    end: usize,
    lower: String,
    common: bool,
    stop: bool,
    capitalised: bool,
    sentence_start: bool,
}

fn tokenize(raw: &str) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::new();
    let mut prev_end = 0usize;
    for w in words(raw) {
        let start = w.as_ptr() as usize - raw.as_ptr() as usize;
        let end = start + w.len();
        let gap = &raw[prev_end..start];
        let sentence_start = out.is_empty() || gap.contains(['.', '!', '?', '\n']);
        let lower = w.to_lowercase();
        out.push(Tok {
            start,
            end,
            common: COMMON.contains(&lower.as_str()),
            stop: STOP.contains(&lower.as_str()),
            capitalised: w.chars().next().is_some_and(|c| c.is_uppercase()),
            sentence_start,
            lower,
        });
        prev_end = end;
    }
    out
}

fn classify(term: &str) -> Kind {
    let upper = term.chars().filter(|c| c.is_uppercase()).count();
    if term.chars().any(|c| c.is_ascii_digit()) {
        Kind::Code
    } else if term.chars().count() <= 5 && term.chars().all(char::is_alphabetic) && upper >= 2 {
        Kind::Acronym
    } else {
        Kind::Word
    }
}

fn max_span(kind: Kind) -> usize {
    if kind == Kind::Word {
        MAX_WORD_SPAN
    } else {
        MAX_CODE_WORDS
    }
}

impl Dictionary {
    /// Build from user terms. Blank terms and case-insensitive duplicates are dropped; order
    /// is kept (it breaks ties in [`glossary`](Self::glossary)).
    pub fn new(terms: &[String]) -> Self {
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for t in terms {
            let term = t.trim();
            let compact: String = term
                .chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(|c| c.to_lowercase())
                .collect();
            if compact.is_empty() || !seen.insert(compact.clone()) {
                continue;
            }
            entries.push(Entry {
                kind: classify(term),
                term: term.to_string(),
                compact,
            });
        }
        Dictionary { entries }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn terms(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.term.as_str()).collect()
    }

    /// Spans of `raw_asr` that phonetically match a term, non-overlapping, sorted by position.
    /// Spans identical to the term are omitted. Only matches with confidence >=
    /// [`MIN_PROPOSE`] are returned; apply those with [`TermMatch::is_confident`].
    pub fn propose(&self, raw_asr: &str) -> Vec<TermMatch> {
        self.spans(raw_asr)
            .into_iter()
            .map(|s| TermMatch {
                start_word: s.start_word,
                end_word: s.end_word,
                heard: raw_asr[s.start..s.end].to_string(),
                term: self.entries[s.entry].term.clone(),
                confidence: s.confidence,
            })
            .collect()
    }

    /// `raw_asr` with every confident ([`APPLY_THRESHOLD`]) match replaced by its term.
    pub fn apply_confident(&self, raw_asr: &str) -> String {
        let mut spans: Vec<Span> = self
            .spans(raw_asr)
            .into_iter()
            .filter(|s| s.confidence >= APPLY_THRESHOLD)
            .collect();
        spans.sort_by_key(|s| std::cmp::Reverse(s.start));
        let mut out = raw_asr.to_string();
        for s in spans {
            out.replace_range(s.start..s.end, &self.entries[s.entry].term);
        }
        out
    }

    /// Terms ranked by relevance to this utterance (most relevant first, ties in dictionary
    /// order), padded with the remaining terms up to `k` (`k >= len` returns every term).
    pub fn glossary(&self, raw_asr: &str, k: usize) -> Vec<String> {
        let toks = tokenize(raw_asr);
        let mut scored: Vec<(usize, f32)> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (i, relevance(e, &toks)))
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        scored
            .into_iter()
            .take(k)
            .map(|(i, _)| self.entries[i].term.clone())
            .collect()
    }

    fn spans(&self, raw: &str) -> Vec<Span> {
        let toks = tokenize(raw);
        let mut cands: Vec<Span> = Vec::new();
        for (ei, e) in self.entries.iter().enumerate() {
            for i in 0..toks.len() {
                let mut best: Option<Span> = None;
                for len in 1..=max_span(e.kind).min(toks.len() - i) {
                    let span = &toks[i..i + len];
                    let Some(conf) = confidence(e, span) else {
                        continue;
                    };
                    let (start, end) = (span[0].start, span[len - 1].end);
                    if conf < MIN_PROPOSE || raw[start..end] == e.term {
                        continue;
                    }
                    let cand = Span {
                        entry: ei,
                        start_word: i,
                        end_word: i + len,
                        start,
                        end,
                        confidence: conf,
                    };
                    if best.as_ref().map_or(true, |b| better(&cand, b)) {
                        best = Some(cand);
                    }
                }
                cands.extend(best);
            }
        }
        cands.sort_by(|a, b| {
            b.confidence
                .total_cmp(&a.confidence)
                .then((b.end_word - b.start_word).cmp(&(a.end_word - a.start_word)))
                .then(a.start_word.cmp(&b.start_word))
        });
        let mut taken: Vec<Span> = Vec::new();
        for c in cands {
            if taken
                .iter()
                .all(|t| c.end_word <= t.start_word || c.start_word >= t.end_word)
            {
                taken.push(c);
            }
        }
        taken.sort_by_key(|s| s.start_word);
        taken
    }
}

#[derive(Debug, Clone)]
struct Span {
    entry: usize,
    start_word: usize,
    end_word: usize,
    start: usize,
    end: usize,
    confidence: f32,
}

fn better(a: &Span, b: &Span) -> bool {
    a.confidence > b.confidence
        || (a.confidence == b.confidence
            && (a.end_word - a.start_word) > (b.end_word - b.start_word))
}

/// Application confidence of `span` for entry `e`, or `None` if it does not match.
fn confidence(e: &Entry, span: &[Tok]) -> Option<f32> {
    match e.kind {
        Kind::Code | Kind::Acronym => spelled_confidence(e, span),
        Kind::Word => {
            let (raw, all_common) = word_score(e, span)?;
            Some(finish(e, span, raw, all_common))
        }
    }
}

fn finish(e: &Entry, span: &[Tok], raw: f32, all_common: bool) -> f32 {
    let mut c = raw;
    if all_common {
        let name_like = span.iter().all(|t| t.capitalised) && !span[0].sentence_start;
        if !name_like {
            c -= COMMON_PENALTY;
        }
    }
    let joined: String = span.iter().map(|t| t.lower.as_str()).collect();
    if joined != e.compact && e.compact.chars().count() <= 4 {
        c = c.min(0.7);
    }
    c.clamp(0.0, 1.0)
}

/// Raw (un-gated) similarity of a span to a word term, plus whether the span is made only of
/// very common words. `None` if too dissimilar or structurally disqualified.
fn word_score(e: &Entry, span: &[Tok]) -> Option<(f32, bool)> {
    if span
        .iter()
        .any(|t| t.stop || !t.lower.chars().all(char::is_alphabetic))
    {
        return None;
    }
    let joined: String = span.iter().map(|t| t.lower.as_str()).collect();
    let (jl, tl) = (joined.chars().count(), e.compact.chars().count());
    if jl < 4 || jl + 2 < tl || tl + 2 < jl {
        return None;
    }
    let all_common = span.iter().all(|t| t.common);
    if joined == e.compact {
        return Some((1.0, all_common));
    }
    // A single ordinary word is never fuzzily rewritten into a term.
    if span.len() == 1 && all_common {
        return None;
    }
    let pk = phonetic_similarity(&joined, &e.compact);
    let ortho = strsim::normalized_levenshtein(&joined, &e.compact) as f32;
    if pk < 0.74 || ortho < 0.7 {
        return None;
    }
    Some((0.5 + 0.5 * (pk + ortho) / 2.0, all_common))
}

fn relevance(e: &Entry, toks: &[Tok]) -> f32 {
    let mut best = 0.0f32;
    let frag: String = e
        .compact
        .chars()
        .take_while(|c| c.is_alphabetic())
        .collect();
    for i in 0..toks.len() {
        for len in 1..=max_span(e.kind).min(toks.len() - i) {
            let span = &toks[i..i + len];
            let s = match e.kind {
                Kind::Code | Kind::Acronym => spelled_confidence(e, span),
                Kind::Word => word_score(e, span).map(|(raw, _)| raw),
            };
            best = best.max(s.unwrap_or(0.0));
        }
        // Partial evidence: a leading fragment of the term was heard ("slop ...", "AC ...").
        let t = &toks[i];
        if t.lower.chars().count() >= 2
            && !t.common
            && !t.stop
            && frag.len() > t.lower.len()
            && frag.starts_with(&t.lower)
        {
            best = best.max(0.4);
        }
    }
    best
}

// ---------------------------------------------------------------------------------------------
// Spell-out matcher (codes and acronyms)
// ---------------------------------------------------------------------------------------------

fn spelled_confidence(e: &Entry, span: &[Tok]) -> Option<f32> {
    if !spell_match(span, 0, &e.compact, 0) {
        return None;
    }
    let single = span.len() == 1;
    let mut c: f32 = match (e.kind, single) {
        (Kind::Code, _) => 0.98,
        (_, true) => 0.97,
        (_, false) => 0.95,
    };
    if e.kind == Kind::Acronym && e.compact.chars().count() <= 2 && !single {
        c = c.min(0.8);
    }
    Some(c)
}

fn digit_word(w: &str) -> Option<&'static str> {
    Some(match w {
        "zero" | "oh" => "0",
        "one" => "1",
        "two" => "2",
        "three" => "3",
        "four" => "4",
        "five" => "5",
        "six" => "6",
        "seven" => "7",
        "eight" => "8",
        "nine" => "9",
        "ten" => "10",
        "eleven" => "11",
        "twelve" => "12",
        "thirteen" => "13",
        "fourteen" => "14",
        "fifteen" => "15",
        "sixteen" => "16",
        "seventeen" => "17",
        "eighteen" => "18",
        "nineteen" => "19",
        "twenty" => "20",
        "thirty" => "30",
        "forty" => "40",
        "fifty" => "50",
        "sixty" => "60",
        "seventy" => "70",
        "eighty" => "80",
        "ninety" => "90",
        _ => return None,
    })
}

fn letter_name(w: &str) -> Option<&'static str> {
    Some(match w {
        "ay" => "a",
        "bee" => "b",
        "see" | "sea" | "cee" => "c",
        "dee" => "d",
        "ee" => "e",
        "ef" | "eff" => "f",
        "gee" => "g",
        "aitch" => "h",
        "eye" => "i",
        "jay" => "j",
        "kay" => "k",
        "el" | "ell" => "l",
        "em" => "m",
        "en" => "n",
        "oh" => "o",
        "pee" => "p",
        "cue" | "queue" => "q",
        "are" => "r",
        "ess" => "s",
        "tee" => "t",
        "you" => "u",
        "vee" => "v",
        "ex" => "x",
        "why" => "y",
        "zee" | "zed" => "z",
        _ => return None,
    })
}

/// Can `toks[i..]` be read aloud as exactly `target[pos..]`? Each word may be taken
/// literally, as a number word, or as a letter name; "double <x>" and "twenty three" consume
/// two words.
fn spell_match(toks: &[Tok], i: usize, target: &str, pos: usize) -> bool {
    if i == toks.len() {
        return pos == target.len();
    }
    let rest = &target[pos..];
    let w = toks[i].lower.as_str();
    let step = |alt: &str, n: usize| {
        !alt.is_empty()
            && rest.starts_with(alt)
            && spell_match(toks, i + n, target, pos + alt.len())
    };
    if step(w, 1)
        || digit_word(w).is_some_and(|d| step(d, 1))
        || letter_name(w).is_some_and(|l| step(l, 1))
    {
        return true;
    }
    let Some(next) = toks.get(i + 1).map(|t| t.lower.as_str()) else {
        return false;
    };
    if w == "double" {
        if (next == "you" || next == "u") && step("w", 2) {
            return true;
        }
        let unit = digit_word(next)
            .filter(|d| d.len() == 1)
            .or_else(|| letter_name(next))
            .or((next.chars().count() == 1).then_some(next));
        if unit.is_some_and(|u| step(&u.repeat(2), 2)) {
            return true;
        }
    }
    if let (Some(tens), Some(unit)) = (digit_word(w), digit_word(next)) {
        if tens.len() == 2 && tens.ends_with('0') && unit.len() == 1 && unit != "0" {
            let merged = format!("{}{}", &tens[..1], unit);
            if step(&merged, 2) {
                return true;
            }
        }
    }
    false
}

const STOP: &[&str] = &[
    "a", "an", "the", "of", "to", "and", "or", "in", "on", "for", "is", "it", "my", "your", "at",
    "by", "with", "that", "this", "these", "those", "was", "be", "as", "if", "so", "we", "i", "he",
    "she", "they", "them", "his", "her", "our", "their", "from", "but", "not", "are", "you",
];

/// Very common English words. Deliberately small: its only job is to recognise spans that are
/// probably plain prose ("open view", "slow notes") so they need stronger evidence.
const COMMON: &[&str] = &[
    "open",
    "view",
    "views",
    "notes",
    "note",
    "cards",
    "card",
    "slow",
    "slip",
    "sleep",
    "new",
    "old",
    "good",
    "bad",
    "big",
    "small",
    "long",
    "short",
    "high",
    "low",
    "great",
    "little",
    "right",
    "left",
    "first",
    "last",
    "next",
    "same",
    "other",
    "own",
    "just",
    "only",
    "very",
    "back",
    "down",
    "up",
    "out",
    "off",
    "over",
    "under",
    "again",
    "then",
    "there",
    "here",
    "when",
    "where",
    "why",
    "how",
    "all",
    "any",
    "both",
    "each",
    "few",
    "more",
    "most",
    "some",
    "such",
    "than",
    "too",
    "can",
    "will",
    "would",
    "should",
    "could",
    "may",
    "might",
    "must",
    "shall",
    "do",
    "does",
    "did",
    "done",
    "have",
    "has",
    "had",
    "get",
    "got",
    "go",
    "went",
    "gone",
    "make",
    "made",
    "take",
    "took",
    "come",
    "came",
    "see",
    "saw",
    "seen",
    "know",
    "knew",
    "think",
    "thought",
    "say",
    "said",
    "tell",
    "told",
    "ask",
    "asked",
    "work",
    "works",
    "worked",
    "call",
    "called",
    "try",
    "tried",
    "need",
    "needs",
    "feel",
    "felt",
    "leave",
    "put",
    "mean",
    "keep",
    "let",
    "help",
    "show",
    "hear",
    "play",
    "run",
    "move",
    "live",
    "bring",
    "write",
    "wrote",
    "sit",
    "stand",
    "pay",
    "meet",
    "include",
    "set",
    "learn",
    "change",
    "lead",
    "watch",
    "follow",
    "stop",
    "create",
    "speak",
    "read",
    "allow",
    "add",
    "spend",
    "grow",
    "walk",
    "win",
    "offer",
    "remember",
    "love",
    "buy",
    "wait",
    "send",
    "expect",
    "build",
    "stay",
    "fall",
    "cut",
    "reach",
    "time",
    "year",
    "years",
    "people",
    "way",
    "day",
    "days",
    "man",
    "men",
    "woman",
    "thing",
    "things",
    "life",
    "child",
    "world",
    "school",
    "state",
    "family",
    "group",
    "country",
    "problem",
    "hand",
    "part",
    "place",
    "case",
    "week",
    "company",
    "system",
    "program",
    "question",
    "number",
    "night",
    "point",
    "home",
    "water",
    "room",
    "area",
    "money",
    "story",
    "fact",
    "month",
    "lot",
    "book",
    "eye",
    "job",
    "word",
    "business",
    "issue",
    "side",
    "kind",
    "head",
    "house",
    "service",
    "friend",
    "power",
    "hour",
    "game",
    "line",
    "end",
    "member",
    "law",
    "car",
    "city",
    "name",
    "team",
    "minute",
    "idea",
    "body",
    "information",
    "face",
    "door",
    "office",
    "health",
    "person",
    "art",
    "war",
    "history",
    "party",
    "result",
    "morning",
    "reason",
    "girl",
    "guy",
    "moment",
    "air",
    "force",
    "age",
    "policy",
    "music",
    "market",
    "sense",
    "plan",
    "college",
    "interest",
    "death",
    "experience",
    "effect",
    "class",
    "control",
    "care",
    "field",
    "role",
    "effort",
    "rate",
    "heart",
    "light",
    "voice",
    "mind",
    "price",
    "report",
    "decision",
    "road",
    "difference",
    "value",
    "building",
    "action",
    "model",
    "season",
    "position",
    "player",
    "record",
    "paper",
    "space",
    "ground",
    "form",
    "event",
    "matter",
    "center",
    "site",
    "project",
    "activity",
    "table",
    "court",
    "cost",
    "figure",
    "street",
    "image",
    "phone",
    "data",
    "picture",
    "practice",
    "piece",
    "land",
    "product",
    "wall",
    "news",
    "test",
    "movie",
    "north",
    "support",
    "step",
    "computer",
    "type",
    "film",
    "tree",
    "source",
    "window",
    "culture",
    "chance",
    "energy",
    "period",
    "course",
    "summer",
    "plant",
    "term",
    "letter",
    "rule",
    "sound",
    "stuff",
    "hello",
    "okay",
    "yes",
    "yeah",
    "thanks",
    "thank",
    "please",
    "sorry",
    "about",
    "after",
    "before",
    "because",
    "between",
    "through",
    "during",
    "without",
    "within",
    "against",
    "among",
    "around",
    "while",
    "until",
    "since",
    "though",
    "which",
    "what",
    "who",
    "something",
    "anything",
    "nothing",
    "everything",
    "someone",
    "anyone",
    "really",
    "already",
    "always",
    "never",
    "often",
    "sometimes",
    "maybe",
    "also",
    "even",
    "still",
    "well",
    "much",
    "many",
    "now",
    "today",
    "tomorrow",
    "yesterday",
    "like",
    "want",
    "give",
    "find",
    "look",
    "use",
    "used",
    "going",
    "being",
    "been",
    "were",
    "handle",
    "slap",
    "hospital",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SEED_DICTIONARY;

    fn seed() -> Dictionary {
        let t: Vec<String> = SEED_DICTIONARY.iter().map(|s| s.to_string()).collect();
        Dictionary::new(&t)
    }

    fn confident(raw: &str) -> Vec<(String, String)> {
        seed()
            .propose(raw)
            .into_iter()
            .filter(|m| m.is_confident())
            .map(|m| (m.heard, m.term))
            .collect()
    }

    fn assert_maps(raw: &str, heard: &str, term: &str) {
        let got = confident(raw);
        assert_eq!(
            got,
            vec![(heard.to_string(), term.to_string())],
            "for {raw:?}"
        );
    }

    fn assert_untouched(raw: &str) {
        let d = seed();
        assert_eq!(d.apply_confident(raw), raw, "rewrote {raw:?}");
        assert!(
            d.propose(raw).iter().all(|m| !m.is_confident()),
            "confident match in {raw:?}: {:?}",
            d.propose(raw)
        );
    }

    // ---- compounds -------------------------------------------------------------------------

    #[test]
    fn slopcards_mishearings() {
        assert_maps("open slop cards please", "slop cards", "Slopcards");
        assert_maps("open sloppy cards please", "sloppy cards", "Slopcards");
        assert_maps("the slobcards deck", "slobcards", "Slopcards");
        assert_maps("add it to slopcards", "slopcards", "Slopcards");
    }

    #[test]
    fn slopnotes_mishearings() {
        assert_maps("write it in slop notes", "slop notes", "Slopnotes");
        assert_maps("write it in slob notes", "slob notes", "Slopnotes");
        assert_maps("write it in slopnotes", "slopnotes", "Slopnotes");
    }

    #[test]
    fn slopview_mishearings() {
        assert_maps("check slop view today", "slop view", "SlopView");
        assert_maps("check slob view today", "slob view", "SlopView");
        assert_maps("check slopview today", "slopview", "SlopView");
    }

    #[test]
    fn openview_needs_stronger_evidence_than_nonsense() {
        let d = seed();
        let m = d.propose("please open view settings");
        let ov: Vec<_> = m.iter().filter(|m| m.term == "OpenView").collect();
        assert_eq!(ov.len(), 1);
        assert!(!ov[0].is_confident(), "{ov:?}");
        assert_untouched("please open view settings");
        assert_maps("send it to openview", "openview", "OpenView");
        assert_maps("send it to Open View today", "Open View", "OpenView");
    }

    #[test]
    fn common_span_scores_below_nonsense_span() {
        let d = seed();
        let common = d.propose("see open view now")[0].confidence;
        let nonsense = d.propose("see slop view now")[0].confidence;
        assert!(nonsense > common);
    }

    // ---- codes -----------------------------------------------------------------------------

    #[test]
    fn code_ac113_variants() {
        assert_maps(
            "part a c one one three is out",
            "a c one one three",
            "AC113",
        );
        assert_maps("part AC 113 is out", "AC 113", "AC113");
        assert_maps("part ac113 is out", "ac113", "AC113");
        assert_maps("part a c one thirteen is out", "a c one thirteen", "AC113");
    }

    #[test]
    fn code_ac116_variants() {
        assert_maps("ship AC one sixteen today", "AC one sixteen", "AC116");
        assert_maps("ship ac 116 today", "ac 116", "AC116");
        assert_maps("ship a c one one six today", "a c one one six", "AC116");
    }

    #[test]
    fn code_lw1lbs_variants() {
        assert_maps("model L W one L B S works", "L W one L B S", "LW1LBS");
        assert_maps("model LW 1 LBS works", "LW 1 LBS", "LW1LBS");
        assert_maps("model lw1lbs works", "lw1lbs", "LW1LBS");
    }

    #[test]
    fn near_miss_codes_are_not_rewritten() {
        assert_untouched("part AC 114 is out");
        assert_untouched("part a c one one four is out");
        assert_untouched("model LW 2 LBS works");
    }

    #[test]
    fn two_codes_in_one_utterance() {
        let d = seed();
        let out = d.apply_confident("compare AC 113 with a c one sixteen now");
        assert_eq!(out, "compare AC113 with AC116 now");
    }

    // ---- acronym / names -------------------------------------------------------------------

    #[test]
    fn pwc_variants() {
        assert_maps("I work at PWC now", "PWC", "PwC");
        assert_maps("I work at pwc now", "pwc", "PwC");
        assert_maps("I work at p w c now", "p w c", "PwC");
        assert_maps(
            "I work at pee double you see now",
            "pee double you see",
            "PwC",
        );
    }

    #[test]
    fn henley_variants() {
        assert_maps("ask henley about it", "henley", "Henley");
        assert_maps("ask hendley about it", "hendley", "Henley");
        assert_maps("ask henly about it", "henly", "Henley");
    }

    #[test]
    fn already_correct_text_is_a_noop() {
        for raw in [
            "open Slopcards and Slopnotes",
            "Henley works at PwC on AC113",
            "SlopView and OpenView",
            "LW1LBS AC116",
        ] {
            assert!(seed().propose(raw).is_empty(), "{raw}");
            assert_eq!(seed().apply_confident(raw), raw);
        }
    }

    // ---- negatives -------------------------------------------------------------------------

    #[test]
    fn ordinary_sentences_are_unchanged() {
        for raw in [
            "I would like to open the view from the window",
            "She slapped the cards on the table",
            "Please take some notes during the meeting",
            "Henry is going to the hospital tomorrow",
            "We need to handle the problem quickly",
            "The accounting team will review it",
            "I see you see me and you are happy",
            "Meet me at one thirteen on the corner",
            "slow notes and sleep cards",
            "She won a c grade after one hundred and sixteen tries",
            "My lbs of luggage were weighed",
            "The slip notes were in the sleep view",
        ] {
            assert_untouched(raw);
        }
    }

    #[test]
    fn single_common_word_never_fuzzy_rewritten() {
        let d = Dictionary::new(&["Will".to_string(), "Viewer".to_string()]);
        assert!(d
            .propose("I will view it")
            .iter()
            .all(|m| !m.is_confident()));
    }

    #[test]
    fn short_terms_are_capped_below_threshold() {
        let d = Dictionary::new(&["Ruby".to_string()]);
        let m = d.propose("we like rubi a lot");
        assert!(m.iter().all(|m| !m.is_confident()), "{m:?}");
    }

    #[test]
    fn empty_and_blank_inputs() {
        assert!(seed().propose("").is_empty());
        assert!(seed().propose("   ...  ").is_empty());
        let d = Dictionary::new(&["".to_string(), "  ".to_string()]);
        assert!(d.is_empty());
        assert!(d.propose("anything at all").is_empty());
        assert!(d.glossary("anything", 5).is_empty());
    }

    // ---- match bookkeeping -----------------------------------------------------------------

    #[test]
    fn word_indices_cover_the_span() {
        let m = seed().propose("open slob cards please");
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].start_word, m[0].end_word), (1, 3));
        assert_eq!(m[0].heard, "slob cards");
        assert!(m[0].confidence >= APPLY_THRESHOLD && m[0].confidence <= 1.0);
    }

    #[test]
    fn matches_never_overlap() {
        let m = seed().propose("a c one one three six a c one sixteen slob notes");
        for w in m.windows(2) {
            assert!(w[0].end_word <= w[1].start_word);
        }
    }

    #[test]
    fn apply_confident_keeps_surrounding_text() {
        let d = seed();
        assert_eq!(
            d.apply_confident("Hey, slob cards? And hendley!"),
            "Hey, Slopcards? And Henley!"
        );
    }

    // ---- glossary --------------------------------------------------------------------------

    #[test]
    fn glossary_all_terms_most_relevant_first() {
        let d = seed();
        let g = d.glossary("ask hendley and a c one one three about it", 40);
        assert_eq!(g.len(), SEED_DICTIONARY.len());
        assert_eq!(&g[..2], ["AC113", "Henley"]);
        let mut sorted = g.clone();
        sorted.sort();
        let mut expect: Vec<String> = SEED_DICTIONARY.iter().map(|s| s.to_string()).collect();
        expect.sort();
        assert_eq!(sorted, expect);
    }

    #[test]
    fn glossary_without_signal_keeps_dictionary_order() {
        let g = seed().glossary("nothing relevant here", 40);
        let expect: Vec<String> = SEED_DICTIONARY.iter().map(|s| s.to_string()).collect();
        assert_eq!(g, expect);
    }

    #[test]
    fn glossary_truncates_to_k() {
        let g = seed().glossary("slob cards", 3);
        assert_eq!(g.len(), 3);
        assert_eq!(g[0], "Slopcards");
        assert!(seed().glossary("x", 0).is_empty());
    }

    #[test]
    fn glossary_partial_evidence_ranks_slop_family_up() {
        let g = seed().glossary("we talked about slop yesterday", 40);
        for t in ["Slopcards", "SlopView", "Slopnotes"] {
            assert!(g[..3].contains(&t.to_string()), "{g:?}");
        }
    }

    #[test]
    fn dictionary_dedups_case_insensitively() {
        let d = Dictionary::new(&["Henley".into(), "henley".into(), "PwC".into()]);
        assert_eq!(d.len(), 2);
        assert_eq!(d.terms(), ["Henley", "PwC"]);
    }

    #[test]
    fn custom_user_terms_work() {
        let d = Dictionary::new(&["Kubernetes".to_string(), "XR7".to_string()]);
        assert_eq!(
            d.apply_confident("deploy to cubernetes now"),
            "deploy to Kubernetes now"
        );
        assert_eq!(d.apply_confident("unit x r seven ready"), "unit XR7 ready");
    }
}
