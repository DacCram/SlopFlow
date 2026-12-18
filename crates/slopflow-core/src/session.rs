//! AirPods HFP mic session manager: Smart Session Hold vs Instant Release (work package P1-B).
//!
//! Planned API: `MicSession::new(MicProfile, AirPodsHoldMode)`,
//! `MicSession::on_event(&mut self, SessionEvent) -> Vec<SessionCommand>` where events are
//! press/release/first-non-zero-PCM/stream-opened/closed/error/device-removed/arrived/tick and
//! commands are OpenStream/CloseStream/SetOverlay(OverlayState)/PlayReadyChime. Pure; timers
//! are driven by `Tick { t }` inputs.
