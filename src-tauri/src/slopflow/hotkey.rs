//! Hold-Caps-Lock push-to-talk wiring (P1-A, docs/DECISIONS.md D-08).
//!
//! `slopflow-win::keyboard::KeyboardHook` is the single owner of Caps Lock: it feeds every
//! edge into `slopflow_core::ptt::PttMachine` and swallows the key, so Windows never toggles
//! Caps Lock or its LED. The machine's actions are executed on a separate thread (the hook
//! callback must return within the OS hook timeout):
//! * `StartDictation` / `StopAndTranscribe` → Handy's `TranscriptionCoordinator` as a
//!   push-to-talk press/release of the `transcribe` binding, so recording, transcription and
//!   paste go through Handy's normal (crash-isolated) pipeline.
//! * `Cancel` → `utils::cancel_current_operation`.
//! * `ToggleRealCapsLock` → a tagged real Caps Lock toggle (double-tap escape).
//!
//! A watchdog ticks while a hold is active; its "still held?" probe is the hook's auto-repeat
//! tracker, because a swallowed key is invisible to `GetAsyncKeyState`. A WTS session watcher
//! cancels on lock / user switch. Failure to install anything is logged and leaves Handy's own
//! shortcuts working (fail safe).

use crate::settings::ShortcutActivation;
use crate::transcription_coordinator::TranscriptionCoordinator;
use slopflow_core::contracts::{HookVerdict, PttAction, PttConfig, PttInput};
use slopflow_core::ptt::PttMachine;
use slopflow_win::keyboard::{inject_caps_toggle, KeyboardHook, SessionWatcher, Watchdog};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, Weak};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// Binding id and label Handy's coordinator sees for Caps Lock dictation.
const BINDING: &str = "transcribe";
const HOTKEY_LABEL: &str = "Caps Lock";

/// Keeps the hook, watchdog and session watcher alive; dropping it uninstalls them.
pub struct PttRuntime {
    _hook: KeyboardHook,
    _session: Option<SessionWatcher>,
    shared: Arc<Shared>,
}

impl PttRuntime {
    /// Whether the hook is installed (for diagnostics).
    pub fn is_active(&self) -> bool {
        self.shared.watchdog.get().is_some()
    }
}

struct Shared {
    machine: Mutex<PttMachine>,
    actions: mpsc::Sender<PttAction>,
    watchdog: OnceLock<Watchdog>,
    app: AppHandle,
    /// Last hands-free (double-tap latch) state sent to the overlay.
    latched: AtomicBool,
}

impl Shared {
    /// Feed one input to the machine, queue its actions, keep the watchdog armed only while
    /// the machine needs it, and return what the hook must do with the event.
    fn feed(&self, input: PttInput) -> HookVerdict {
        let (verdict, actions, needs_watchdog, latched) = {
            let mut machine = self
                .machine
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let (verdict, actions) = machine.on_input(input);
            (
                verdict,
                actions,
                machine.needs_watchdog(),
                machine.is_latched(),
            )
        };
        if self.latched.swap(latched, Ordering::AcqRel) != latched {
            log::info!(
                "SlopFlow PTT: hands-free {}",
                if latched { "on" } else { "off" }
            );
            let _ = self.app.emit("slopflow://hands-free", latched);
        }
        if let Some(watchdog) = self.watchdog.get() {
            if needs_watchdog {
                watchdog.arm();
            } else {
                watchdog.disarm();
            }
        }
        for action in actions {
            let _ = self.actions.send(action);
        }
        verdict
    }
}

/// Install Caps Lock push-to-talk. Called once from the (non-headless) app setup.
pub fn start(app: &AppHandle, cfg: PttConfig) -> Option<PttRuntime> {
    let (tx, rx) = mpsc::channel::<PttAction>();
    let shared = Arc::new(Shared {
        machine: Mutex::new(PttMachine::new(cfg)),
        actions: tx,
        watchdog: OnceLock::new(),
        app: app.clone(),
        latched: AtomicBool::new(false),
    });

    let executor_app = app.clone();
    if let Err(e) = std::thread::Builder::new()
        .name("slopflow-ptt-actions".into())
        .spawn(move || {
            for action in rx {
                execute(&executor_app, action);
            }
        })
    {
        log::error!("SlopFlow PTT: could not start the action thread: {e}");
        return None;
    }

    let weak: Weak<Shared> = Arc::downgrade(&shared);
    let watchdog = Watchdog::new(
        Box::new(KeyboardHook::physically_down),
        Box::new(move |input| {
            if let Some(shared) = weak.upgrade() {
                shared.feed(input);
            }
        }),
    );

    let hook_shared = Arc::clone(&shared);
    let hook = match KeyboardHook::install(cfg, Box::new(move |input| hook_shared.feed(input))) {
        Ok(hook) => hook,
        Err(e) => {
            log::error!(
                "SlopFlow PTT: Caps Lock hook not installed ({e}); Handy shortcuts still work"
            );
            return None;
        }
    };
    let _ = shared.watchdog.set(watchdog);

    let session_weak = Arc::downgrade(&shared);
    let session = match SessionWatcher::start(Box::new(move |input| {
        if let Some(shared) = session_weak.upgrade() {
            shared.feed(input);
        }
    })) {
        Ok(watcher) => Some(watcher),
        Err(e) => {
            log::warn!("SlopFlow PTT: session watcher unavailable ({e}); lock won't cancel a hold");
            None
        }
    };

    log::info!(
        "SlopFlow PTT: Caps Lock hook installed (vk=0x{:02X}, min hold {} ms, escape {:?})",
        cfg.vk,
        cfg.min_hold_ms,
        cfg.escape
    );
    Some(PttRuntime {
        _hook: hook,
        _session: session,
        shared,
    })
}

fn execute(app: &AppHandle, action: PttAction) {
    match action {
        PttAction::StartDictation { .. } => send_to_coordinator(app, true),
        PttAction::StopAndTranscribe {
            held_ms,
            synthesized_release,
            ..
        } => {
            if synthesized_release {
                log::warn!("SlopFlow PTT: key-up lost after {held_ms} ms; release synthesized");
            }
            send_to_coordinator(app, false);
        }
        PttAction::Cancel { reason, silent, .. } => {
            log::debug!("SlopFlow PTT: cancel ({reason:?}, silent={silent})");
            crate::utils::cancel_current_operation(app);
        }
        PttAction::ToggleRealCapsLock => {
            if !inject_caps_toggle() {
                log::warn!("SlopFlow PTT: injecting a real Caps Lock toggle failed");
            }
        }
    }
}

fn send_to_coordinator(app: &AppHandle, pressed: bool) {
    match app.try_state::<TranscriptionCoordinator>() {
        Some(coordinator) => coordinator.send_input(
            BINDING,
            HOTKEY_LABEL,
            pressed,
            ShortcutActivation::PushToTalk,
            Duration::ZERO,
        ),
        None => log::warn!("SlopFlow PTT: transcription coordinator not ready"),
    }
}
