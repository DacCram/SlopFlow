//! Hold-Caps-Lock PTT wiring (P1-A). Routes `slopflow_core::ptt::PttAction`s to
//! `TranscriptionCoordinator::send_input("transcribe", "capslock", pressed, PushToTalk, ..)`
//! and `utils::cancel_current_operation`. Decide on Windows hardware whether Handy's
//! `handy-keys` capslock binding suffices or the dedicated `slopflow-win::keyboard` hook is
//! needed (LED/toggle suppression, Shift+Caps escape, watchdog, short-tap cancel).
