//! Hold-Caps-Lock push-to-talk state machine (work package P1-A).
//!
//! Pure: no clocks, no OS calls. Time only arrives through the `t` field of each [`PttInput`].
//! The Windows glue (`slopflow-win::keyboard`, or `handy-keys` events plus a watchdog) feeds it
//! and executes the returned [`PttAction`]s; the [`HookVerdict`] tells a low-level hook whether
//! to swallow the physical event.
//!
//! Two event sources must work:
//! * **De-duplicated source** (`handy-keys`): one KeyDown, one KeyUp, never the passthrough
//!   edges, and the KeyUp is lost when Shift is pressed mid-hold. Covered by the watchdog.
//! * **Raw LL hook**: every edge including OS auto-repeat KeyDowns and injected events.
//!
//! Design choices (see tests for the exact behaviour):
//! * A KeyUp while dictating always ends the hold, whatever modifiers are down at that moment.
//! * After a cancel/synthesized release the machine remembers whether the key may still be
//!   physically down (`phys_held`) so auto-repeat and the late KeyUp are swallowed silently.
//!   After a *watchdog-confirmed* physical release we instead arm `ignore_next_up`, which is
//!   cleared by the next KeyDown, so a lost KeyUp can never eat the next press.
//! * Toggle mode: the first press starts, the first release is ignored, the next press stops.
//!   The watchdog never synthesizes a stop in toggle mode (the key is legitimately up); only
//!   `max_hold_ms` does. A stop press under `min_hold_ms` after the start is a silent ShortTap.
//! * Chord detection only looks at non-modifier keys; the glue should not forward modifier
//!   presses as `OtherKeyDown`.
//! * Double-tap compares the first tap's release time with the second tap's press time.
//! * Hands-free latch (`double_tap_latch`, hold mode only): tap, then press again within
//!   `double_tap_window_ms` of the first tap's *press*. The second press starts a dictation that
//!   stays on after release. While latched the watchdog never stops it, other keys never cancel
//!   it, and the next press stops it (at the press, swallowing its repeats and release).
//!   `max_hold_ms` and `SessionInterrupted` still end it. The latch takes precedence over the
//!   `DoubleTap` escape, which would otherwise consume the same gesture.

use crate::contracts::{
    CancelReason, CapsEscape, HookVerdict, Millis, PttAction, PttConfig, PttInput,
};

#[derive(Debug, Clone, Copy)]
struct Dictating {
    start: Millis,
    /// Toggle mode: the key has been released at least once since the start press.
    released: bool,
    /// Hands-free: the key is legitimately up and the next press stops.
    latched: bool,
    /// Latched mode: the key is currently physically down (press seen, no release yet).
    key_down: bool,
}

#[derive(Debug, Clone)]
pub struct PttMachine {
    cfg: PttConfig,
    dictating: Option<Dictating>,
    /// Key believed physically down while we are *not* dictating (after cancel / max-hold).
    phys_held: bool,
    /// A Shift+Caps press was passed through; its repeats and KeyUp pass through too.
    passthrough_down: bool,
    /// Swallow exactly one stray KeyUp (after a watchdog-synthesized release).
    ignore_next_up: bool,
    not_down_ticks: u8,
    /// Release time of the last short tap (double-tap escape).
    last_short_tap_up: Option<Millis>,
    /// Press time of the last short tap (hands-free latch window).
    last_short_tap_press: Option<Millis>,
}

impl PttMachine {
    pub fn new(cfg: PttConfig) -> Self {
        Self {
            cfg,
            dictating: None,
            phys_held: false,
            passthrough_down: false,
            ignore_next_up: false,
            not_down_ticks: 0,
            last_short_tap_up: None,
            last_short_tap_press: None,
        }
    }

    pub fn config(&self) -> &PttConfig {
        &self.cfg
    }

    /// True while a dictation is in progress (capturing).
    pub fn is_active(&self) -> bool {
        self.dictating.is_some()
    }

    /// True while a hands-free (double-tap latched) dictation is running.
    pub fn is_latched(&self) -> bool {
        self.dictating.is_some_and(|d| d.latched)
    }

    /// Press time of the current dictation, if any.
    pub fn held_since(&self) -> Option<Millis> {
        self.dictating.map(|d| d.start)
    }

    /// Whether the glue should keep the watchdog ticking. Stays true while latched: the
    /// watchdog never stops a latched dictation, but its ticks are what enforce `max_hold_ms`.
    pub fn needs_watchdog(&self) -> bool {
        self.dictating.is_some() || self.phys_held
    }

    fn shift_escape(&self) -> bool {
        matches!(
            self.cfg.escape,
            CapsEscape::ShiftCapsLock | CapsEscape::Both
        )
    }

    fn double_tap_escape(&self) -> bool {
        matches!(self.cfg.escape, CapsEscape::DoubleTap | CapsEscape::Both)
            && !self.cfg.toggle_mode
            && !self.latch_enabled()
    }

    fn latch_enabled(&self) -> bool {
        self.cfg.double_tap_latch && !self.cfg.toggle_mode
    }

    fn reset_idle(&mut self) {
        self.dictating = None;
        self.phys_held = false;
        self.not_down_ticks = 0;
    }

    pub fn on_input(&mut self, input: PttInput) -> (HookVerdict, Vec<PttAction>) {
        use HookVerdict::{PassThrough, Swallow};
        match input {
            PttInput::KeyDown { injected: true, .. } | PttInput::KeyUp { injected: true, .. } => {
                (PassThrough, vec![])
            }
            PttInput::KeyDown { t, mods, .. } => self.key_down(t, mods.shift),
            PttInput::KeyUp { t, .. } => self.key_up(t),
            PttInput::OtherKeyDown { t, .. } => {
                let mut actions = vec![];
                if let Some(d) = self.dictating {
                    let in_window = t.saturating_sub(d.start) < u64::from(self.cfg.min_hold_ms);
                    if in_window && !d.released && !d.latched {
                        // Caps used as a modifier / user typing: abort silently, keep tracking
                        // the physical key so repeats and the KeyUp are swallowed.
                        self.dictating = None;
                        self.phys_held = true;
                        actions.push(PttAction::Cancel {
                            t,
                            reason: CancelReason::ChordDetected,
                            silent: true,
                        });
                    }
                }
                (PassThrough, actions)
            }
            PttInput::WatchdogTick { t, physically_down } => {
                (Swallow, self.watchdog(t, physically_down))
            }
            PttInput::SessionInterrupted { t } => {
                let mut actions = vec![];
                if self.dictating.is_some() {
                    actions.push(PttAction::Cancel {
                        t,
                        reason: CancelReason::SessionInterrupted,
                        silent: false,
                    });
                }
                let was_down = self.dictating.is_some() || self.phys_held;
                self.reset_idle();
                // The key-up may happen on the other desktop and never reach us.
                self.ignore_next_up = was_down;
                self.passthrough_down = false;
                self.last_short_tap_press = None;
                (PassThrough, actions)
            }
            PttInput::FocusChanged { .. } => (PassThrough, vec![]),
        }
    }

    fn key_down(&mut self, t: Millis, shift: bool) -> (HookVerdict, Vec<PttAction>) {
        use HookVerdict::{PassThrough, Swallow};
        if self.passthrough_down {
            return (PassThrough, vec![]); // auto-repeat of an escaped press
        }
        self.ignore_next_up = false;
        if let Some(d) = self.dictating {
            if d.latched {
                if d.key_down {
                    return (Swallow, vec![]); // auto-repeat of the latching press
                }
                // Next press while latched: stop at the press so it feels instant.
                self.dictating = None;
                self.phys_held = true;
                self.not_down_ticks = 0;
                self.last_short_tap_press = None;
                self.last_short_tap_up = None;
                let held = u32::try_from(t.saturating_sub(d.start)).unwrap_or(u32::MAX);
                return (
                    Swallow,
                    vec![PttAction::StopAndTranscribe {
                        t,
                        held_ms: held,
                        synthesized_release: false,
                    }],
                );
            }
            if self.cfg.toggle_mode && d.released {
                // Second press stops the toggle session.
                self.dictating = None;
                self.phys_held = true;
                self.not_down_ticks = 0;
                let held = t.saturating_sub(d.start);
                return (Swallow, vec![self.stop_or_cancel(t, held, false)]);
            }
            return (Swallow, vec![]); // auto-repeat
        }
        if self.phys_held {
            return (Swallow, vec![]); // auto-repeat after a cancel
        }
        if shift && self.shift_escape() {
            self.passthrough_down = true;
            return (PassThrough, vec![]);
        }
        let latch = self.latch_enabled()
            && self
                .last_short_tap_press
                .is_some_and(|p| t.saturating_sub(p) <= u64::from(self.cfg.double_tap_window_ms));
        self.last_short_tap_press = None;
        self.dictating = Some(Dictating {
            start: t,
            released: false,
            latched: latch,
            key_down: true,
        });
        self.not_down_ticks = 0;
        (Swallow, vec![PttAction::StartDictation { t }])
    }

    fn key_up(&mut self, t: Millis) -> (HookVerdict, Vec<PttAction>) {
        use HookVerdict::{PassThrough, Swallow};
        if self.passthrough_down {
            self.passthrough_down = false;
            return (PassThrough, vec![]);
        }
        if let Some(d) = self.dictating {
            if d.latched {
                if let Some(dd) = self.dictating.as_mut() {
                    dd.key_down = false;
                }
                self.not_down_ticks = 0;
                return (Swallow, vec![]);
            }
            if self.cfg.toggle_mode {
                if let Some(dd) = self.dictating.as_mut() {
                    dd.released = true;
                }
                self.not_down_ticks = 0;
                return (Swallow, vec![]);
            }
            self.dictating = None;
            self.not_down_ticks = 0;
            let held = t.saturating_sub(d.start);
            let mut actions = vec![self.stop_or_cancel(t, held, false)];
            self.last_short_tap_press = if self.latch_enabled()
                && matches!(
                    actions[0],
                    PttAction::Cancel {
                        reason: CancelReason::ShortTap,
                        ..
                    }
                ) {
                Some(d.start)
            } else {
                None
            };
            if matches!(actions[0], PttAction::Cancel { .. }) && self.double_tap_escape() {
                let window = u64::from(self.cfg.double_tap_window_ms);
                match self.last_short_tap_up {
                    Some(prev) if d.start.saturating_sub(prev) <= window => {
                        self.last_short_tap_up = None;
                        actions.push(PttAction::ToggleRealCapsLock);
                    }
                    _ => self.last_short_tap_up = Some(t),
                }
            }
            return (Swallow, actions);
        }
        self.phys_held = false;
        self.ignore_next_up = false;
        (Swallow, vec![])
    }

    fn stop_or_cancel(&self, t: Millis, held: Millis, synthesized: bool) -> PttAction {
        if held < u64::from(self.cfg.min_hold_ms) {
            PttAction::Cancel {
                t,
                reason: CancelReason::ShortTap,
                silent: true,
            }
        } else {
            PttAction::StopAndTranscribe {
                t,
                held_ms: u32::try_from(held).unwrap_or(u32::MAX),
                synthesized_release: synthesized,
            }
        }
    }

    fn watchdog(&mut self, t: Millis, physically_down: bool) -> Vec<PttAction> {
        if physically_down {
            self.not_down_ticks = 0;
        } else {
            self.not_down_ticks = self.not_down_ticks.saturating_add(1);
        }
        let lost = !physically_down && self.not_down_ticks >= self.cfg.watchdog_release_ticks;
        if let Some(d) = self.dictating {
            let held = t.saturating_sub(d.start);
            if held >= u64::from(self.cfg.max_hold_ms) {
                // Key may still be down: keep swallowing until its KeyUp / a confirmed release.
                // A latched key is up (unless its latching press is still held).
                self.dictating = None;
                self.phys_held = !d.latched || d.key_down;
                self.not_down_ticks = 0;
                return vec![self.stop_or_cancel(t, held, true)];
            }
            if d.latched {
                return vec![]; // hands-free: only max_hold, the next press or an interrupt end it
            }
            if lost {
                if self.cfg.toggle_mode {
                    if let Some(dd) = self.dictating.as_mut() {
                        dd.released = true; // legitimately up (or its KeyUp was lost)
                    }
                    return vec![];
                }
                self.dictating = None;
                self.not_down_ticks = 0;
                self.ignore_next_up = true;
                return vec![self.stop_or_cancel(t, held, true)];
            }
        } else if self.phys_held && lost {
            self.phys_held = false;
            self.not_down_ticks = 0;
            self.ignore_next_up = true;
        }
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::Modifiers;
    use HookVerdict::{PassThrough, Swallow};

    const NO: Modifiers = Modifiers {
        shift: false,
        ctrl: false,
        alt: false,
        win: false,
    };
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        ctrl: false,
        alt: false,
        win: false,
    };

    fn m() -> PttMachine {
        PttMachine::new(PttConfig::default())
    }
    fn down(t: Millis) -> PttInput {
        PttInput::KeyDown {
            t,
            mods: NO,
            injected: false,
        }
    }
    fn up(t: Millis) -> PttInput {
        PttInput::KeyUp {
            t,
            mods: NO,
            injected: false,
        }
    }
    fn tick(t: Millis, d: bool) -> PttInput {
        PttInput::WatchdogTick {
            t,
            physically_down: d,
        }
    }
    fn is_stop(a: &PttAction) -> bool {
        matches!(a, PttAction::StopAndTranscribe { .. })
    }

    #[test]
    fn press_starts_and_swallows() {
        let mut p = m();
        let (v, a) = p.on_input(down(1000));
        assert_eq!(v, Swallow);
        assert_eq!(a, vec![PttAction::StartDictation { t: 1000 }]);
        assert!(p.is_active());
        assert_eq!(p.held_since(), Some(1000));
    }

    #[test]
    fn release_after_min_hold_stops() {
        let mut p = m();
        p.on_input(down(1000));
        let (v, a) = p.on_input(up(2500));
        assert_eq!(v, Swallow);
        assert_eq!(
            a,
            vec![PttAction::StopAndTranscribe {
                t: 2500,
                held_ms: 1500,
                synthesized_release: false
            }]
        );
        assert!(!p.is_active());
    }

    #[test]
    fn short_tap_is_silent_cancel() {
        let mut p = m();
        p.on_input(down(1000));
        let (_, a) = p.on_input(up(1100));
        assert_eq!(
            a,
            vec![PttAction::Cancel {
                t: 1100,
                reason: CancelReason::ShortTap,
                silent: true
            }]
        );
    }

    #[test]
    fn exactly_min_hold_stops() {
        let mut p = m();
        p.on_input(down(0));
        let (_, a) = p.on_input(up(180));
        assert!(is_stop(&a[0]));
    }

    #[test]
    fn auto_repeat_burst_is_swallowed_without_actions() {
        let mut p = m();
        p.on_input(down(0));
        for i in 1..30 {
            let (v, a) = p.on_input(down(i * 33));
            assert_eq!(v, Swallow);
            assert!(a.is_empty());
        }
        let (_, a) = p.on_input(up(1200));
        assert_eq!(a.len(), 1);
        assert!(is_stop(&a[0]));
    }

    #[test]
    fn handy_keys_style_source_no_repeats() {
        let mut p = m();
        let (_, a) = p.on_input(down(0));
        assert_eq!(a.len(), 1);
        let (_, a) = p.on_input(up(900));
        assert!(is_stop(&a[0]));
        assert!(!p.is_active());
    }

    #[test]
    fn shift_caps_passes_through_both_edges() {
        let mut p = m();
        let (v, a) = p.on_input(PttInput::KeyDown {
            t: 0,
            mods: SHIFT,
            injected: false,
        });
        assert_eq!(v, PassThrough);
        assert!(a.is_empty());
        assert!(!p.is_active());
        // repeat and KeyUp (even with shift already released) pass through
        assert_eq!(p.on_input(down(30)).0, PassThrough);
        let (v, a) = p.on_input(up(100));
        assert_eq!(v, PassThrough);
        assert!(a.is_empty());
        // next plain press works
        assert_eq!(p.on_input(down(500)).1.len(), 1);
    }

    #[test]
    fn shift_does_not_escape_when_escape_none() {
        let mut p = PttMachine::new(PttConfig {
            escape: CapsEscape::None,
            ..Default::default()
        });
        let (v, a) = p.on_input(PttInput::KeyDown {
            t: 0,
            mods: SHIFT,
            injected: false,
        });
        assert_eq!(v, Swallow);
        assert_eq!(a.len(), 1);
    }

    #[test]
    fn injected_events_pass_through_and_are_ignored() {
        let mut p = m();
        let (v, a) = p.on_input(PttInput::KeyDown {
            t: 0,
            mods: NO,
            injected: true,
        });
        assert_eq!(v, PassThrough);
        assert!(a.is_empty());
        let (v, a) = p.on_input(PttInput::KeyUp {
            t: 5,
            mods: NO,
            injected: true,
        });
        assert_eq!(v, PassThrough);
        assert!(a.is_empty());
        assert!(!p.is_active());
    }

    #[test]
    fn injected_events_do_not_disturb_active_hold() {
        let mut p = m();
        p.on_input(down(0));
        p.on_input(PttInput::KeyUp {
            t: 50,
            mods: NO,
            injected: true,
        });
        assert!(p.is_active());
    }

    #[test]
    fn double_tap_toggles_real_caps() {
        let mut p = PttMachine::new(PttConfig {
            escape: CapsEscape::DoubleTap,
            double_tap_latch: false,
            ..Default::default()
        });
        p.on_input(down(0));
        let (_, a) = p.on_input(up(80));
        assert_eq!(a.len(), 1); // first tap: silent cancel only
        p.on_input(down(200));
        let (v, a) = p.on_input(up(270));
        assert_eq!(v, Swallow);
        assert_eq!(a.len(), 2);
        assert!(matches!(a[0], PttAction::Cancel { silent: true, .. }));
        assert_eq!(a[1], PttAction::ToggleRealCapsLock);
    }

    #[test]
    fn double_tap_outside_window_does_not_toggle() {
        let mut p = PttMachine::new(PttConfig {
            escape: CapsEscape::Both,
            double_tap_latch: false,
            ..Default::default()
        });
        p.on_input(down(0));
        p.on_input(up(80));
        p.on_input(down(1000));
        let (_, a) = p.on_input(up(1080));
        assert_eq!(a.len(), 1);
    }

    #[test]
    fn double_tap_disabled_by_default_escape() {
        let mut p = PttMachine::new(PttConfig {
            double_tap_latch: false,
            ..Default::default()
        });
        p.on_input(down(0));
        p.on_input(up(80));
        p.on_input(down(150));
        let (_, a) = p.on_input(up(220));
        assert_eq!(a.len(), 1);
    }

    #[test]
    fn double_tap_does_not_chain_into_triple() {
        let mut p = PttMachine::new(PttConfig {
            escape: CapsEscape::DoubleTap,
            double_tap_latch: false,
            ..Default::default()
        });
        for base in [0u64, 200] {
            p.on_input(down(base));
            p.on_input(up(base + 60));
        }
        p.on_input(down(400));
        let (_, a) = p.on_input(up(460));
        assert_eq!(a.len(), 1); // third tap starts a new pair
    }

    #[test]
    fn watchdog_synthesizes_release_after_lost_keyup() {
        let mut p = m();
        p.on_input(down(0));
        assert!(p.on_input(tick(100, true)).1.is_empty());
        assert!(p.on_input(tick(200, false)).1.is_empty());
        assert!(p.on_input(tick(300, false)).1.is_empty());
        let (_, a) = p.on_input(tick(400, false));
        assert_eq!(
            a,
            vec![PttAction::StopAndTranscribe {
                t: 400,
                held_ms: 400,
                synthesized_release: true
            }]
        );
        assert!(!p.is_active());
    }

    #[test]
    fn watchdog_counter_resets_when_key_seen_down() {
        let mut p = m();
        p.on_input(down(0));
        p.on_input(tick(100, false));
        p.on_input(tick(200, false));
        p.on_input(tick(300, true));
        assert!(p.on_input(tick(400, false)).1.is_empty());
        assert!(p.is_active());
    }

    #[test]
    fn watchdog_short_hold_is_short_tap_cancel() {
        let mut p = PttMachine::new(PttConfig {
            min_hold_ms: 500,
            ..Default::default()
        });
        p.on_input(down(0));
        p.on_input(tick(100, false));
        p.on_input(tick(200, false));
        let (_, a) = p.on_input(tick(300, false));
        assert!(matches!(
            a[0],
            PttAction::Cancel {
                reason: CancelReason::ShortTap,
                silent: true,
                ..
            }
        ));
    }

    #[test]
    fn stray_keyup_after_synthesized_release_is_ignored() {
        let mut p = m();
        p.on_input(down(0));
        for t in [100, 200, 300] {
            p.on_input(tick(t, false));
        }
        let (v, a) = p.on_input(up(350));
        assert_eq!(v, Swallow);
        assert!(a.is_empty());
        // and the machine still works
        assert_eq!(p.on_input(down(1000)).1.len(), 1);
    }

    #[test]
    fn lost_keyup_never_eats_next_press() {
        let mut p = m();
        p.on_input(down(0));
        for t in [100, 200, 300] {
            p.on_input(tick(t, false));
        }
        // KeyUp never arrives; a new press must start cleanly.
        let (_, a) = p.on_input(down(2000));
        assert_eq!(a, vec![PttAction::StartDictation { t: 2000 }]);
        let (_, a) = p.on_input(up(3000));
        assert!(is_stop(&a[0]));
    }

    #[test]
    fn shift_mid_hold_keyup_with_shift_still_stops() {
        let mut p = m();
        p.on_input(down(0));
        let (v, a) = p.on_input(PttInput::KeyUp {
            t: 1000,
            mods: SHIFT,
            injected: false,
        });
        assert_eq!(v, Swallow);
        assert!(is_stop(&a[0]));
    }

    #[test]
    fn max_hold_synthesizes_stop_then_swallows_repeats() {
        let mut p = PttMachine::new(PttConfig {
            max_hold_ms: 5000,
            ..Default::default()
        });
        p.on_input(down(0));
        let (_, a) = p.on_input(tick(5000, true));
        assert_eq!(
            a,
            vec![PttAction::StopAndTranscribe {
                t: 5000,
                held_ms: 5000,
                synthesized_release: true
            }]
        );
        assert!(p.needs_watchdog());
        // key is still down: repeats must not restart dictation
        let (v, a) = p.on_input(down(5030));
        assert_eq!(v, Swallow);
        assert!(a.is_empty());
        let (v, a) = p.on_input(up(6000));
        assert_eq!(v, Swallow);
        assert!(a.is_empty());
        assert!(!p.needs_watchdog());
    }

    #[test]
    fn chord_within_min_hold_cancels_silently() {
        let mut p = m();
        p.on_input(down(0));
        let (v, a) = p.on_input(PttInput::OtherKeyDown { t: 50, vk: 0x41 });
        assert_eq!(v, PassThrough);
        assert_eq!(
            a,
            vec![PttAction::Cancel {
                t: 50,
                reason: CancelReason::ChordDetected,
                silent: true
            }]
        );
        assert!(!p.is_active());
        // repeats + keyup are swallowed silently
        assert!(p.on_input(down(80)).1.is_empty());
        let (v, a) = p.on_input(up(400));
        assert_eq!(v, Swallow);
        assert!(a.is_empty());
    }

    #[test]
    fn other_keys_after_min_hold_are_ignored() {
        let mut p = m();
        p.on_input(down(0));
        let (_, a) = p.on_input(PttInput::OtherKeyDown { t: 500, vk: 0x41 });
        assert!(a.is_empty());
        assert!(p.is_active());
    }

    #[test]
    fn other_key_while_idle_is_noop() {
        let mut p = m();
        let (v, a) = p.on_input(PttInput::OtherKeyDown { t: 10, vk: 0x41 });
        assert_eq!(v, PassThrough);
        assert!(a.is_empty());
    }

    #[test]
    fn session_interrupt_cancels_loudly_and_resets() {
        let mut p = m();
        p.on_input(down(0));
        let (_, a) = p.on_input(PttInput::SessionInterrupted { t: 700 });
        assert_eq!(
            a,
            vec![PttAction::Cancel {
                t: 700,
                reason: CancelReason::SessionInterrupted,
                silent: false
            }]
        );
        assert!(!p.is_active());
        // Key-up may never arrive; next press starts fresh.
        assert_eq!(p.on_input(down(5000)).1.len(), 1);
    }

    #[test]
    fn session_interrupt_while_idle_is_silent() {
        let mut p = m();
        assert!(p
            .on_input(PttInput::SessionInterrupted { t: 1 })
            .1
            .is_empty());
    }

    #[test]
    fn focus_change_is_informational() {
        let mut p = m();
        p.on_input(down(0));
        let (_, a) = p.on_input(PttInput::FocusChanged { t: 300 });
        assert!(a.is_empty());
        assert!(p.is_active());
    }

    #[test]
    fn duplicate_and_orphan_keyups_are_harmless() {
        let mut p = m();
        let (v, a) = p.on_input(up(10)); // orphan
        assert_eq!(v, Swallow);
        assert!(a.is_empty());
        p.on_input(down(100));
        assert_eq!(p.on_input(up(1000)).1.len(), 1);
        assert!(p.on_input(up(1005)).1.is_empty()); // duplicate
    }

    #[test]
    fn watchdog_idle_is_noop() {
        let mut p = m();
        for t in 0..10 {
            assert!(p.on_input(tick(t * 100, false)).1.is_empty());
        }
    }

    #[test]
    fn toggle_mode_press_start_press_stop() {
        let mut p = PttMachine::new(PttConfig {
            toggle_mode: true,
            ..Default::default()
        });
        assert_eq!(p.on_input(down(0)).1.len(), 1);
        assert!(p.on_input(up(100)).1.is_empty()); // first release ignored (even a short one)
        assert!(p.is_active());
        let (v, a) = p.on_input(down(3000));
        assert_eq!(v, Swallow);
        assert_eq!(
            a,
            vec![PttAction::StopAndTranscribe {
                t: 3000,
                held_ms: 3000,
                synthesized_release: false
            }]
        );
        assert!(p.on_input(up(3100)).1.is_empty());
        assert!(!p.is_active());
    }

    #[test]
    fn toggle_mode_watchdog_does_not_stop_but_max_hold_does() {
        let mut p = PttMachine::new(PttConfig {
            toggle_mode: true,
            max_hold_ms: 2000,
            ..Default::default()
        });
        p.on_input(down(0));
        p.on_input(up(100));
        for t in [200, 300, 400, 500] {
            assert!(p.on_input(tick(t, false)).1.is_empty());
        }
        assert!(p.is_active());
        let (_, a) = p.on_input(tick(2000, false));
        assert!(is_stop(&a[0]));
    }

    #[test]
    fn toggle_mode_repeats_before_release_are_ignored() {
        let mut p = PttMachine::new(PttConfig {
            toggle_mode: true,
            ..Default::default()
        });
        p.on_input(down(0));
        assert!(p.on_input(down(33)).1.is_empty());
        assert!(p.is_active());
    }

    #[test]
    fn needs_watchdog_tracks_state() {
        let mut p = m();
        assert!(!p.needs_watchdog());
        p.on_input(down(0));
        assert!(p.needs_watchdog());
        p.on_input(up(1000));
        assert!(!p.needs_watchdog());
    }

    // ---- hands-free double-tap latch ----

    fn latched_machine() -> PttMachine {
        let mut p = m();
        p.on_input(down(0));
        p.on_input(up(80)); // tap 1: silent cancel
        let (v, a) = p.on_input(down(200)); // tap 2 press: latch
        assert_eq!(v, Swallow);
        assert_eq!(a, vec![PttAction::StartDictation { t: 200 }]);
        p
    }

    #[test]
    fn double_tap_latches_and_release_does_not_stop() {
        let mut p = latched_machine();
        assert!(p.is_latched());
        let (v, a) = p.on_input(up(260));
        assert_eq!(v, Swallow);
        assert!(a.is_empty());
        assert!(p.is_active() && p.is_latched());
    }

    #[test]
    fn latched_repeats_are_swallowed_and_next_press_stops() {
        let mut p = latched_machine();
        for i in 1..10 {
            let (v, a) = p.on_input(down(200 + i * 33));
            assert_eq!(v, Swallow);
            assert!(a.is_empty());
        }
        p.on_input(up(900));
        let (v, a) = p.on_input(down(4200));
        assert_eq!(v, Swallow);
        assert_eq!(
            a,
            vec![PttAction::StopAndTranscribe {
                t: 4200,
                held_ms: 4000,
                synthesized_release: false
            }]
        );
        assert!(!p.is_active() && !p.is_latched());
        // its repeats and release are swallowed and start nothing
        let (v, a) = p.on_input(down(4600));
        assert_eq!(v, Swallow);
        assert!(a.is_empty());
        let (v, a) = p.on_input(up(4700));
        assert_eq!(v, Swallow);
        assert!(a.is_empty());
        assert!(!p.needs_watchdog());
        assert!(!p.is_active());
    }

    #[test]
    fn stop_press_does_not_start_a_new_dictation_or_chain() {
        let mut p = latched_machine();
        p.on_input(up(260));
        p.on_input(down(3000)); // stop
        p.on_input(up(3050));
        // a quick follow-up press is a plain new first tap, not a latch
        let (_, a) = p.on_input(down(3100));
        assert_eq!(a, vec![PttAction::StartDictation { t: 3100 }]);
        assert!(!p.is_latched());
    }

    #[test]
    fn latched_ignores_other_keys_and_focus() {
        let mut p = latched_machine();
        let (v, a) = p.on_input(PttInput::OtherKeyDown { t: 210, vk: 0x41 });
        assert_eq!(v, PassThrough);
        assert!(a.is_empty());
        p.on_input(up(260));
        assert!(p
            .on_input(PttInput::OtherKeyDown { t: 300, vk: 0x41 })
            .1
            .is_empty());
        assert!(p.on_input(PttInput::FocusChanged { t: 400 }).1.is_empty());
        assert!(p.is_latched());
    }

    #[test]
    fn latched_watchdog_never_stops() {
        let mut p = latched_machine();
        p.on_input(up(260));
        for i in 0..50 {
            assert!(p.on_input(tick(300 + i * 100, false)).1.is_empty());
        }
        assert!(p.is_latched());
        assert!(p.needs_watchdog()); // ticks still needed to enforce max_hold
    }

    #[test]
    fn latched_watchdog_with_key_still_held_never_stops() {
        let mut p = latched_machine();
        for i in 0..10 {
            assert!(p.on_input(tick(300 + i * 100, false)).1.is_empty());
        }
        assert!(p.is_latched());
    }

    #[test]
    fn latched_max_hold_ends_it() {
        let mut p = PttMachine::new(PttConfig {
            max_hold_ms: 10_000,
            ..Default::default()
        });
        p.on_input(down(0));
        p.on_input(up(80));
        p.on_input(down(200));
        p.on_input(up(260));
        let (_, a) = p.on_input(tick(10_200, false));
        assert_eq!(
            a,
            vec![PttAction::StopAndTranscribe {
                t: 10_200,
                held_ms: 10_000,
                synthesized_release: true
            }]
        );
        assert!(!p.is_active());
        assert!(!p.needs_watchdog()); // key is up: nothing to swallow
                                      // next press starts fresh
        assert_eq!(p.on_input(down(11_000)).1.len(), 1);
    }

    #[test]
    fn latched_session_interrupt_cancels() {
        let mut p = latched_machine();
        let (_, a) = p.on_input(PttInput::SessionInterrupted { t: 900 });
        assert!(matches!(
            a[0],
            PttAction::Cancel {
                reason: CancelReason::SessionInterrupted,
                silent: false,
                ..
            }
        ));
        assert!(!p.is_active());
    }

    #[test]
    fn second_tap_outside_window_does_not_latch() {
        let mut p = m();
        p.on_input(down(0));
        p.on_input(up(80));
        let (_, a) = p.on_input(down(301));
        assert_eq!(a, vec![PttAction::StartDictation { t: 301 }]);
        assert!(!p.is_latched());
        // exactly at the window edge latches
        let mut p = m();
        p.on_input(down(0));
        p.on_input(up(80));
        p.on_input(down(300));
        assert!(p.is_latched());
    }

    #[test]
    fn real_hold_then_press_does_not_latch() {
        let mut p = m();
        p.on_input(down(0));
        p.on_input(up(1000)); // a normal dictation
        p.on_input(down(1100));
        assert!(!p.is_latched());
    }

    #[test]
    fn latch_disabled_falls_back_to_double_tap_escape() {
        let mut p = PttMachine::new(PttConfig {
            escape: CapsEscape::DoubleTap,
            double_tap_latch: false,
            ..Default::default()
        });
        p.on_input(down(0));
        p.on_input(up(80));
        p.on_input(down(200));
        assert!(!p.is_latched());
        let (_, a) = p.on_input(up(270));
        assert_eq!(a[1], PttAction::ToggleRealCapsLock);
    }

    #[test]
    fn latch_takes_precedence_over_double_tap_escape() {
        let mut p = PttMachine::new(PttConfig {
            escape: CapsEscape::Both,
            ..Default::default()
        });
        p.on_input(down(0));
        p.on_input(up(80));
        p.on_input(down(200));
        assert!(p.is_latched());
        let (_, a) = p.on_input(up(270));
        assert!(a.is_empty()); // no ToggleRealCapsLock
    }

    #[test]
    fn shift_caps_as_second_press_escapes_instead_of_latching() {
        // Shift+Caps as the second press escapes instead of latching.
        let mut p = m();
        p.on_input(down(0));
        p.on_input(up(80));
        let (v, a) = p.on_input(PttInput::KeyDown {
            t: 200,
            mods: SHIFT,
            injected: false,
        });
        assert_eq!(v, PassThrough);
        assert!(a.is_empty());
        assert!(!p.is_latched());
    }

    #[test]
    fn triple_tap_latches_then_stops_without_chaining() {
        let mut p = m();
        p.on_input(down(0));
        p.on_input(up(60));
        assert_eq!(p.on_input(down(150)).1.len(), 1); // latch
        p.on_input(up(200));
        let (_, a) = p.on_input(down(300)); // third press stops
        assert!(is_stop(&a[0]));
        p.on_input(up(350));
        assert!(!p.is_active());
        // fourth press is a fresh first tap
        let (_, a) = p.on_input(down(2000));
        assert_eq!(a.len(), 1);
        assert!(!p.is_latched());
    }

    #[test]
    fn toggle_mode_never_latches() {
        let mut p = PttMachine::new(PttConfig {
            toggle_mode: true,
            ..Default::default()
        });
        p.on_input(down(0));
        p.on_input(up(50));
        p.on_input(down(100)); // stops the toggle session (ShortTap silent cancel)
        assert!(!p.is_latched());
    }

    #[test]
    fn chord_cancel_does_not_arm_latch() {
        let mut p = m();
        p.on_input(down(0));
        p.on_input(PttInput::OtherKeyDown { t: 50, vk: 0x41 });
        p.on_input(up(80));
        p.on_input(down(200));
        assert!(!p.is_latched());
    }
}
