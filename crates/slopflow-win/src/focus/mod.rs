//! Foreground window inspection (work package P1-D): `ForegroundInfo` with fullscreen,
//! elevation and password-focus flags, plus a [`ForegroundProbe`] implementation.

use crate::uia;
use slopflow_core::contracts::{ForegroundInfo, ForegroundProbe};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HANDLE, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetGUIThreadInfo, GetShellWindow,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsZoomed, GUITHREADINFO,
};

/// File name (no directory) of a full image path.
pub fn exe_name_from_path(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

/// Does `window` cover the whole of `monitor`? (Borderless-fullscreen games, video, slides.)
pub fn covers_monitor(window: &RECT, monitor: &RECT) -> bool {
    window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

/// Shell/desktop window classes that always "cover" the monitor but are not fullscreen apps.
pub fn is_shell_class(class: &str) -> bool {
    matches!(class, "Progman" | "WorkerW" | "Shell_TrayWnd")
}

fn hwnd_u64(h: HWND) -> u64 {
    h.0 as usize as u64
}

fn window_text(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: buffer is valid for its length.
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: buffer is valid for its length.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn is_fullscreen(hwnd: HWND) -> bool {
    // SAFETY: plain window queries; out-structs are valid and correctly sized.
    unsafe {
        // A maximized window covers the monitor when the taskbar auto-hides; it is not a
        // fullscreen app.
        if hwnd == GetDesktopWindow()
            || hwnd == GetShellWindow()
            || is_shell_class(&class_name(hwnd))
            || IsZoomed(hwnd).as_bool()
        {
            return false;
        }
        let mut wr = RECT::default();
        if GetWindowRect(hwnd, &mut wr).is_err() {
            return false;
        }
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }
        covers_monitor(&wr, &mi.rcMonitor)
    }
}

fn token_is_elevated(process: HANDLE) -> Option<bool> {
    // SAFETY: handles are valid for the call; out-buffers are correctly sized.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret = 0u32;
        let r = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret,
        );
        let _ = CloseHandle(token);
        r.ok()?;
        Some(elev.TokenIsElevated != 0)
    }
}

/// Is SlopFlow itself running elevated? (Unknown means assume not.)
pub fn self_is_elevated() -> bool {
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing.
    token_is_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false)
}

/// (exe name, is_elevated) for a pid. Access denied while opening the process or its token
/// means the target is more privileged than us, so it counts as elevated.
fn process_details(pid: u32) -> (String, bool) {
    // SAFETY: standard process query sequence; handle closed on every path.
    unsafe {
        let h = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => h,
            Err(e) => {
                let denied = e.code() == ERROR_ACCESS_DENIED.to_hresult();
                return (String::new(), denied);
            }
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let name =
            if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok()
            {
                exe_name_from_path(&String::from_utf16_lossy(&buf[..len as usize]))
            } else {
                String::new()
            };
        // Token not readable although the process opened: be conservative.
        let elevated = token_is_elevated(h).unwrap_or(true);
        let _ = CloseHandle(h);
        (name, elevated)
    }
}

/// Snapshot of the current foreground window, or `None` if there is none (lock screen,
/// desktop transition).
pub fn foreground_info() -> Option<ForegroundInfo> {
    let mut info = foreground_window_info()?;
    info.is_password_focus = uia::focused_is_password().unwrap_or(false);
    Some(info)
}

/// [`foreground_info`] without the UI Automation password-focus query (always `false`):
/// cheap enough to poll, e.g. for the gaming detector.
pub fn foreground_window_info() -> Option<ForegroundInfo> {
    // SAFETY: plain window queries with valid out-structs.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut gti = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let focus_hwnd = if tid != 0 && GetGUIThreadInfo(tid, &mut gti).is_ok() {
            hwnd_u64(gti.hwndFocus)
        } else {
            0
        };
        let (process_name, is_elevated) = process_details(pid);
        Some(ForegroundInfo {
            hwnd: hwnd_u64(hwnd),
            focus_hwnd,
            process_name,
            process_id: pid,
            window_title: window_text(hwnd),
            is_fullscreen: is_fullscreen(hwnd),
            is_password_focus: false,
            is_elevated,
        })
    }
}

/// [`ForegroundProbe`] backed by [`foreground_info`].
#[derive(Debug, Default, Clone, Copy)]
pub struct WinForegroundProbe;

impl ForegroundProbe for WinForegroundProbe {
    fn foreground(&self) -> Option<ForegroundInfo> {
        foreground_info()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(l: i32, t: i32, rt: i32, b: i32) -> RECT {
        RECT {
            left: l,
            top: t,
            right: rt,
            bottom: b,
        }
    }

    #[test]
    fn exe_names() {
        assert_eq!(exe_name_from_path(r"C:\Windows\notepad.exe"), "notepad.exe");
        assert_eq!(exe_name_from_path("a/b/c.exe"), "c.exe");
        assert_eq!(exe_name_from_path("x.exe"), "x.exe");
    }

    #[test]
    fn monitor_coverage() {
        let mon = r(0, 0, 1920, 1080);
        assert!(covers_monitor(&r(0, 0, 1920, 1080), &mon));
        assert!(covers_monitor(&r(-8, -8, 1928, 1088), &mon));
        assert!(!covers_monitor(&r(0, 0, 1920, 1040), &mon)); // taskbar visible
        assert!(!covers_monitor(&r(100, 100, 800, 600), &mon));
    }

    #[test]
    fn shell_classes() {
        assert!(is_shell_class("Progman"));
        assert!(is_shell_class("WorkerW"));
        assert!(!is_shell_class("Notepad"));
    }

    #[test]
    fn read_only_queries_do_not_panic() {
        let _ = foreground_info();
        let _ = foreground_window_info();
        let _ = self_is_elevated();
        let _ = WinForegroundProbe.foreground();
    }
}
