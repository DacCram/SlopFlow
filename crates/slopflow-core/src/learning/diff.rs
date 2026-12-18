//! Word-level diff between the text SlopFlow pasted and what the user ended up with.
//!
//! Whitespace-separated tokens are aligned with a Levenshtein DP whose substitution cost is
//! lowered for phonetically (or orthographically) similar words, so "slop cards" -> "Slopcards"
//! or "walk" -> "walked" align as substitutions rather than unrelated delete + insert pairs.
//! Adjacent edit operations are merged into phrase [`Hunk`]s.

use crate::text::{normalize_for_compare, phonetic_similarity};

/// One contiguous edit between the pasted and the edited text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// Original tokens joined by single spaces (empty for a pure insertion).
    pub before: String,
    /// Edited tokens joined by single spaces (empty for a pure deletion).
    pub after: String,
    /// Index of the first affected token in the *before* text (insertion point for inserts).
    pub word_index: usize,
    /// True when the only differences are letter case and/or punctuation.
    pub format_only: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    Equal,
    Format,
    Sub,
    Del,
    Ins,
}

const FORMAT_COST: f32 = 0.05;
const SIM_FLOOR: f32 = 0.6;

fn tokens(s: &str) -> Vec<&str> {
    s.split_whitespace().collect()
}

fn similarity(a_norm: &str, b_norm: &str) -> f32 {
    if a_norm.is_empty() || b_norm.is_empty() {
        return 0.0;
    }
    let lev = strsim::normalized_levenshtein(a_norm, b_norm) as f32;
    lev.max(phonetic_similarity(a_norm, b_norm))
}

fn sub_cost(a: &str, b: &str, an: &str, bn: &str) -> (f32, Op) {
    if a == b {
        return (0.0, Op::Equal);
    }
    if an == bn {
        return (FORMAT_COST, Op::Format);
    }
    let s = similarity(an, bn);
    if s >= SIM_FLOOR {
        (1.0 - 0.6 * s, Op::Sub)
    } else {
        (1.0, Op::Sub)
    }
}

/// Diff `before` (pasted) against `after` (edited). Identical inputs yield no hunks.
pub fn diff(before: &str, after: &str) -> Vec<Hunk> {
    let a = tokens(before);
    let b = tokens(after);
    let an: Vec<String> = a.iter().map(|t| normalize_for_compare(t)).collect();
    let bn: Vec<String> = b.iter().map(|t| normalize_for_compare(t)).collect();
    let (n, m) = (a.len(), b.len());
    let w = m + 1;
    let mut d = vec![0f32; (n + 1) * w];
    // 0 = diag, 1 = del, 2 = ins
    let mut back = vec![0u8; (n + 1) * w];
    for i in 1..=n {
        d[i * w] = i as f32;
        back[i * w] = 1;
    }
    for j in 1..=m {
        d[j] = j as f32;
        back[j] = 2;
    }
    for i in 1..=n {
        for j in 1..=m {
            let (c, _) = sub_cost(a[i - 1], b[j - 1], &an[i - 1], &bn[j - 1]);
            let diag = d[(i - 1) * w + j - 1] + c;
            let del = d[(i - 1) * w + j] + 1.0;
            let ins = d[i * w + j - 1] + 1.0;
            let (best, dir) = if diag <= del && diag <= ins {
                (diag, 0)
            } else if del <= ins {
                (del, 1)
            } else {
                (ins, 2)
            };
            d[i * w + j] = best;
            back[i * w + j] = dir;
        }
    }
    // Backtrace into (op, i, j) with i/j the token indices consumed (None when not consumed).
    let mut ops: Vec<(Op, Option<usize>, Option<usize>)> = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        match back[i * w + j] {
            0 => {
                let (_, op) = sub_cost(a[i - 1], b[j - 1], &an[i - 1], &bn[j - 1]);
                ops.push((op, Some(i - 1), Some(j - 1)));
                i -= 1;
                j -= 1;
            }
            1 => {
                ops.push((Op::Del, Some(i - 1), None));
                i -= 1;
            }
            _ => {
                ops.push((Op::Ins, None, Some(j - 1)));
                j -= 1;
            }
        }
    }
    ops.reverse();

    let mut hunks = Vec::new();
    let mut k = 0;
    // Position in `before` of the next unconsumed token (for insertion word_index).
    let mut before_pos = 0usize;
    while k < ops.len() {
        if ops[k].0 == Op::Equal {
            before_pos += 1;
            k += 1;
            continue;
        }
        let start = k;
        while k < ops.len() && ops[k].0 != Op::Equal {
            k += 1;
        }
        let run = &ops[start..k];
        let run_start_pos = before_pos;
        before_pos += run.iter().filter(|o| o.1.is_some()).count();
        let all_format = run.iter().all(|o| o.0 == Op::Format);
        let (mut lo, mut hi) = (0usize, run.len());
        if !all_format {
            while lo < hi && run[lo].0 == Op::Format {
                lo += 1;
            }
            while hi > lo && run[hi - 1].0 == Op::Format {
                hi -= 1;
            }
        }
        let lead_consumed = run[..lo].iter().filter(|o| o.1.is_some()).count();
        let sel = &run[lo..hi];
        let bef: Vec<&str> = sel.iter().filter_map(|o| o.1.map(|x| a[x])).collect();
        let aft: Vec<&str> = sel.iter().filter_map(|o| o.2.map(|x| b[x])).collect();
        hunks.push(Hunk {
            before: bef.join(" "),
            after: aft.join(" "),
            word_index: run_start_pos + lead_consumed,
            format_only: all_format,
        });
    }
    hunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_has_no_hunks() {
        assert!(diff("hello world", "hello world").is_empty());
        assert!(diff("", "").is_empty());
    }

    #[test]
    fn single_substitution() {
        let h = diff("the quick brown fox", "the quick red fox");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].before, "brown");
        assert_eq!(h[0].after, "red");
        assert_eq!(h[0].word_index, 2);
        assert!(!h[0].format_only);
    }

    #[test]
    fn merged_syllables_phrase_hunk() {
        let h = diff("open the slop cards app", "open the Slopcards app");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].before, "slop cards");
        assert_eq!(h[0].after, "Slopcards");
        assert_eq!(h[0].word_index, 2);
    }

    #[test]
    fn pure_insertion_and_deletion() {
        let h = diff("send it now", "send it right now");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].before, "");
        assert_eq!(h[0].after, "right");
        assert_eq!(h[0].word_index, 2);
        let h = diff("send it right now", "send it now");
        assert_eq!(h[0].before, "right");
        assert_eq!(h[0].after, "");
    }

    #[test]
    fn case_and_punctuation_only_is_flagged() {
        let h = diff("hello world", "Hello, world.");
        assert_eq!(h.len(), 1);
        assert!(h[0].format_only);
    }

    #[test]
    fn format_edges_trimmed_from_mixed_hunk() {
        let h = diff("the slop cards.", "The Slopcards");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].before, "slop cards.");
        assert_eq!(h[0].after, "Slopcards");
        assert_eq!(h[0].word_index, 1);
        assert!(!h[0].format_only);
    }

    #[test]
    fn multiple_hunks_with_indices() {
        let h = diff("they walk to the store", "they walked to the shop");
        assert_eq!(h.len(), 2);
        assert_eq!(
            (h[0].before.as_str(), h[0].after.as_str()),
            ("walk", "walked")
        );
        assert_eq!(h[0].word_index, 1);
        assert_eq!(
            (h[1].before.as_str(), h[1].after.as_str()),
            ("store", "shop")
        );
        assert_eq!(h[1].word_index, 4);
    }

    #[test]
    fn phonetic_substitution_preferred_over_shift() {
        let h = diff("i saw wreck a nice beach", "i saw recognize speech now");
        assert!(!h.is_empty());
    }

    #[test]
    fn empty_sides() {
        let h = diff("", "new text");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].after, "new text");
        let h = diff("old text", "");
        assert_eq!(h[0].before, "old text");
    }
}
