//! Session lock / disconnect watcher: hidden message-only window + `WTSRegisterSessionNotification`.
//!
//! Limitation: the UAC secure desktop does not raise WTS session events. The watchdog covers
//! it (GetAsyncKeyState stops reporting the key while the secure desktop is active).

use super::monotonic_ms;
use slopflow_core::contracts::PttInput;
use std::cell::RefCell;
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    PostThreadMessageW, RegisterClassW, TranslateMessage, UnregisterClassW, CW_USEDEFAULT, HMENU,
    HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_QUIT, WNDCLASSW,
};

const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_CONSOLE_DISCONNECT: usize = 0x2;
const WTS_REMOTE_CONNECT: usize = 0x3;
const WTS_REMOTE_DISCONNECT: usize = 0x4;
const WTS_SESSION_LOCK: usize = 0x7;

/// Which `WM_WTSSESSION_CHANGE` events should abort a hold (lock, console/remote switch).
pub fn is_interrupting_session_event(wparam: usize) -> bool {
    matches!(
        wparam,
        WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT | WTS_REMOTE_CONNECT
    )
}

type SessionCb = Box<dyn Fn(PttInput) + Send>;

thread_local! {
    static CB: RefCell<Option<SessionCb>> = const { RefCell::new(None) };
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_WTSSESSION_CHANGE && is_interrupting_session_event(wparam.0) {
        CB.with(|c| {
            if let Some(cb) = c.borrow().as_ref() {
                cb(PttInput::SessionInterrupted { t: monotonic_ms() });
            }
        });
        return LRESULT(0);
    }
    // SAFETY: default handling of the unmodified message.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub struct SessionWatcher {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl SessionWatcher {
    /// `on_event` is invoked on the watcher thread with `PttInput::SessionInterrupted`.
    pub fn start(on_event: Box<dyn Fn(PttInput) + Send>) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<Result<u32, String>>();
        let thread = std::thread::Builder::new()
            .name("slopflow-session-watch".into())
            .spawn(move || {
                CB.with(|c| *c.borrow_mut() = Some(on_event));
                // SAFETY: standard window-class/window creation on this thread; every handle
                // created here is destroyed before the thread exits.
                unsafe {
                    let hinst = GetModuleHandleW(None).map(|h| h.into()).unwrap_or_default();
                    let class = w!("SlopFlowSessionWatcher");
                    let wc = WNDCLASSW {
                        lpfnWndProc: Some(wnd_proc),
                        hInstance: hinst,
                        lpszClassName: class,
                        ..Default::default()
                    };
                    RegisterClassW(&wc);
                    let hwnd = match CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        class,
                        w!("SlopFlowSessionWatcher"),
                        WINDOW_STYLE(0),
                        CW_USEDEFAULT,
                        CW_USEDEFAULT,
                        0,
                        0,
                        Some(HWND_MESSAGE),
                        None::<HMENU>,
                        Some(hinst),
                        None,
                    ) {
                        Ok(h) => h,
                        Err(e) => {
                            let _ = tx.send(Err(format!("CreateWindowExW failed: {e}")));
                            let _ = UnregisterClassW(class, Some(hinst));
                            return;
                        }
                    };
                    if let Err(e) = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) {
                        let _ = tx.send(Err(format!("WTSRegisterSessionNotification: {e}")));
                        let _ = DestroyWindow(hwnd);
                        let _ = UnregisterClassW(class, Some(hinst));
                        return;
                    }
                    let _ = tx.send(Ok(GetCurrentThreadId()));
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    let _ = WTSUnRegisterSessionNotification(hwnd);
                    let _ = DestroyWindow(hwnd);
                    let _ = UnregisterClassW(class, Some(hinst));
                }
            })
            .map_err(|e| e.to_string())?;
        match rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err("session watcher thread exited unexpectedly".into()),
        }
    }
}

impl Drop for SessionWatcher {
    fn drop(&mut self) {
        // SAFETY: posting WM_QUIT to our own watcher thread's queue.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupting_events() {
        assert!(is_interrupting_session_event(WTS_SESSION_LOCK));
        assert!(is_interrupting_session_event(WTS_REMOTE_DISCONNECT));
        assert!(is_interrupting_session_event(WTS_CONSOLE_DISCONNECT));
        assert!(!is_interrupting_session_event(0x8)); // unlock
        assert!(!is_interrupting_session_event(0x5)); // logon
    }

    /// The message-only window is invisible and registers no hooks; safe, but touches the
    /// session-notification service, so kept opt-in.
    #[test]
    #[ignore = "registers a WTS session notification window"]
    fn start_and_drop() {
        let w = SessionWatcher::start(Box::new(|_| {})).expect("start");
        drop(w);
    }
}
