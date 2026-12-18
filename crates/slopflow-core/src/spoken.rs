//! Spoken commands and snippets (work package P2-C).
//!
//! [`parse`] inspects one ASR utterance and reports what to do with it:
//!
//! * Snippets (always active, even when `spoken_commands` is off): the whole utterance, or
//!   `snippet <trigger>`, matches a trigger case- and punctuation-insensitively; the
//!   expansion is returned verbatim. Snippets win over commands (an explicit user trigger).
//! * Commands (only when `spoken_commands`): whole-utterance "scratch that", "cancel that" /
//!   "never mind", "undo that".
//! * Inline breaks (only when `spoken_commands` and `inline_breaks`): "new line" / "new
//!   paragraph" become `"\n"` / `"\n\n"` only when they stand alone, i.e. they are a whole
//!   clause delimited by the utterance edges or sentence punctuation (`. , ; ! ?`).
//!   "I need a new line of credit" and "add a new line" stay text.
//!
//! Literal profiles (terminals, code editors): the caller decides. A caller that wants no
//! inline text rewriting passes `ParseOptions { inline_breaks: false }` to [`parse_with`];
//! snippets and whole-utterance commands remain available there.
//!
//! The mapping of commands to actions is the caller's: `ScratchThat` deletes the previous
//! dictation, `CancelThat` drops the current utterance, `UndoThat` undoes the last paste.

use serde::{Deserialize, Serialize};

use crate::settings::CleanupSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum SpokenCommand {
    /// "scratch that": remove the previous dictation.
    ScratchThat,
    /// "cancel that" / "never mind": drop the current utterance, paste nothing.
    CancelThat,
    /// "undo that": undo the last paste.
    UndoThat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum SpokenOutcome {
    /// Ordinary text to continue through cleanup (inline breaks already applied).
    Text {
        text: String,
    },
    Command {
        command: SpokenCommand,
    },
    /// Insert `expansion` verbatim (skip cleanup).
    Snippet {
        trigger: String,
        expansion: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseOptions {
    /// Convert standalone "new line"/"new paragraph" inside text.
    pub inline_breaks: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        ParseOptions {
            inline_breaks: true,
        }
    }
}

/// Parse with default options.
pub fn parse(text: &str, settings: &CleanupSettings) -> SpokenOutcome {
    parse_with(text, settings, ParseOptions::default())
}

/// Lower-case, punctuation turned into spaces, whitespace collapsed.
fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if c == '\'' || c == '\u{2019}' {
            // "don't" -> "dont"
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn match_snippet(norm: &str, settings: &CleanupSettings) -> Option<SpokenOutcome> {
    if norm.is_empty() {
        return None;
    }
    let hit = |s: &crate::contracts::Snippet| SpokenOutcome::Snippet {
        trigger: s.trigger.clone(),
        expansion: s.expansion.clone(),
    };
    let triggers: Vec<(String, &crate::contracts::Snippet)> = settings
        .snippets
        .iter()
        .map(|s| (normalize(&s.trigger), s))
        .filter(|(t, _)| !t.is_empty())
        .collect();
    if let Some((_, s)) = triggers.iter().find(|(t, _)| t == norm) {
        return Some(hit(s));
    }
    let rest = norm.strip_prefix("snippet ")?;
    triggers
        .iter()
        .find(|(t, _)| t == rest)
        .map(|(_, s)| hit(s))
}

fn match_command(norm: &str) -> Option<SpokenCommand> {
    match norm {
        "scratch that" => Some(SpokenCommand::ScratchThat),
        "cancel that" | "never mind" | "nevermind" => Some(SpokenCommand::CancelThat),
        "undo that" => Some(SpokenCommand::UndoThat),
        _ => None,
    }
}

pub fn parse_with(text: &str, settings: &CleanupSettings, opts: ParseOptions) -> SpokenOutcome {
    let norm = normalize(text);
    if let Some(s) = match_snippet(&norm, settings) {
        return s;
    }
    if !settings.spoken_commands {
        return SpokenOutcome::Text { text: text.into() };
    }
    if let Some(c) = match_command(&norm) {
        return SpokenOutcome::Command { command: c };
    }
    if opts.inline_breaks {
        return SpokenOutcome::Text {
            text: apply_inline_breaks(text),
        };
    }
    SpokenOutcome::Text { text: text.into() }
}

/// Split into clauses, each including its trailing delimiter run (`. , ; ! ?`).
fn clauses(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_delims = false;
    for (i, c) in text.char_indices() {
        let d = matches!(c, '.' | ',' | ';' | '!' | '?');
        if in_delims && !d {
            out.push(&text[start..i]);
            start = i;
            in_delims = false;
        }
        if d {
            in_delims = true;
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

fn apply_inline_breaks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut skip_ws = false;
    let mut changed = false;
    for clause in clauses(text) {
        let marker = match normalize(clause).as_str() {
            "new line" => Some("\n"),
            "new paragraph" => Some("\n\n"),
            _ => None,
        };
        match marker {
            Some(m) => {
                changed = true;
                while out.ends_with([' ', '\t']) {
                    out.pop();
                }
                out.push_str(m);
                skip_ws = true;
            }
            None => {
                let piece = if skip_ws { clause.trim_start() } else { clause };
                skip_ws = false;
                out.push_str(piece);
            }
        }
    }
    if changed {
        out
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::Snippet;

    fn cfg() -> CleanupSettings {
        CleanupSettings {
            snippets: vec![
                Snippet {
                    trigger: "my email".into(),
                    expansion: "me@example.com".into(),
                },
                Snippet {
                    trigger: "Sign off".into(),
                    expansion: "Best regards,\nAlex".into(),
                },
            ],
            ..CleanupSettings::default()
        }
    }

    fn text(s: &str) -> SpokenOutcome {
        SpokenOutcome::Text { text: s.into() }
    }

    fn cmd(c: SpokenCommand) -> SpokenOutcome {
        SpokenOutcome::Command { command: c }
    }

    #[test]
    fn scratch_that() {
        assert_eq!(
            parse("Scratch that.", &cfg()),
            cmd(SpokenCommand::ScratchThat)
        );
        assert_eq!(
            parse("scratch that", &cfg()),
            cmd(SpokenCommand::ScratchThat)
        );
    }

    #[test]
    fn cancel_and_never_mind() {
        assert_eq!(
            parse("Cancel that!", &cfg()),
            cmd(SpokenCommand::CancelThat)
        );
        assert_eq!(parse("Never mind.", &cfg()), cmd(SpokenCommand::CancelThat));
        assert_eq!(parse("nevermind", &cfg()), cmd(SpokenCommand::CancelThat));
    }

    #[test]
    fn undo_that() {
        assert_eq!(parse("  Undo that. ", &cfg()), cmd(SpokenCommand::UndoThat));
    }

    #[test]
    fn commands_only_when_whole_utterance() {
        assert_eq!(
            parse("please scratch that idea", &cfg()),
            text("please scratch that idea")
        );
        assert_eq!(
            parse("I never mind waiting", &cfg()),
            text("I never mind waiting")
        );
    }

    #[test]
    fn disabled_commands_pass_through() {
        let mut c = cfg();
        c.spoken_commands = false;
        assert_eq!(parse("Scratch that.", &c), text("Scratch that."));
        assert_eq!(
            parse("Hello. New line. Bye", &c),
            text("Hello. New line. Bye")
        );
    }

    #[test]
    fn snippets_work_when_commands_disabled() {
        let mut c = cfg();
        c.spoken_commands = false;
        assert_eq!(
            parse("My email.", &c),
            SpokenOutcome::Snippet {
                trigger: "my email".into(),
                expansion: "me@example.com".into()
            }
        );
    }

    #[test]
    fn snippet_whole_utterance_case_and_punctuation_insensitive() {
        for t in ["my email", "My Email.", "  MY EMAIL!! ", "my, email"] {
            assert_eq!(
                parse(t, &cfg()),
                SpokenOutcome::Snippet {
                    trigger: "my email".into(),
                    expansion: "me@example.com".into()
                },
                "{t}"
            );
        }
    }

    #[test]
    fn snippet_prefix_form() {
        assert_eq!(
            parse("Snippet sign off.", &cfg()),
            SpokenOutcome::Snippet {
                trigger: "Sign off".into(),
                expansion: "Best regards,\nAlex".into()
            }
        );
    }

    #[test]
    fn snippet_expansion_is_verbatim() {
        match parse("sign off", &cfg()) {
            SpokenOutcome::Snippet { expansion, .. } => {
                assert_eq!(expansion, "Best regards,\nAlex")
            }
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn snippet_trigger_inside_sentence_does_not_expand() {
        assert_eq!(
            parse("send it to my email please", &cfg()),
            text("send it to my email please")
        );
    }

    #[test]
    fn empty_trigger_never_matches() {
        let mut c = cfg();
        c.snippets.push(Snippet {
            trigger: " ".into(),
            expansion: "boom".into(),
        });
        assert_eq!(parse("", &c), text(""));
        assert_eq!(parse("...", &c), text("..."));
    }

    #[test]
    fn explicit_snippet_beats_command() {
        let mut c = cfg();
        c.snippets.push(Snippet {
            trigger: "undo that".into(),
            expansion: "UNDO".into(),
        });
        assert!(matches!(
            parse("undo that", &c),
            SpokenOutcome::Snippet { .. }
        ));
    }

    #[test]
    fn whole_utterance_new_line() {
        assert_eq!(parse("New line.", &cfg()), text("\n"));
        assert_eq!(parse("new paragraph", &cfg()), text("\n\n"));
    }

    #[test]
    fn inline_new_line_between_sentences() {
        assert_eq!(
            parse("Hello there. New line. How are you?", &cfg()),
            text("Hello there.\nHow are you?")
        );
        assert_eq!(
            parse("Dear Sam, new paragraph, thanks for the update.", &cfg()),
            text("Dear Sam,\n\nthanks for the update.")
        );
    }

    #[test]
    fn new_line_at_end_of_clause() {
        assert_eq!(parse("Thanks. New line.", &cfg()), text("Thanks.\n"));
    }

    #[test]
    fn new_line_inside_phrase_stays_text() {
        for t in [
            "I need a new line of credit",
            "I need a new line of credit.",
            "Add a new line",
            "The new paragraph is too long.",
            "start a new line of products. Ok",
        ] {
            assert_eq!(parse(t, &cfg()), text(t), "{t}");
        }
    }

    #[test]
    fn literal_callers_can_disable_inline_breaks() {
        let o = ParseOptions {
            inline_breaks: false,
        };
        assert_eq!(
            parse_with("Hello. New line. Bye", &cfg(), o),
            text("Hello. New line. Bye")
        );
        // Whole-utterance commands and snippets still work.
        assert_eq!(
            parse_with("scratch that", &cfg(), o),
            cmd(SpokenCommand::ScratchThat)
        );
        assert!(matches!(
            parse_with("my email", &cfg(), o),
            SpokenOutcome::Snippet { .. }
        ));
    }

    #[test]
    fn plain_text_is_untouched() {
        assert_eq!(parse("Just some words.", &cfg()), text("Just some words."));
    }

    #[test]
    fn json_shapes() {
        let v = serde_json::to_value(parse("scratch that", &cfg())).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"kind":"command","command":{"kind":"scratchThat"}})
        );
        let v = serde_json::to_value(parse("my email", &cfg())).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"kind":"snippet","trigger":"my email","expansion":"me@example.com"})
        );
        let v = serde_json::to_value(text("hi")).unwrap();
        assert_eq!(v, serde_json::json!({"kind":"text","text":"hi"}));
    }
}
