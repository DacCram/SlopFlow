//! Shared text utilities (work package P1-A): tokenizing, comparison normalization and a
//! deterministic English phonetic key used by the dictionary, learning loop and eval.
//!
//! # Phonetic key
//! `phonetic_key` is a Metaphone-lite code. The input is tokenized with [`words`], then:
//! * spoken digit words (`zero`..`nine`) become digits ("one one three" -> `113`);
//! * single letters ("a", "c") and tokens containing digits ("AC113") are *literal*: kept
//!   lowercase as-is, so "a c one one three" and "AC113" both yield `ac113`;
//! * when the phrase contains any digit, letters-only tokens of length <= 3 ("ac" in
//!   "ac 113") are also literal;
//! * every other run of consecutive word tokens is concatenated *before* encoding, so
//!   "slop cards" == "slopcards" and "open view" == "openview". Encoded output is uppercase
//!   (consonant classes, vowels dropped except a leading `A`), literal output lowercase.
//!
//! Caveat: the word "one" inside ordinary prose becomes `1`; that is acceptable because the
//! key is only used to compare short dictionary entries against candidate spans.

/// Split into word tokens: alphanumeric runs, allowing inner apostrophes ("don't").
pub fn words(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in s.char_indices() {
        if c.is_alphanumeric() || (start.is_some() && is_apostrophe(c)) {
            start.get_or_insert(i);
        } else if let Some(st) = start.take() {
            push_word(&mut out, &s[st..i]);
        }
    }
    if let Some(st) = start {
        push_word(&mut out, &s[st..]);
    }
    out
}

fn push_word<'a>(out: &mut Vec<&'a str>, w: &'a str) {
    let w = w.trim_end_matches(is_apostrophe);
    if !w.is_empty() {
        out.push(w);
    }
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '\u{2018}' | '\u{02BC}' | '`')
}

/// Lowercase, unify/strip apostrophes ("don’t" == "dont"), turn other punctuation into
/// spaces and collapse whitespace.
pub fn normalize_for_compare(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending_space = false;
    for c in s.chars() {
        if is_apostrophe(c) {
            continue;
        }
        if c.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.extend(c.to_lowercase());
        } else {
            pending_space = true;
        }
    }
    out
}

fn digit_word(w: &str) -> Option<char> {
    Some(match w {
        "zero" => '0',
        "one" => '1',
        "two" => '2',
        "three" => '3',
        "four" => '4',
        "five" => '5',
        "six" => '6',
        "seven" => '7',
        "eight" => '8',
        "nine" => '9',
        _ => return None,
    })
}

/// Deterministic phonetic key; see the module docs for the exact rules.
pub fn phonetic_key(s: &str) -> String {
    let toks: Vec<String> = words(&normalize_for_compare(s))
        .into_iter()
        .map(|w| {
            digit_word(w)
                .map(String::from)
                .unwrap_or_else(|| w.to_string())
        })
        .collect();
    let has_digit = toks.iter().any(|t| t.chars().any(|c| c.is_ascii_digit()));
    let mut out = String::new();
    let mut run = String::new();
    for t in &toks {
        let letters_only = t.chars().all(|c| c.is_alphabetic());
        let literal =
            !letters_only || t.chars().count() == 1 || (has_digit && t.chars().count() <= 3);
        if literal {
            out.push_str(&encode(&run));
            run.clear();
            out.push_str(t);
        } else {
            run.push_str(t);
        }
    }
    out.push_str(&encode(&run));
    out
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

/// Metaphone-lite over a lowercase letters-only string.
fn encode(word: &str) -> String {
    let mut c: Vec<char> = word
        .chars()
        .filter_map(|ch| {
            let l = ch.to_ascii_lowercase();
            l.is_ascii_lowercase().then_some(l)
        })
        .collect();
    if c.is_empty() {
        return String::new();
    }
    // Initial clusters.
    if c.len() > 1 {
        match (c[0], c[1]) {
            ('k', 'n') | ('g', 'n') | ('p', 'n') | ('w', 'r') | ('a', 'e') => {
                c.remove(0);
            }
            ('w', 'h') => {
                c.remove(1);
            }
            _ => {}
        }
    }
    if c[0] == 'x' {
        c[0] = 's';
    }
    let n = c.len();
    let at = |i: isize| -> char {
        if i < 0 || i as usize >= n {
            '\0'
        } else {
            c[i as usize]
        }
    };
    let mut out = String::new();
    let mut i = 0usize;
    while i < n {
        let ch = c[i];
        let ii = i as isize;
        let (prev, next, next2) = (at(ii - 1), at(ii + 1), at(ii + 2));
        if ch == prev && ch != 'c' {
            i += 1;
            continue; // collapse doubles
        }
        match ch {
            'a' | 'e' | 'i' | 'o' | 'u' => {
                if i == 0 {
                    out.push('A');
                }
            }
            'b' => {
                if !(prev == 'm' && i + 1 == n) {
                    out.push('B');
                }
            }
            'c' => {
                if next == 'i' && next2 == 'a' || next == 'h' {
                    out.push('X');
                    if next == 'h' {
                        i += 1;
                    }
                } else if matches!(next, 'e' | 'i' | 'y') {
                    if prev != 's' {
                        out.push('S');
                    }
                } else {
                    out.push('K');
                }
            }
            'd' => {
                if next == 'g' && matches!(next2, 'e' | 'i' | 'y') {
                    out.push('J');
                    i += 1;
                } else {
                    out.push('T');
                }
            }
            'g' => {
                if next == 'h' && !is_vowel(next2) {
                    // silent (night, though)
                } else if next == 'n' && i + 2 >= n {
                    // silent (sign, gnome handled above)
                } else if matches!(next, 'e' | 'i' | 'y') {
                    out.push('J');
                } else {
                    out.push('K');
                }
            }
            'h' => {
                if is_vowel(next) && !matches!(prev, 'c' | 's' | 'p' | 't' | 'g') {
                    out.push('H');
                }
            }
            'k' => {
                if prev != 'c' {
                    out.push('K');
                }
            }
            'p' => {
                if next == 'h' {
                    out.push('F');
                    i += 1;
                } else {
                    out.push('P');
                }
            }
            'q' => out.push('K'),
            's' => {
                if next == 'h' || (next == 'i' && matches!(next2, 'o' | 'a')) {
                    out.push('X');
                    if next == 'h' {
                        i += 1;
                    }
                } else {
                    out.push('S');
                }
            }
            't' => {
                if next == 'h' {
                    out.push('0');
                    i += 1;
                } else if next == 'i' && matches!(next2, 'o' | 'a') {
                    out.push('X');
                } else {
                    out.push('T');
                }
            }
            'v' | 'f' => out.push('F'),
            'w' | 'y' => {
                if is_vowel(next) {
                    out.push(ch.to_ascii_uppercase());
                }
            }
            'x' => out.push_str("KS"),
            'z' => out.push('S'),
            'j' => out.push('J'),
            'l' | 'm' | 'n' | 'r' => out.push(ch.to_ascii_uppercase()),
            _ => {}
        }
        i += 1;
    }
    out
}

/// Similarity of the phonetic keys of two strings, 0.0 (nothing alike) to 1.0 (same key).
/// Two empty keys count as identical; one empty key as 0.0.
pub fn phonetic_similarity(a: &str, b: &str) -> f32 {
    let (ka, kb) = (phonetic_key(a), phonetic_key(b));
    if ka == kb {
        return 1.0;
    }
    if ka.is_empty() || kb.is_empty() {
        return 0.0;
    }
    (strsim::normalized_levenshtein(&ka, &kb) as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_basic_and_punctuation() {
        assert_eq!(
            words("Hello, world! It's 5pm."),
            ["Hello", "world", "It's", "5pm"]
        );
    }

    #[test]
    fn words_curly_apostrophe_and_edges() {
        assert_eq!(words("'quoted' don\u{2019}t"), ["quoted", "don\u{2019}t"]);
        assert!(words("  ... ").is_empty());
    }

    #[test]
    fn words_unicode() {
        assert_eq!(words("caf\u{e9} na\u{ef}ve"), ["caf\u{e9}", "na\u{ef}ve"]);
    }

    #[test]
    fn normalize_lower_punct_space() {
        assert_eq!(normalize_for_compare("  Hello,   WORLD!! "), "hello world");
    }

    #[test]
    fn normalize_apostrophes_unified() {
        assert_eq!(
            normalize_for_compare("Don\u{2019}t"),
            normalize_for_compare("don't")
        );
        assert_eq!(normalize_for_compare("Don't"), "dont");
    }

    #[test]
    fn normalize_hyphen_becomes_space() {
        assert_eq!(normalize_for_compare("well-known"), "well known");
    }

    #[test]
    fn key_slopcards_variants_equal() {
        assert_eq!(phonetic_key("slop cards"), phonetic_key("Slopcards"));
        assert_eq!(phonetic_similarity("slop cards", "slopcards"), 1.0);
    }

    #[test]
    fn key_openview_variants_equal() {
        assert_eq!(phonetic_key("open view"), phonetic_key("OpenView"));
    }

    #[test]
    fn key_spelled_code_matches_literal() {
        assert_eq!(phonetic_key("a c one one three"), "ac113");
        assert_eq!(phonetic_key("a c one one three"), phonetic_key("AC113"));
        assert_eq!(phonetic_key("AC113"), phonetic_key("ac 113"));
        assert_eq!(phonetic_key("l w one l b s"), phonetic_key("LW1LBS"));
    }

    #[test]
    fn key_homophones_close() {
        assert!(phonetic_similarity("Henley", "Henly") > 0.9);
        assert!(phonetic_similarity("slop notes", "slopnotes") == 1.0);
        assert!(phonetic_similarity("PwC", "pee double you see") < 1.0);
    }

    #[test]
    fn key_unrelated_is_low() {
        assert!(phonetic_similarity("Slopcards", "banana") < 0.4);
    }

    #[test]
    fn key_deterministic_and_case_insensitive() {
        assert_eq!(phonetic_key("SlopView"), phonetic_key("slopview"));
        assert_eq!(phonetic_key("Knight"), phonetic_key("night"));
        assert_eq!(phonetic_key("phone"), phonetic_key("fone"));
    }

    #[test]
    fn similarity_empty_cases() {
        assert_eq!(phonetic_similarity("", ""), 1.0);
        assert_eq!(phonetic_similarity("", "abc"), 0.0);
        let s = phonetic_similarity("cards", "carts");
        assert!((0.0..=1.0).contains(&s));
    }
}
