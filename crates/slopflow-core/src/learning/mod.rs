//! Fast-loop personalization (work package P2-B).
//!
//! * [`diff`]: word-level alignment of pasted vs edited text into phrase [`Hunk`]s.
//! * [`classifier`]: `EditKind` per hunk (only `Misrecognition` feeds the confusion store).
//! * [`observer`]: pure post-paste observation (locate our region in field snapshots, decide
//!   when to stop). Time is always an input.
//! * [`store`]: SQLite `slopflow.db` (dictations + confusions, retention, export).
//! * [`retrieval`]: top-K few-shot confusion pairs for a raw ASR string.
//!
//! Seeds (dictionary, owned elsewhere): Slopcards, Slopnotes, SlopView, OpenView, Henley, PwC,
//! AC113, AC116, LW1LBS.
//!
//! Privacy: nothing from a sensitive context (`DictationContext::is_sensitive`) is stored or
//! learned; [`learn_from_edit`] and `LearningStore::insert_dictation` both refuse it.

pub mod classifier;
pub mod diff;
pub mod observer;
pub mod retrieval;
pub mod store;

pub use classifier::classify;
pub use diff::{diff, Hunk};
pub use observer::{
    locate_edited, Anchor, EditObserver, ObserveResult, ObserverConfig, ObserverInput,
    ObserverState,
};
pub use retrieval::few_shots;
pub use store::{clips_to_delete, LearningError, LearningStore, PurgeReport};

use crate::contracts::{DictationContext, EditKind, Millis};
use crate::text::{normalize_for_compare, words};

/// Largest side (in words) of a hunk accepted as a confusion.
const MAX_CONFUSION_WORDS: usize = 4;

/// A hunk with its classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassifiedHunk {
    pub hunk: Hunk,
    pub kind: EditKind,
}

/// Why nothing was learned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    Sensitive,
    NoChange,
    /// Edit changed most of the text, or only reordered words: a rewrite, not a mishearing.
    WholesaleRewrite,
}

/// What [`learn_from_edit`] did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LearnOutcome {
    pub hunks: Vec<ClassifiedHunk>,
    /// `(heard, intended)` pairs upserted into the confusion store.
    pub learned: Vec<(String, String)>,
    pub skipped: Option<SkipReason>,
}

fn strip_edges(s: &str) -> &str {
    s.trim_matches(|c: char| !c.is_alphanumeric())
}

/// Diff + classify without touching a store.
pub fn analyze_edit(pasted: &str, verified: &str) -> (Vec<ClassifiedHunk>, Option<SkipReason>) {
    let hunks = diff(pasted, verified);
    if hunks.is_empty() {
        return (Vec::new(), Some(SkipReason::NoChange));
    }
    let classified: Vec<ClassifiedHunk> = hunks
        .into_iter()
        .map(|h| {
            let kind = classify(&h);
            ClassifiedHunk { hunk: h, kind }
        })
        .collect();
    // Pure reordering of the same words.
    let (pn, vn) = (
        normalize_for_compare(pasted),
        normalize_for_compare(verified),
    );
    let (mut pw, mut vw) = (words(&pn), words(&vn));
    pw.sort_unstable();
    vw.sort_unstable();
    if pn != vn && pw == vw {
        return (classified, Some(SkipReason::WholesaleRewrite));
    }
    // Most of the text changed.
    let total = words(&pn).len().max(words(&vn).len());
    let changed: usize = classified
        .iter()
        .filter(|c| !c.hunk.format_only)
        .map(|c| words(&c.hunk.before).len().max(words(&c.hunk.after).len()))
        .sum();
    if total > 4 && changed * 2 > total {
        return (classified, Some(SkipReason::WholesaleRewrite));
    }
    (classified, None)
}

/// Chain diff -> classify -> confusion upserts. `pasted` is what SlopFlow inserted (or the raw
/// ASR if the glue prefers to learn against what the model heard), `verified` the user's final
/// text. Does nothing for sensitive contexts.
pub fn learn_from_edit(
    store: &LearningStore,
    ctx: &DictationContext,
    pasted: &str,
    verified: &str,
    now: Millis,
) -> store::Result<LearnOutcome> {
    if ctx.is_sensitive() {
        return Ok(LearnOutcome {
            skipped: Some(SkipReason::Sensitive),
            ..Default::default()
        });
    }
    let (hunks, skipped) = analyze_edit(pasted, verified);
    let mut out = LearnOutcome {
        hunks,
        learned: Vec::new(),
        skipped,
    };
    if out.skipped.is_some() {
        return Ok(out);
    }
    let scope = if ctx.process_name.is_empty() {
        None
    } else {
        Some(ctx.process_name.to_lowercase())
    };
    for ch in &out.hunks {
        if ch.kind != EditKind::Misrecognition {
            continue;
        }
        let heard = strip_edges(&ch.hunk.before);
        let intended = strip_edges(&ch.hunk.after);
        if heard.is_empty()
            || intended.is_empty()
            || words(heard).len() > MAX_CONFUSION_WORDS
            || words(intended).len() > MAX_CONFUSION_WORDS
            || heard == intended
        {
            continue;
        }
        store.upsert_confusion(heard, intended, scope.as_deref(), now)?;
        out.learned.push((heard.to_string(), intended.to_string()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> (tempfile::TempDir, LearningStore) {
        let d = tempfile::tempdir().unwrap();
        let s = LearningStore::open(&d.path().join("l.db")).unwrap();
        (d, s)
    }

    fn ctx(proc: &str) -> DictationContext {
        DictationContext {
            process_name: proc.into(),
            ..Default::default()
        }
    }

    #[test]
    fn learns_merged_custom_noun() {
        let (_d, s) = open();
        let o = learn_from_edit(
            &s,
            &ctx("Code.exe"),
            "please open the slop cards deck",
            "please open the Slopcards deck",
            5,
        )
        .unwrap();
        assert_eq!(o.learned, vec![("slop cards".into(), "Slopcards".into())]);
        let c = s.list_confusions().unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].app_scope.as_deref(), Some("code.exe"));
    }

    #[test]
    fn repeated_edit_reinforces() {
        let (_d, s) = open();
        for t in 0..2 {
            learn_from_edit(&s, &ctx("a.exe"), "ask henly now", "ask Henley now", t).unwrap();
        }
        let c = s.list_confusions().unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].count, 2);
    }

    #[test]
    fn stylistic_edits_learn_nothing() {
        let (_d, s) = open();
        let o = learn_from_edit(
            &s,
            &ctx("a.exe"),
            "this is a big problem for us",
            "this is an enormous problem for us",
            1,
        )
        .unwrap();
        assert!(o.learned.is_empty());
        assert!(s.list_confusions().unwrap().is_empty());
    }

    #[test]
    fn wholesale_rewrite_skipped() {
        let (_d, s) = open();
        let o = learn_from_edit(
            &s,
            &ctx("a.exe"),
            "send me the report today please",
            "could you forward the doc",
            1,
        )
        .unwrap();
        assert_eq!(o.skipped, Some(SkipReason::WholesaleRewrite));
        assert!(s.list_confusions().unwrap().is_empty());
    }

    #[test]
    fn reorder_skipped() {
        let o = analyze_edit("the red big car is here", "the big red car is here");
        assert_eq!(o.1, Some(SkipReason::WholesaleRewrite));
    }

    #[test]
    fn no_change_and_format_only() {
        let (_d, s) = open();
        let o = learn_from_edit(&s, &ctx("a.exe"), "hello world", "hello world", 1).unwrap();
        assert_eq!(o.skipped, Some(SkipReason::NoChange));
        let o = learn_from_edit(&s, &ctx("a.exe"), "hello world", "Hello, world.", 1).unwrap();
        assert!(o.learned.is_empty());
        assert!(s.list_confusions().unwrap().is_empty());
    }

    #[test]
    fn sensitive_context_learns_nothing() {
        let (_d, s) = open();
        let mut c = ctx("a.exe");
        c.is_private = true;
        let o = learn_from_edit(&s, &c, "ask henly now", "ask Henley now", 1).unwrap();
        assert_eq!(o.skipped, Some(SkipReason::Sensitive));
        assert!(s.list_confusions().unwrap().is_empty());
    }

    #[test]
    fn dropped_ending_learned() {
        let (_d, s) = open();
        let o = learn_from_edit(
            &s,
            &ctx("a.exe"),
            "yesterday we walk to the park together",
            "yesterday we walked to the park together",
            1,
        )
        .unwrap();
        assert_eq!(o.learned, vec![("walk".into(), "walked".into())]);
    }

    #[test]
    fn end_to_end_with_retrieval() {
        let (_d, s) = open();
        for t in 0..2 {
            learn_from_edit(
                &s,
                &ctx("outlook.exe"),
                "email henly about the deck",
                "email Henley about the deck",
                1000 + t,
            )
            .unwrap();
        }
        let pairs = s.list_confusions().unwrap();
        let shots = few_shots(&pairs, "tell henly hello", Some("outlook.exe"), 5, 2000);
        assert_eq!(shots.len(), 1);
        assert_eq!(shots[0].intended, "Henley");
    }
}
