//! AirPods HFP mic session manager (work package P1-B).
//!
//! Pure state machine: no clocks, no OS calls. Time arrives through the `t` of each
//! [`SessionEvent`]; the glue feeds a `Tick` (~every 250 ms) so hold/readiness timers fire,
//! and executes the returned [`SessionCommand`]s.
//!
//! Behaviour summary
//! * **Cold press**: `OpenStream` + `ConnectingMic`. The first non-zero PCM frame (`FirstPcm`)
//!   flips to `Listening`, plays the ready chime and starts capture. press -> `FirstPcm` is
//!   recorded as `last_ready_ms`.
//! * **Smart Session Hold** (AirPods default): after release the stream stays open for
//!   `idle_grace_ms`; a `Tick` past that closes it so the headset returns to A2DP. A press
//!   while warm starts capture immediately (`include_preroll: true`, no chime).
//! * **Instant Release** ("On-Demand"): release closes the stream immediately.
//! * **Wired / Generic profiles** have no HFP penalty, so `AirPodsHoldMode` is ignored and the
//!   stream is kept warm for a fixed [`NON_HFP_GRACE_MS`] (pre-roll for quick re-presses).
//! * **Readiness timeout** ([`READY_TIMEOUT_MS`]): held with no `FirstPcm` -> `Error` overlay,
//!   `StopCapture{has_audio:false}`, `CloseStream`.
//! * Stream error / device removal closes the stream; the next press re-opens it.

use crate::contracts::{AirPodsHoldMode, MicProfile, MicStatus, Millis, OverlayState};

/// Max wait for the first real PCM after a press.
pub const READY_TIMEOUT_MS: Millis = 4_000;
/// Warm-hold for profiles without HFP (wired/generic).
pub const NON_HFP_GRACE_MS: Millis = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    Press {
        t: Millis,
    },
    Release {
        t: Millis,
    },
    Cancel {
        t: Millis,
    },
    StreamOpened {
        t: Millis,
    },
    /// First non-zero PCM frame arrived on the open stream.
    FirstPcm {
        t: Millis,
    },
    StreamClosed {
        t: Millis,
    },
    StreamError {
        t: Millis,
    },
    DeviceRemoved {
        t: Millis,
    },
    DeviceArrived {
        t: Millis,
    },
    Tick {
        t: Millis,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCommand {
    OpenStream,
    CloseStream,
    StartCapture {
        include_preroll: bool,
    },
    /// `has_audio == false` means the app should cancel/discard the utterance.
    StopCapture {
        has_audio: bool,
    },
    SetOverlay(OverlayState),
    PlayReadyChime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Closed,
    /// `OpenStream` issued, no PCM yet (also covers "opened, silent frames").
    Connecting,
    /// Real PCM is flowing.
    Flowing,
}

/// `MicStatus`-relevant fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SessionStatus {
    pub stream_open: bool,
    pub last_ready_ms: Option<u32>,
    pub hold_remaining_ms: Option<u32>,
}

impl SessionStatus {
    /// Copy these fields into a diagnostics `MicStatus`.
    pub fn apply_to(&self, status: &mut MicStatus) {
        status.stream_open = self.stream_open;
        status.last_ready_ms = self.last_ready_ms;
        status.hold_remaining_ms = self.hold_remaining_ms;
    }
}

#[derive(Debug, Clone)]
pub struct MicSession {
    profile: MicProfile,
    mode: AirPodsHoldMode,
    stream: Stream,
    /// Key (or equivalent) currently held for a dictation.
    held: bool,
    press_t: Millis,
    capturing: bool,
    /// Warm-hold expiry; only meaningful while not held.
    hold_deadline: Option<Millis>,
    last_ready_ms: Option<u32>,
}

impl MicSession {
    pub fn new(profile: MicProfile, mode: AirPodsHoldMode) -> Self {
        MicSession {
            profile,
            mode,
            stream: Stream::Closed,
            held: false,
            press_t: 0,
            capturing: false,
            hold_deadline: None,
            last_ready_ms: None,
        }
    }

    pub fn set_hold_mode(&mut self, mode: AirPodsHoldMode) {
        self.mode = mode;
    }

    pub fn set_profile(&mut self, profile: MicProfile) {
        self.profile = profile;
    }

    pub fn is_capturing(&self) -> bool {
        self.capturing
    }

    pub fn status(&self, now: Millis) -> SessionStatus {
        SessionStatus {
            stream_open: self.stream != Stream::Closed,
            last_ready_ms: self.last_ready_ms,
            hold_remaining_ms: if self.held || self.stream == Stream::Closed {
                None
            } else {
                self.hold_deadline
                    .map(|d| d.saturating_sub(now).min(u32::MAX as u64) as u32)
            },
        }
    }

    /// Grace after release, or `None` for "close immediately".
    fn grace(&self) -> Option<Millis> {
        match self.profile {
            MicProfile::AirPodsHfp => match self.mode {
                AirPodsHoldMode::SmartSessionHold { idle_grace_ms } => {
                    Some(idle_grace_ms as Millis)
                }
                AirPodsHoldMode::InstantRelease => None,
                // Effectively never: the stream stays open while SlopFlow runs.
                AirPodsHoldMode::AlwaysOpen => Some(Millis::from(u32::MAX)),
            },
            _ => Some(NON_HFP_GRACE_MS),
        }
    }

    /// Stream no longer needed right now (not held): close or arm the warm-hold timer.
    fn after_release(&mut self, t: Millis, out: &mut Vec<SessionCommand>) {
        if self.stream == Stream::Closed {
            return;
        }
        match self.grace() {
            Some(g) if g > 0 => self.hold_deadline = Some(t + g),
            _ => self.close(out),
        }
    }

    fn close(&mut self, out: &mut Vec<SessionCommand>) {
        if self.stream != Stream::Closed {
            out.push(SessionCommand::CloseStream);
        }
        self.stream = Stream::Closed;
        self.hold_deadline = None;
    }

    pub fn on_event(&mut self, ev: SessionEvent) -> Vec<SessionCommand> {
        let mut out = Vec::new();
        match ev {
            SessionEvent::Press { t } => {
                if self.held {
                    return out; // auto-repeat
                }
                self.held = true;
                self.press_t = t;
                self.hold_deadline = None;
                match self.stream {
                    Stream::Closed => {
                        self.stream = Stream::Connecting;
                        out.push(SessionCommand::OpenStream);
                        out.push(SessionCommand::SetOverlay(OverlayState::ConnectingMic));
                    }
                    Stream::Connecting => {
                        out.push(SessionCommand::SetOverlay(OverlayState::ConnectingMic));
                    }
                    Stream::Flowing => {
                        self.capturing = true;
                        out.push(SessionCommand::SetOverlay(OverlayState::Listening));
                        out.push(SessionCommand::StartCapture {
                            include_preroll: true,
                        });
                    }
                }
            }
            SessionEvent::Release { t } => {
                if !self.held {
                    return out;
                }
                self.held = false;
                if self.capturing {
                    self.capturing = false;
                    out.push(SessionCommand::StopCapture { has_audio: true });
                } else {
                    out.push(SessionCommand::StopCapture { has_audio: false });
                    out.push(SessionCommand::SetOverlay(OverlayState::Hidden));
                }
                self.after_release(t, &mut out);
            }
            SessionEvent::Cancel { t } => {
                let active = self.held || self.capturing;
                self.held = false;
                self.capturing = false;
                if active {
                    out.push(SessionCommand::StopCapture { has_audio: false });
                }
                out.push(SessionCommand::SetOverlay(OverlayState::Hidden));
                if active {
                    self.after_release(t, &mut out);
                }
            }
            SessionEvent::StreamOpened { .. } => {
                // Stream is open but real audio is not proven until FirstPcm.
                if self.stream == Stream::Closed {
                    self.stream = Stream::Connecting;
                }
            }
            SessionEvent::FirstPcm { t } => {
                if self.stream == Stream::Closed {
                    return out; // stray frame after close
                }
                self.stream = Stream::Flowing;
                if self.held && !self.capturing {
                    self.capturing = true;
                    self.last_ready_ms =
                        Some(t.saturating_sub(self.press_t).min(u32::MAX as u64) as u32);
                    out.push(SessionCommand::SetOverlay(OverlayState::Listening));
                    out.push(SessionCommand::PlayReadyChime);
                    out.push(SessionCommand::StartCapture {
                        include_preroll: false,
                    });
                }
            }
            SessionEvent::StreamClosed { .. }
            | SessionEvent::StreamError { .. }
            | SessionEvent::DeviceRemoved { .. } => {
                if self.stream == Stream::Closed {
                    return out; // already closed by us; the event is just the echo
                }
                let was_active = self.held;
                if self.capturing {
                    out.push(SessionCommand::StopCapture { has_audio: false });
                }
                self.capturing = false;
                self.held = false;
                // The stream is gone already for StreamClosed/DeviceRemoved; emitting
                // CloseStream is idempotent for the glue and releases our resources.
                self.close(&mut out);
                if was_active {
                    out.push(SessionCommand::SetOverlay(OverlayState::Error));
                }
            }
            SessionEvent::DeviceArrived { .. } => {
                // Nothing to do: the next press re-opens the stream on the (re-found) endpoint.
            }
            SessionEvent::Tick { t } => {
                if self.held && !self.capturing {
                    if self.stream != Stream::Closed
                        && t.saturating_sub(self.press_t) >= READY_TIMEOUT_MS
                    {
                        self.held = false;
                        out.push(SessionCommand::StopCapture { has_audio: false });
                        out.push(SessionCommand::SetOverlay(OverlayState::Error));
                        self.close(&mut out);
                    }
                } else if !self.held {
                    if let Some(d) = self.hold_deadline {
                        if t >= d {
                            self.close(&mut out);
                        }
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SessionCommand as C;
    use SessionEvent as E;

    fn smart() -> MicSession {
        MicSession::new(
            MicProfile::AirPodsHfp,
            AirPodsHoldMode::SmartSessionHold {
                idle_grace_ms: 20_000,
            },
        )
    }

    fn instant() -> MicSession {
        MicSession::new(MicProfile::AirPodsHfp, AirPodsHoldMode::InstantRelease)
    }

    /// Cold press at t=0, PCM at `ready`, release at `rel`.
    fn dictate(s: &mut MicSession, ready: Millis, rel: Millis) {
        s.on_event(E::Press { t: 0 });
        s.on_event(E::StreamOpened { t: 100 });
        s.on_event(E::FirstPcm { t: ready });
        s.on_event(E::Release { t: rel });
    }

    #[test]
    fn cold_press_opens_and_shows_connecting() {
        let mut s = smart();
        assert_eq!(
            s.on_event(E::Press { t: 0 }),
            vec![C::OpenStream, C::SetOverlay(OverlayState::ConnectingMic)]
        );
        assert!(s.status(0).stream_open);
    }

    #[test]
    fn stream_opened_alone_does_not_start_capture() {
        let mut s = smart();
        s.on_event(E::Press { t: 0 });
        assert!(s.on_event(E::StreamOpened { t: 300 }).is_empty());
        assert!(!s.is_capturing());
    }

    #[test]
    fn first_pcm_while_held_starts_listening_with_chime() {
        let mut s = smart();
        s.on_event(E::Press { t: 100 });
        s.on_event(E::StreamOpened { t: 200 });
        assert_eq!(
            s.on_event(E::FirstPcm { t: 1_300 }),
            vec![
                C::SetOverlay(OverlayState::Listening),
                C::PlayReadyChime,
                C::StartCapture {
                    include_preroll: false
                }
            ]
        );
        assert_eq!(s.status(1_300).last_ready_ms, Some(1_200));
    }

    #[test]
    fn release_while_capturing_stops_with_audio_smart_keeps_stream() {
        let mut s = smart();
        s.on_event(E::Press { t: 0 });
        s.on_event(E::FirstPcm { t: 500 });
        let cmds = s.on_event(E::Release { t: 3_000 });
        assert_eq!(cmds, vec![C::StopCapture { has_audio: true }]);
        assert!(s.status(3_000).stream_open);
        assert_eq!(s.status(3_000).hold_remaining_ms, Some(20_000));
    }

    #[test]
    fn hold_remaining_counts_down() {
        let mut s = smart();
        dictate(&mut s, 500, 1_000);
        assert_eq!(s.status(6_000).hold_remaining_ms, Some(15_000));
        assert_eq!(s.status(99_000).hold_remaining_ms, Some(0));
    }

    #[test]
    fn tick_before_grace_keeps_stream() {
        let mut s = smart();
        dictate(&mut s, 500, 1_000);
        assert!(s.on_event(E::Tick { t: 20_999 }).is_empty());
        assert!(s.status(20_999).stream_open);
    }

    #[test]
    fn tick_past_grace_closes_stream() {
        let mut s = smart();
        dictate(&mut s, 500, 1_000);
        assert_eq!(s.on_event(E::Tick { t: 21_000 }), vec![C::CloseStream]);
        let st = s.status(21_000);
        assert!(!st.stream_open);
        assert_eq!(st.hold_remaining_ms, None);
        // Only once.
        assert!(s.on_event(E::Tick { t: 22_000 }).is_empty());
    }

    #[test]
    fn warm_press_is_immediate_with_preroll_and_no_chime() {
        let mut s = smart();
        dictate(&mut s, 500, 1_000);
        assert_eq!(
            s.on_event(E::Press { t: 5_000 }),
            vec![
                C::SetOverlay(OverlayState::Listening),
                C::StartCapture {
                    include_preroll: true
                }
            ]
        );
        assert!(s.is_capturing());
        // Hold timer is suspended while held.
        assert!(s.on_event(E::Tick { t: 60_000 }).is_empty());
        assert_eq!(s.status(60_000).hold_remaining_ms, None);
    }

    #[test]
    fn warm_press_does_not_overwrite_cold_readiness() {
        let mut s = smart();
        dictate(&mut s, 800, 1_000);
        s.on_event(E::Press { t: 5_000 });
        assert_eq!(s.status(5_000).last_ready_ms, Some(800));
    }

    #[test]
    fn grace_restarts_after_second_dictation() {
        let mut s = smart();
        dictate(&mut s, 500, 1_000);
        s.on_event(E::Press { t: 10_000 });
        s.on_event(E::Release { t: 12_000 });
        assert!(s.on_event(E::Tick { t: 31_000 }).is_empty());
        assert_eq!(s.on_event(E::Tick { t: 32_000 }), vec![C::CloseStream]);
    }

    #[test]
    fn instant_release_closes_after_dictation() {
        let mut s = instant();
        s.on_event(E::Press { t: 0 });
        s.on_event(E::FirstPcm { t: 500 });
        assert_eq!(
            s.on_event(E::Release { t: 2_000 }),
            vec![C::StopCapture { has_audio: true }, C::CloseStream]
        );
        assert!(!s.status(2_000).stream_open);
    }

    #[test]
    fn instant_release_every_press_is_cold() {
        let mut s = instant();
        dictate(&mut s, 500, 1_000);
        assert_eq!(
            s.on_event(E::Press { t: 2_000 }),
            vec![C::OpenStream, C::SetOverlay(OverlayState::ConnectingMic)]
        );
    }

    #[test]
    fn release_before_pcm_smart_keeps_opening() {
        let mut s = smart();
        s.on_event(E::Press { t: 0 });
        let cmds = s.on_event(E::Release { t: 300 });
        assert_eq!(
            cmds,
            vec![
                C::StopCapture { has_audio: false },
                C::SetOverlay(OverlayState::Hidden)
            ]
        );
        assert!(s.status(300).stream_open);
        // Late PCM must not start a capture.
        assert!(s.on_event(E::FirstPcm { t: 900 }).is_empty());
        assert!(!s.is_capturing());
        // ...and the warm stream closes after the grace.
        assert_eq!(s.on_event(E::Tick { t: 20_300 }), vec![C::CloseStream]);
    }

    #[test]
    fn release_before_pcm_instant_closes() {
        let mut s = instant();
        s.on_event(E::Press { t: 0 });
        assert_eq!(
            s.on_event(E::Release { t: 300 }),
            vec![
                C::StopCapture { has_audio: false },
                C::SetOverlay(OverlayState::Hidden),
                C::CloseStream
            ]
        );
    }

    #[test]
    fn press_while_connecting_after_quick_release_waits_for_pcm() {
        let mut s = smart();
        s.on_event(E::Press { t: 0 });
        s.on_event(E::Release { t: 100 });
        assert_eq!(
            s.on_event(E::Press { t: 400 }),
            vec![C::SetOverlay(OverlayState::ConnectingMic)]
        );
        let cmds = s.on_event(E::FirstPcm { t: 900 });
        assert!(cmds.contains(&C::PlayReadyChime));
        assert_eq!(s.status(900).last_ready_ms, Some(500));
    }

    #[test]
    fn readiness_timeout_errors_and_closes() {
        let mut s = smart();
        s.on_event(E::Press { t: 1_000 });
        assert!(s.on_event(E::Tick { t: 4_999 }).is_empty());
        assert_eq!(
            s.on_event(E::Tick { t: 5_000 }),
            vec![
                C::StopCapture { has_audio: false },
                C::SetOverlay(OverlayState::Error),
                C::CloseStream
            ]
        );
        assert!(!s.status(5_000).stream_open);
        // Late Release is a no-op, next press re-opens.
        assert!(s.on_event(E::Release { t: 6_000 }).is_empty());
        assert_eq!(s.on_event(E::Press { t: 7_000 })[0], C::OpenStream);
    }

    #[test]
    fn no_timeout_once_capturing() {
        let mut s = smart();
        s.on_event(E::Press { t: 0 });
        s.on_event(E::FirstPcm { t: 500 });
        assert!(s.on_event(E::Tick { t: 30_000 }).is_empty());
        assert!(s.is_capturing());
    }

    #[test]
    fn stream_error_while_capturing_errors_and_closes() {
        let mut s = smart();
        s.on_event(E::Press { t: 0 });
        s.on_event(E::FirstPcm { t: 500 });
        assert_eq!(
            s.on_event(E::StreamError { t: 2_000 }),
            vec![
                C::StopCapture { has_audio: false },
                C::CloseStream,
                C::SetOverlay(OverlayState::Error)
            ]
        );
        assert!(!s.is_capturing());
        assert!(s.on_event(E::Release { t: 2_500 }).is_empty());
    }

    #[test]
    fn stream_error_while_idle_warm_just_closes() {
        let mut s = smart();
        dictate(&mut s, 500, 1_000);
        assert_eq!(
            s.on_event(E::StreamError { t: 5_000 }),
            vec![C::CloseStream]
        );
        assert_eq!(s.on_event(E::Press { t: 6_000 })[0], C::OpenStream);
    }

    #[test]
    fn device_removed_while_connecting_errors() {
        let mut s = smart();
        s.on_event(E::Press { t: 0 });
        assert_eq!(
            s.on_event(E::DeviceRemoved { t: 200 }),
            vec![C::CloseStream, C::SetOverlay(OverlayState::Error)]
        );
    }

    #[test]
    fn device_removed_idle_then_arrived_then_press_reopens() {
        let mut s = smart();
        dictate(&mut s, 500, 1_000);
        assert_eq!(
            s.on_event(E::DeviceRemoved { t: 3_000 }),
            vec![C::CloseStream]
        );
        assert!(s.on_event(E::DeviceArrived { t: 8_000 }).is_empty());
        assert_eq!(
            s.on_event(E::Press { t: 9_000 }),
            vec![C::OpenStream, C::SetOverlay(OverlayState::ConnectingMic)]
        );
    }

    #[test]
    fn stream_closed_echo_after_our_close_is_noop() {
        let mut s = instant();
        dictate(&mut s, 500, 1_000);
        assert!(s.on_event(E::StreamClosed { t: 1_050 }).is_empty());
    }

    #[test]
    fn cancel_while_capturing() {
        let mut s = smart();
        s.on_event(E::Press { t: 0 });
        s.on_event(E::FirstPcm { t: 500 });
        assert_eq!(
            s.on_event(E::Cancel { t: 900 }),
            vec![
                C::StopCapture { has_audio: false },
                C::SetOverlay(OverlayState::Hidden)
            ]
        );
        assert!(!s.is_capturing());
        // Key still down: its release is ignored, stream stays warm.
        assert!(s.on_event(E::Release { t: 1_200 }).is_empty());
        assert!(s.status(1_200).stream_open);
        assert_eq!(s.status(1_200).hold_remaining_ms, Some(19_700));
    }

    #[test]
    fn cancel_instant_closes_stream() {
        let mut s = instant();
        s.on_event(E::Press { t: 0 });
        s.on_event(E::FirstPcm { t: 500 });
        assert_eq!(
            s.on_event(E::Cancel { t: 900 }),
            vec![
                C::StopCapture { has_audio: false },
                C::SetOverlay(OverlayState::Hidden),
                C::CloseStream
            ]
        );
    }

    #[test]
    fn cancel_when_idle_only_hides() {
        let mut s = smart();
        assert_eq!(
            s.on_event(E::Cancel { t: 10 }),
            vec![C::SetOverlay(OverlayState::Hidden)]
        );
    }

    #[test]
    fn repeated_press_is_ignored() {
        let mut s = smart();
        s.on_event(E::Press { t: 0 });
        assert!(s.on_event(E::Press { t: 30 }).is_empty());
    }

    #[test]
    fn stray_release_is_ignored() {
        let mut s = smart();
        assert!(s.on_event(E::Release { t: 0 }).is_empty());
    }

    #[test]
    fn stray_pcm_on_closed_stream_ignored() {
        let mut s = smart();
        assert!(s.on_event(E::FirstPcm { t: 5 }).is_empty());
        assert!(!s.status(5).stream_open);
    }

    #[test]
    fn instant_zero_grace_smart_closes_immediately() {
        let mut s = MicSession::new(
            MicProfile::AirPodsHfp,
            AirPodsHoldMode::SmartSessionHold { idle_grace_ms: 0 },
        );
        dictate(&mut s, 500, 1_000);
        assert!(!s.status(1_000).stream_open);
    }

    #[test]
    fn wired_profile_uses_fixed_short_hold_regardless_of_mode() {
        let mut s = MicSession::new(
            MicProfile::WiredUsbWideband,
            AirPodsHoldMode::InstantRelease,
        );
        dictate(&mut s, 50, 1_000);
        assert!(s.status(1_000).stream_open);
        assert_eq!(
            s.status(1_000).hold_remaining_ms,
            Some(NON_HFP_GRACE_MS as u32)
        );
        assert_eq!(
            s.on_event(E::Tick {
                t: 1_000 + NON_HFP_GRACE_MS
            }),
            vec![C::CloseStream]
        );
    }

    #[test]
    fn set_hold_mode_applies_to_next_release() {
        let mut s = smart();
        s.set_hold_mode(AirPodsHoldMode::InstantRelease);
        s.on_event(E::Press { t: 0 });
        s.on_event(E::FirstPcm { t: 100 });
        assert!(s.on_event(E::Release { t: 500 }).contains(&C::CloseStream));
    }

    #[test]
    fn status_applies_to_mic_status() {
        let mut s = smart();
        dictate(&mut s, 700, 1_000);
        let mut ms = MicStatus::default();
        s.status(2_000).apply_to(&mut ms);
        assert!(ms.stream_open);
        assert_eq!(ms.last_ready_ms, Some(700));
        assert_eq!(ms.hold_remaining_ms, Some(19_000));
    }
}
