//! Dictation totals for the home page (`contracts::UsageStats`). Pure: the glue passes one
//! [`Dictation`] per history row and the local calendar day of each.

use crate::contracts::UsageStats;

/// Typing speed the "minutes saved" figure compares against, words per minute.
pub const TYPING_WPM: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dictation {
    /// Local calendar day number (days since the Unix epoch in local time).
    pub day: i64,
    pub words: u32,
    /// Recording length, seconds, when known.
    pub seconds: Option<f32>,
}

/// Words in a transcript (whitespace-separated tokens with a letter or digit).
pub fn word_count(text: &str) -> u32 {
    text.split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .count() as u32
}

pub fn compute(rows: &[Dictation], today: i64) -> UsageStats {
    let mut s = UsageStats {
        dictations: rows.len() as u32,
        ..Default::default()
    };
    let (mut timed_words, mut timed_secs) = (0u64, 0f32);
    let mut days: Vec<i64> = Vec::with_capacity(rows.len());
    for r in rows {
        s.words += u64::from(r.words);
        if r.day == today {
            s.words_today += r.words;
        }
        if r.day > today - 7 && r.day <= today {
            s.words_this_week += r.words;
        }
        if let Some(secs) = r.seconds.filter(|&x| x > 0.5) {
            timed_words += u64::from(r.words);
            timed_secs += secs;
        }
        days.push(r.day);
    }
    if timed_secs > 0.0 {
        s.avg_wpm = timed_words as f32 / (timed_secs / 60.0);
    }
    let typing_minutes = s.words as f32 / TYPING_WPM;
    let speaking_minutes: f32 = rows.iter().filter_map(|r| r.seconds).sum::<f32>() / 60.0;
    s.minutes_saved = (typing_minutes - speaking_minutes).max(0.0);
    days.sort_unstable();
    days.dedup();
    let mut day = today;
    // A streak still counts if today has no dictation yet but yesterday did.
    if days.binary_search(&day).is_err() {
        day -= 1;
    }
    while days.binary_search(&day).is_ok() {
        s.streak_days += 1;
        day -= 1;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(day: i64, words: u32, seconds: Option<f32>) -> Dictation {
        Dictation {
            day,
            words,
            seconds,
        }
    }

    #[test]
    fn counts_words() {
        assert_eq!(word_count("Hello, world - it's 3 pm."), 5);
        assert_eq!(word_count("   "), 0);
    }

    #[test]
    fn totals_wpm_saved_and_streak() {
        let rows = [
            d(100, 120, Some(60.0)),
            d(99, 60, Some(30.0)),
            d(98, 30, None),
            d(90, 10, Some(5.0)),
        ];
        let s = compute(&rows, 100);
        assert_eq!(s.dictations, 4);
        assert_eq!(s.words, 220);
        assert_eq!(s.words_today, 120);
        assert_eq!(s.words_this_week, 210);
        assert!((s.avg_wpm - 190.0 / (95.0 / 60.0)).abs() < 0.01);
        assert!((s.minutes_saved - (220.0 / 40.0 - 95.0 / 60.0)).abs() < 0.01);
        assert_eq!(s.streak_days, 3);
    }

    #[test]
    fn streak_survives_a_quiet_morning() {
        let s = compute(&[d(99, 5, None), d(98, 5, None)], 100);
        assert_eq!(s.streak_days, 2);
        assert_eq!(compute(&[d(97, 5, None)], 100).streak_days, 0);
        assert_eq!(compute(&[], 100), UsageStats::default());
    }
}
