//! Post-paste edit observer (pure logic). The glue samples the focused field's text; this
//! module locates our pasted region inside each snapshot and decides when to stop.
//!
//! * [`Anchor`] captures the text immediately before/after the insertion point.
//! * [`locate_edited`] finds the (possibly user-edited) version of the pasted text, tolerating
//!   unrelated typing elsewhere in the field and typing appended right after the region.
//! * [`EditObserver`] is a time-as-input state machine: it ends on window expiry, focus loss,
//!   an unlocatable region, or an edit that has stayed unchanged for `settle_ms`.

use crate::contracts::{DictationContext, Millis};
use crate::settings::LearningSettings;

/// Characters of surrounding text kept as anchors.
const ANCHOR_CHARS: usize = 40;
/// Shorter fallback anchor used when the full one was disturbed by an edit.
const SHORT_ANCHOR_CHARS: usize = 12;
/// Minimum word-level similarity between pasted text and a located region.
const MIN_SIMILARITY: f32 = 0.4;

fn norm_nl(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn tail_chars(s: &str, n: usize) -> &str {
    let count = s.chars().count();
    if count <= n {
        return s;
    }
    let skip = count - n;
    let idx = s.char_indices().nth(skip).map(|(i, _)| i).unwrap_or(0);
    &s[idx..]
}

fn head_chars(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Text surrounding the insertion point at paste time.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Anchor {
    /// Text just before the insertion point (tail kept).
    pub prefix: String,
    /// Text just after the insertion point (head kept).
    pub suffix: String,
}

impl Anchor {
    pub fn new(prefix: &str, suffix: &str) -> Anchor {
        Anchor {
            prefix: tail_chars(&norm_nl(prefix), ANCHOR_CHARS).to_string(),
            suffix: head_chars(&norm_nl(suffix), ANCHOR_CHARS).to_string(),
        }
    }

    /// Build from the full field text right before paste and the caret as a char index.
    /// When a selection is replaced by the paste, pass the selection end as `caret_end`.
    pub fn from_field(field: &str, caret_start: usize, caret_end: usize) -> Anchor {
        let field = norm_nl(field);
        let byte = |ci: usize| {
            field
                .char_indices()
                .nth(ci)
                .map(|(i, _)| i)
                .unwrap_or(field.len())
        };
        let (s, e) = (byte(caret_start), byte(caret_end.max(caret_start)));
        Anchor::new(&field[..s], &field[e..])
    }

    /// Build from the context captured at key press (`text_before_caret`/`text_after_caret`).
    /// A selected range is treated as replaced: `text_after_caret` is assumed to start after it.
    pub fn from_context(ctx: &DictationContext) -> Anchor {
        Anchor::new(
            ctx.text_before_caret.as_deref().unwrap_or(""),
            ctx.text_after_caret.as_deref().unwrap_or(""),
        )
    }
}

fn find_all(hay: &str, needle: &str) -> Vec<usize> {
    if needle.is_empty() {
        return vec![];
    }
    hay.match_indices(needle).map(|(i, _)| i).collect()
}

/// Word-level similarity (0..1) of `pasted` vs the *prefix* of `region` that aligns best, plus
/// the byte length of that best prefix. Trailing words in `region` are free (user kept typing).
fn prefix_alignment(pasted: &str, region: &str) -> (f32, usize) {
    let a: Vec<&str> = pasted.split_whitespace().collect();
    let b: Vec<(usize, &str)> = {
        let mut v = Vec::new();
        let mut it = region.char_indices().peekable();
        while let Some(&(i, c)) = it.peek() {
            if c.is_whitespace() {
                it.next();
                continue;
            }
            let mut end = i;
            while let Some(&(k, c2)) = it.peek() {
                if c2.is_whitespace() {
                    break;
                }
                end = k + c2.len_utf8();
                it.next();
            }
            v.push((end, &region[i..end]));
        }
        v
    };
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 {
        return (0.0, 0);
    }
    let w = m + 1;
    let word_cost = |x: &str, y: &str| -> f32 {
        if x == y {
            0.0
        } else {
            let (x, y) = (x.to_lowercase(), y.to_lowercase());
            1.0 - strsim::normalized_levenshtein(&x, &y) as f32
        }
    };
    let mut d = vec![0f32; (n + 1) * w];
    for i in 1..=n {
        d[i * w] = i as f32;
    }
    for (j, cell) in d.iter_mut().enumerate().take(m + 1).skip(1) {
        *cell = j as f32;
    }
    for i in 1..=n {
        for j in 1..=m {
            let c = word_cost(a[i - 1], b[j - 1].1);
            d[i * w + j] = (d[(i - 1) * w + j - 1] + c)
                .min(d[(i - 1) * w + j] + 1.0)
                .min(d[i * w + j - 1] + 1.0);
        }
    }
    let (mut best_j, mut best) = (1usize, f32::MAX);
    for j in 1..=m {
        let c = d[n * w + j];
        if c < best {
            best = c;
            best_j = j;
        }
    }
    let sim = (1.0 - best / n.max(best_j) as f32).max(0.0);
    (sim, b[best_j - 1].0)
}

/// Locate the edited version of `pasted` in `snapshot`. Returns the trimmed region text (equal
/// to the trimmed pasted text if untouched) or `None` when it cannot be found reliably or the
/// user deleted it.
pub fn locate_edited(anchor: &Anchor, pasted: &str, snapshot: &str) -> Option<String> {
    let snapshot = norm_nl(snapshot);
    let pasted = norm_nl(pasted);
    let pasted_t = pasted.trim();
    if pasted_t.is_empty() {
        return None;
    }
    let best: std::cell::RefCell<Option<(f32, String)>> = std::cell::RefCell::new(None);
    let consider = |region: &str, relaxed_tail: bool| {
        let r = region.trim();
        if r.is_empty() {
            return;
        }
        let (sim, text) = if r == pasted_t {
            (1.0, r.to_string())
        } else if relaxed_tail {
            let (sim, len) = prefix_alignment(pasted_t, r);
            (sim, r[..len].to_string())
        } else {
            let (sim, len) = prefix_alignment(pasted_t, r);
            // Strict mode: the whole region is the edit (nothing may trail).
            let full = len >= r.len();
            let whole = strsim::normalized_levenshtein(pasted_t, r) as f32;
            (if full { sim.max(whole) } else { whole }, r.to_string())
        };
        let mut b = best.borrow_mut();
        if sim >= MIN_SIMILARITY && b.as_ref().map_or(true, |(s, _)| sim > *s) {
            *b = Some((sim, text));
        }
    };

    let prefix_lens = [ANCHOR_CHARS, SHORT_ANCHOR_CHARS];
    for &pl in &prefix_lens {
        let pre = tail_chars(&anchor.prefix, pl);
        let starts: Vec<usize> = if anchor.prefix.is_empty() {
            vec![0]
        } else {
            find_all(&snapshot, pre)
                .into_iter()
                .map(|i| i + pre.len())
                .collect()
        };
        if starts.is_empty() {
            continue;
        }
        for &st in &starts {
            let rest = &snapshot[st..];
            let mut matched_suffix = false;
            if !anchor.suffix.is_empty() {
                for &sl in &prefix_lens {
                    let suf = head_chars(&anchor.suffix, sl);
                    if let Some(p) = rest.find(suf) {
                        consider(&rest[..p], false);
                        matched_suffix = true;
                        break;
                    }
                }
            } else {
                // Region runs to the end of the field; user may have appended text.
                consider(rest, true);
                matched_suffix = true;
            }
            if !matched_suffix {
                consider(rest, true);
            }
        }
        if best.borrow().is_some() {
            break;
        }
    }
    best.into_inner().map(|(_, t)| t)
}

/// Observer tuning, derived from `LearningSettings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObserverConfig {
    pub window_ms: Millis,
    /// An edited region unchanged for this long ends observation early.
    pub settle_ms: Millis,
    /// Consecutive unlocatable snapshots (with nothing located yet) before giving up.
    pub max_misses: u32,
}

impl ObserverConfig {
    pub fn from_settings(s: &LearningSettings) -> ObserverConfig {
        ObserverConfig {
            window_ms: Millis::from(s.observe_window_s) * 1000,
            settle_ms: 5_000,
            max_misses: 3,
        }
    }
}

/// Inputs fed by the glue. Time is always an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObserverInput {
    /// A sample of the focused field's text (`None` = could not be read).
    Snapshot { now: Millis, field: Option<String> },
    /// Focus moved to another window/control.
    FocusLeft { now: Millis },
    /// Clock tick with no new data.
    Tick { now: Millis },
}

/// Why observation ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObserveResult {
    /// Final text of our region; `edited` is true if it differs from what was pasted.
    Verified { text: String, edited: bool },
    /// Region never located reliably; nothing is learned.
    Unlocatable,
    /// Window ended without ever reading the field.
    NoData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObserverState {
    Observing,
    Done(ObserveResult),
}

#[derive(Debug, Clone)]
pub struct EditObserver {
    cfg: ObserverConfig,
    anchor: Anchor,
    pasted: String,
    started_at: Millis,
    last_text: Option<String>,
    last_change_at: Millis,
    misses: u32,
    read_any: bool,
    state: ObserverState,
}

impl EditObserver {
    pub fn new(cfg: ObserverConfig, anchor: Anchor, pasted: &str, now: Millis) -> EditObserver {
        EditObserver {
            cfg,
            anchor,
            pasted: pasted.to_string(),
            started_at: now,
            last_text: None,
            last_change_at: now,
            misses: 0,
            read_any: false,
            state: ObserverState::Observing,
        }
    }

    pub fn state(&self) -> &ObserverState {
        &self.state
    }

    pub fn is_done(&self) -> bool {
        matches!(self.state, ObserverState::Done(_))
    }

    /// Latest located text, if any.
    pub fn last_text(&self) -> Option<&str> {
        self.last_text.as_deref()
    }

    fn finish_with_last(&mut self) {
        let res = match &self.last_text {
            Some(t) => ObserveResult::Verified {
                edited: t.trim() != self.pasted.trim(),
                text: t.clone(),
            },
            None if self.read_any => ObserveResult::Unlocatable,
            None => ObserveResult::NoData,
        };
        self.state = ObserverState::Done(res);
    }

    /// Advance the machine; returns the (possibly final) state.
    pub fn on_input(&mut self, input: ObserverInput) -> &ObserverState {
        if self.is_done() {
            return &self.state;
        }
        let now = match &input {
            ObserverInput::Snapshot { now, .. }
            | ObserverInput::FocusLeft { now }
            | ObserverInput::Tick { now } => *now,
        };
        match input {
            ObserverInput::FocusLeft { .. } => {
                self.finish_with_last();
                return &self.state;
            }
            ObserverInput::Snapshot { field, .. } => {
                if let Some(field) = field {
                    self.read_any = true;
                    match locate_edited(&self.anchor, &self.pasted, &field) {
                        Some(t) => {
                            self.misses = 0;
                            if self.last_text.as_deref() != Some(t.as_str()) {
                                self.last_change_at = now;
                                self.last_text = Some(t);
                            }
                        }
                        None => {
                            if self.last_text.is_some() {
                                // Region vanished (message sent / field cleared): the last
                                // located version is the final text.
                                self.finish_with_last();
                                return &self.state;
                            }
                            self.misses += 1;
                            if self.misses >= self.cfg.max_misses {
                                self.finish_with_last();
                                return &self.state;
                            }
                        }
                    }
                }
            }
            ObserverInput::Tick { .. } => {}
        }
        if now.saturating_sub(self.started_at) >= self.cfg.window_ms {
            self.finish_with_last();
        } else if let Some(t) = &self.last_text {
            let edited = t.trim() != self.pasted.trim();
            if edited && now.saturating_sub(self.last_change_at) >= self.cfg.settle_ms {
                self.finish_with_last();
            }
        }
        &self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> ObserverConfig {
        ObserverConfig {
            window_ms: 20_000,
            settle_ms: 5_000,
            max_misses: 3,
        }
    }

    #[test]
    fn unedited_region_is_found() {
        let a = Anchor::new("Hi team, ", " Thanks.");
        let snap = "Hi team, please review the slop cards deck. Thanks.";
        assert_eq!(
            locate_edited(&a, "please review the slop cards deck.", snap).as_deref(),
            Some("please review the slop cards deck.")
        );
    }

    #[test]
    fn edited_region_is_found() {
        let a = Anchor::new("Hi team, ", " Thanks.");
        let snap = "Hi team, please review the Slopcards deck. Thanks.";
        assert_eq!(
            locate_edited(&a, "please review the slop cards deck.", snap).as_deref(),
            Some("please review the Slopcards deck.")
        );
    }

    #[test]
    fn typing_elsewhere_is_tolerated() {
        let a = Anchor::new("Hi team, ", " Thanks.");
        let snap = "PS: new line above\nHi team, please review the Slopcards deck. Thanks. Bye";
        assert_eq!(
            locate_edited(&a, "please review the slop cards deck.", snap).as_deref(),
            Some("please review the Slopcards deck.")
        );
    }

    #[test]
    fn empty_field_anchor() {
        let a = Anchor::new("", "");
        assert_eq!(
            locate_edited(&a, "hello there", "hello there").as_deref(),
            Some("hello there")
        );
        assert_eq!(
            locate_edited(&a, "hello there", "Hello there").as_deref(),
            Some("Hello there")
        );
    }

    #[test]
    fn appended_typing_after_region_is_excluded() {
        let a = Anchor::new("", "");
        let snap = "send the slopcards deck and also call me tomorrow please";
        let got = locate_edited(&a, "send the slop cards deck", snap).unwrap();
        assert!(got.starts_with("send the slopcards deck"));
        assert!(!got.contains("tomorrow"), "got {got}");
    }

    #[test]
    fn deleted_region_is_none() {
        let a = Anchor::new("Hi, ", " Bye");
        assert_eq!(locate_edited(&a, "some pasted words", "Hi,  Bye"), None);
    }

    #[test]
    fn unrelated_text_is_none() {
        let a = Anchor::new("Hi, ", " Bye");
        assert_eq!(
            locate_edited(
                &a,
                "some pasted words",
                "Hi, completely different thing Bye"
            ),
            None
        );
    }

    #[test]
    fn prefix_missing_is_none() {
        let a = Anchor::new("Dear Sir, ", "");
        assert_eq!(locate_edited(&a, "hello", "totally other field"), None);
    }

    #[test]
    fn crlf_normalized() {
        let a = Anchor::new("a\n", "");
        assert_eq!(
            locate_edited(&a, "hello\nworld", "a\r\nhello\r\nworld").as_deref(),
            Some("hello\nworld")
        );
    }

    #[test]
    fn anchor_from_field_char_indices() {
        let a = Anchor::from_field("héllo wörld", 6, 6);
        assert_eq!(a.prefix, "héllo ");
        assert_eq!(a.suffix, "wörld");
        let a = Anchor::from_field("abc DEF ghi", 4, 7);
        assert_eq!(a.prefix, "abc ");
        assert_eq!(a.suffix, " ghi");
    }

    #[test]
    fn anchor_from_context() {
        let ctx = DictationContext {
            text_before_caret: Some("before ".into()),
            text_after_caret: Some(" after".into()),
            ..Default::default()
        };
        assert_eq!(Anchor::from_context(&ctx), Anchor::new("before ", " after"));
    }

    #[test]
    fn short_anchor_fallback_when_prefix_edited() {
        let long = "x".repeat(50);
        let a = Anchor::new(&format!("{long} Dear John, "), "");
        // User changed an early part of the anchor tail.
        let snap = format!("{} Dear John, hello world", "y".repeat(50));
        assert_eq!(
            locate_edited(&a, "hello world", &snap).as_deref(),
            Some("hello world")
        );
    }

    #[test]
    fn observer_ends_on_window() {
        let mut o = EditObserver::new(cfg(), Anchor::new("", ""), "hello world", 0);
        o.on_input(ObserverInput::Snapshot {
            now: 1000,
            field: Some("hello world".into()),
        });
        assert!(!o.is_done());
        o.on_input(ObserverInput::Tick { now: 20_000 });
        assert_eq!(
            o.state(),
            &ObserverState::Done(ObserveResult::Verified {
                text: "hello world".into(),
                edited: false
            })
        );
    }

    #[test]
    fn observer_settles_after_edit() {
        let mut o = EditObserver::new(cfg(), Anchor::new("", ""), "hello world", 0);
        o.on_input(ObserverInput::Snapshot {
            now: 1000,
            field: Some("Hello World".into()),
        });
        assert!(!o.is_done());
        o.on_input(ObserverInput::Snapshot {
            now: 3000,
            field: Some("Hello World".into()),
        });
        assert!(!o.is_done());
        o.on_input(ObserverInput::Snapshot {
            now: 6000,
            field: Some("Hello World".into()),
        });
        assert_eq!(
            o.state(),
            &ObserverState::Done(ObserveResult::Verified {
                text: "Hello World".into(),
                edited: true
            })
        );
    }

    #[test]
    fn observer_further_edit_resets_settle() {
        let mut o = EditObserver::new(cfg(), Anchor::new("", ""), "hello world", 0);
        o.on_input(ObserverInput::Snapshot {
            now: 1000,
            field: Some("hello there".into()),
        });
        o.on_input(ObserverInput::Snapshot {
            now: 5000,
            field: Some("hello there!".into()),
        });
        o.on_input(ObserverInput::Snapshot {
            now: 8000,
            field: Some("hello there!".into()),
        });
        assert!(!o.is_done());
    }

    #[test]
    fn observer_focus_left_uses_last_text() {
        let mut o = EditObserver::new(cfg(), Anchor::new("", ""), "hello world", 0);
        o.on_input(ObserverInput::Snapshot {
            now: 500,
            field: Some("hello world!".into()),
        });
        o.on_input(ObserverInput::FocusLeft { now: 700 });
        assert_eq!(
            o.state(),
            &ObserverState::Done(ObserveResult::Verified {
                text: "hello world!".into(),
                edited: true
            })
        );
    }

    #[test]
    fn observer_focus_left_without_data() {
        let mut o = EditObserver::new(cfg(), Anchor::new("", ""), "hello", 0);
        o.on_input(ObserverInput::FocusLeft { now: 100 });
        assert_eq!(o.state(), &ObserverState::Done(ObserveResult::NoData));
    }

    #[test]
    fn observer_vanished_region_keeps_last() {
        let mut o = EditObserver::new(cfg(), Anchor::new("", ""), "ship it now", 0);
        o.on_input(ObserverInput::Snapshot {
            now: 500,
            field: Some("ship it now".into()),
        });
        o.on_input(ObserverInput::Snapshot {
            now: 1500,
            field: Some("".into()),
        });
        assert_eq!(
            o.state(),
            &ObserverState::Done(ObserveResult::Verified {
                text: "ship it now".into(),
                edited: false
            })
        );
    }

    #[test]
    fn observer_unlocatable_gives_up() {
        let mut o = EditObserver::new(cfg(), Anchor::new("Dear ", ""), "ship it now", 0);
        for t in [1000, 2000, 3000] {
            o.on_input(ObserverInput::Snapshot {
                now: t,
                field: Some("something else".into()),
            });
        }
        assert_eq!(o.state(), &ObserverState::Done(ObserveResult::Unlocatable));
    }

    #[test]
    fn observer_unreadable_field_times_out_no_data() {
        let mut o = EditObserver::new(cfg(), Anchor::new("", ""), "x y", 0);
        o.on_input(ObserverInput::Snapshot {
            now: 1000,
            field: None,
        });
        assert!(!o.is_done());
        o.on_input(ObserverInput::Tick { now: 25_000 });
        assert_eq!(o.state(), &ObserverState::Done(ObserveResult::NoData));
    }

    #[test]
    fn config_from_settings() {
        let c = ObserverConfig::from_settings(&LearningSettings::default());
        assert_eq!(c.window_ms, 20_000);
    }
}
