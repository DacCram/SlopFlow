//! Fast-loop personalization (work package P2-B).
//!
//! Planned submodules: `diff` (word/phrase alignment pasted -> edited), `classifier`
//! (`EditKind` from phonetic distance, edit size, dropped endings, custom nouns), `store`
//! (SQLite: dictations, confusions, dictionary; purge, export JSONL, audio size cap),
//! `retrieval` (top-K confusion pairs by phonetic similarity to raw ASR, app scope, recency;
//! top 20–60 glossary terms). Seeds: Slopcards, Slopnotes, SlopView, OpenView, Henley, PwC,
//! AC113, AC116, LW1LBS.
