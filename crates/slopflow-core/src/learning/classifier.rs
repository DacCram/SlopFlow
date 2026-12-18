//! Error-vs-rewrite classification of a single edit [`Hunk`].
//!
//! Only [`EditKind::Misrecognition`] results may feed the confusion store. The heuristics
//! deliberately err toward `Ambiguous`/`StylisticRewrite`: a missed confusion costs little, a
//! learned false confusion would corrupt future cleanup.

use super::diff::Hunk;
use crate::contracts::EditKind;
use crate::text::{normalize_for_compare, phonetic_similarity, words};

/// Phonetic/orthographic similarity at or above which a substitution is a mishearing.
const CLOSE: f32 = 0.75;
/// Below `CLOSE` but at or above this the edit is ambiguous; below it, a rewrite.
const MAYBE: f32 = 0.5;
/// Largest phrase (in words, either side) that can be a mishearing.
const MAX_PHRASE_WORDS: usize = 4;

fn compact(norm: &str) -> String {
    norm.chars().filter(|c| !c.is_whitespace()).collect()
}

fn word_count(s: &str) -> usize {
    words(s).len()
}

/// A token that looks like a custom noun: interior capitals ("SlopView", "PwC"), digits
/// ("AC113"), or an initial capital where the heard text was lower case.
fn looks_like_custom_noun(after: &str, before: &str) -> bool {
    after.split_whitespace().any(|t| {
        let t: String = t.chars().filter(|c| c.is_alphanumeric()).collect();
        let mut chars = t.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        let rest: Vec<char> = chars.collect();
        let interior_cap = rest.iter().any(|c| c.is_uppercase());
        let has_digit = t.chars().any(|c| c.is_ascii_digit());
        let lower_before = !before.chars().any(|c| c.is_uppercase());
        interior_cap || (has_digit && t.chars().any(|c| c.is_alphabetic())) || {
            first.is_uppercase() && lower_before && t.chars().count() > 2
        }
    })
}

/// Classify one hunk.
pub fn classify(h: &Hunk) -> EditKind {
    if h.format_only {
        // Case/punctuation fixes are formatting, not mishearings.
        return EditKind::StylisticRewrite;
    }
    let b = normalize_for_compare(&h.before);
    let a = normalize_for_compare(&h.after);
    let (wb, wa) = (word_count(&b), word_count(&a));

    // Pure insertion / deletion.
    if wb == 0 || wa == 0 {
        let n = wb.max(wa);
        return if n >= 3 {
            EditKind::StylisticRewrite
        } else {
            EditKind::Ambiguous
        };
    }
    if a == b {
        return EditKind::StylisticRewrite;
    }

    let (bc, ac) = (compact(&b), compact(&a));
    // Merged / split syllables: identical once spaces and case are ignored.
    if bc == ac {
        return EditKind::Misrecognition;
    }
    // Spelled-out custom tokens ("a c one one three" -> "AC113") may be long.
    if looks_like_custom_noun(&h.after, &h.before) && phonetic_similarity(&b, &a) >= 0.8 {
        return EditKind::Misrecognition;
    }
    if wb.max(wa) > MAX_PHRASE_WORDS || wb.abs_diff(wa) > 2 {
        return EditKind::StylisticRewrite;
    }
    // Reordering of the same words.
    let (mut sb, mut sa) = (words(&b), words(&a));
    sb.sort_unstable();
    sa.sort_unstable();
    if sb == sa {
        return EditKind::StylisticRewrite;
    }

    let lev = strsim::normalized_levenshtein(&bc, &ac) as f32;
    let phon = phonetic_similarity(&b, &a);
    let best = lev.max(phon);

    // Dropped / added quiet ending: one side is a prefix of the other, short tail.
    let (short, long) = if bc.len() <= ac.len() {
        (&bc, &ac)
    } else {
        (&ac, &bc)
    };
    if short.len() >= 2 && long.starts_with(short.as_str()) && long.len() - short.len() <= 3 {
        return EditKind::Misrecognition;
    }
    // Misheard custom noun.
    if looks_like_custom_noun(&h.after, &h.before) && best >= 0.6 {
        return EditKind::Misrecognition;
    }
    if best >= CLOSE {
        EditKind::Misrecognition
    } else if best >= MAYBE {
        EditKind::Ambiguous
    } else {
        EditKind::StylisticRewrite
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(before: &str, after: &str) -> Hunk {
        Hunk {
            before: before.into(),
            after: after.into(),
            word_index: 0,
            format_only: false,
        }
    }

    #[test]
    fn merged_syllables_are_misrecognition() {
        assert_eq!(
            classify(&h("slop cards", "Slopcards")),
            EditKind::Misrecognition
        );
        assert_eq!(
            classify(&h("open view", "OpenView")),
            EditKind::Misrecognition
        );
    }

    #[test]
    fn split_syllables_are_misrecognition() {
        assert_eq!(
            classify(&h("slopnotes", "slop notes")),
            EditKind::Misrecognition
        );
    }

    #[test]
    fn dropped_endings() {
        assert_eq!(classify(&h("walk", "walked")), EditKind::Misrecognition);
        assert_eq!(classify(&h("they", "they're")), EditKind::Misrecognition);
        assert_eq!(classify(&h("wanted", "want")), EditKind::Misrecognition);
    }

    #[test]
    fn custom_nouns() {
        assert_eq!(classify(&h("henly", "Henley")), EditKind::Misrecognition);
        assert_eq!(classify(&h("p w c", "PwC")), EditKind::Misrecognition);
        assert_eq!(
            classify(&h("a c one one three", "AC113")),
            EditKind::Misrecognition
        );
    }

    #[test]
    fn close_phonetic_substitution() {
        assert_eq!(classify(&h("there", "their")), EditKind::Misrecognition);
        assert_eq!(classify(&h("ship", "sip")), EditKind::Misrecognition);
    }

    #[test]
    fn synonyms_are_stylistic() {
        assert_eq!(classify(&h("big", "enormous")), EditKind::StylisticRewrite);
        assert_eq!(
            classify(&h("good", "excellent")),
            EditKind::StylisticRewrite
        );
    }

    #[test]
    fn large_rewrite_is_stylistic() {
        assert_eq!(
            classify(&h(
                "please send me the report today",
                "could you forward the document"
            )),
            EditKind::StylisticRewrite
        );
    }

    #[test]
    fn reordering_is_stylistic() {
        assert_eq!(
            classify(&h("red big car", "big red car")),
            EditKind::StylisticRewrite
        );
    }

    #[test]
    fn clauses_added_or_removed_are_stylistic() {
        assert_eq!(
            classify(&h("", "and then we left early")),
            EditKind::StylisticRewrite
        );
        assert_eq!(
            classify(&h("as I said before", "")),
            EditKind::StylisticRewrite
        );
    }

    #[test]
    fn single_word_insert_or_delete_is_ambiguous() {
        assert_eq!(classify(&h("", "very")), EditKind::Ambiguous);
        assert_eq!(classify(&h("the", "")), EditKind::Ambiguous);
    }

    #[test]
    fn format_only_is_stylistic() {
        let mut x = h("hello", "Hello.");
        x.format_only = true;
        assert_eq!(classify(&x), EditKind::StylisticRewrite);
    }

    #[test]
    fn mid_similarity_is_ambiguous() {
        assert_ne!(classify(&h("cat", "cart")), EditKind::StylisticRewrite);
    }
}
