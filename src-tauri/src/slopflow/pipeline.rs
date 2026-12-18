//! Per-dictation pipeline hooks (P1-B/C/D, P2-A/B): `begin_session` (UIA context at
//! press), `condition_audio` (pre-ASR chain), `cleanup` (deterministic + LLM + validator),
//! `validate_and_paste` (focus/password/elevation guard), `learn` (flywheel record + edit
//! observer). Each is called from a single line in `actions.rs`.
