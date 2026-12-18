//! Clipboard snapshot / transient set / conditional restore (work package P1-D).
//!
//! `set_text_transient` also publishes the registered formats that keep the text out of
//! Win+V history, cloud clipboard and clipboard monitors. `restore` only acts if the
//! clipboard sequence number is still the one our own write produced, so something the user
//! copied in the meantime is never clobbered.
//!
//! WHAT A SNAPSHOT LOSES: only formats backed by global memory are saved (text, rich text,
//! HTML, CF_DIB/DIBV5, file lists (CF_HDROP), registered byte formats). GDI-handle formats
//! (CF_BITMAP, CF_PALETTE, CF_METAFILEPICT, CF_ENHMETAFILE, private and `CF_GDIOBJ` ranges)
//! are skipped (CF_BITMAP is normally re-synthesised from CF_DIB), as are delayed-rendered
//! formats that fail to render, and anything beyond [`MAX_SNAPSHOT_BYTES`] in total. Skipped
//! formats are listed in `Snapshot::skipped`. OLE `IDataObject` content that exists only as
//! live objects is not preserved.

use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WS_POPUP,
};

pub const CF_UNICODETEXT: u32 = 13;
const CF_BITMAP: u32 = 2;
const CF_METAFILEPICT: u32 = 3;
const CF_PALETTE: u32 = 9;
const CF_ENHMETAFILE: u32 = 14;
const CF_DSPENHMETAFILE: u32 = 0x008E;

/// Total snapshot size cap (bytes).
pub const MAX_SNAPSHOT_BYTES: usize = 32 * 1024 * 1024;

pub const FMT_EXCLUDE_MONITOR: &str = "ExcludeClipboardContentFromMonitorProcessing";
pub const FMT_CAN_INCLUDE_HISTORY: &str = "CanIncludeInClipboardHistory";
pub const FMT_CAN_UPLOAD_CLOUD: &str = "CanUploadToCloudClipboard";

/// The registered formats (name, DWORD payload) that mark a clipboard write as transient.
pub fn exclusion_formats() -> [(&'static str, u32); 3] {
    [
        (FMT_EXCLUDE_MONITOR, 0),
        (FMT_CAN_INCLUDE_HISTORY, 0),
        (FMT_CAN_UPLOAD_CLOUD, 0),
    ]
}

/// UTF-16 payload for CF_UNICODETEXT, NUL-terminated, as little-endian bytes.
pub fn unicode_text_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(|u| u.to_le_bytes())
        .collect()
}

/// Can this format be copied as a plain memory block?
pub fn is_memory_format(fmt: u32) -> bool {
    !matches!(
        fmt,
        CF_BITMAP | CF_METAFILEPICT | CF_PALETTE | CF_ENHMETAFILE | CF_DSPENHMETAFILE
    ) && !(0x0200..=0x02FF).contains(&fmt) // CF_PRIVATEFIRST..LAST: app-defined handles
        && !(0x0300..=0x03FF).contains(&fmt) // CF_GDIOBJFIRST..LAST
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// (format id, bytes) in original enumeration order.
    pub entries: Vec<(u32, Vec<u8>)>,
    /// Formats present but not captured (see module docs).
    pub skipped: Vec<u32>,
}

impl Snapshot {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ClipboardError {
    #[error("clipboard is busy (held by another process)")]
    Busy,
    #[error("windows error: {0}")]
    Windows(String),
}

impl From<windows::core::Error> for ClipboardError {
    fn from(e: windows::core::Error) -> Self {
        ClipboardError::Windows(e.to_string())
    }
}

/// An open clipboard. A message-only window owns it for the duration, so `EmptyClipboard` +
/// `SetClipboardData` work (a NULL owner makes `SetClipboardData` fail). `open` retries
/// briefly because another process may hold the clipboard for a few ms.
struct OpenClip {
    owner: HWND,
}

impl OpenClip {
    fn open() -> Result<Self, ClipboardError> {
        // SAFETY: creates a tiny message-only window of the predefined STATIC class.
        let owner = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                windows::core::w!("STATIC"),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }?;
        for attempt in 0..20 {
            // SAFETY: `owner` is a live window handle.
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Ok(OpenClip { owner });
            }
            std::thread::sleep(Duration::from_millis(if attempt < 5 { 5 } else { 15 }));
        }
        // SAFETY: we created `owner` above.
        let _ = unsafe { DestroyWindow(owner) };
        Err(ClipboardError::Busy)
    }
}

impl Drop for OpenClip {
    fn drop(&mut self) {
        // SAFETY: the clipboard was opened by `open`, and `owner` is our window.
        unsafe {
            let _ = CloseClipboard();
            let _ = DestroyWindow(self.owner);
        }
    }
}

fn set_bytes(format: u32, data: &[u8]) -> Result<(), ClipboardError> {
    // SAFETY: allocate a movable block, copy into it while locked, hand ownership to the
    // clipboard on success, free it on failure.
    unsafe {
        let h: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1))?;
        let p = GlobalLock(h);
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return Err(ClipboardError::Windows("GlobalLock failed".into()));
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u8, data.len());
        let _ = GlobalUnlock(h);
        match SetClipboardData(format, Some(HANDLE(h.0))) {
            Ok(_) => Ok(()),
            Err(e) => {
                let _ = GlobalFree(Some(h));
                Err(e.into())
            }
        }
    }
}

fn read_bytes(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the handle returned by GetClipboardData is owned by the clipboard; we only
    // lock, copy and unlock it while the clipboard is open.
    unsafe {
        let h = GetClipboardData(format).ok()?;
        let hg = HGLOBAL(h.0);
        let size = GlobalSize(hg);
        if size == 0 {
            return Some(Vec::new());
        }
        let p = GlobalLock(hg);
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p as *const u8, size).to_vec();
        let _ = GlobalUnlock(hg);
        Some(v)
    }
}

fn register(name: &str) -> u32 {
    let w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `w` is NUL-terminated and outlives the call.
    unsafe { RegisterClipboardFormatW(PCWSTR(w.as_ptr())) }
}

/// Capture the current clipboard (see the module docs for what is lost).
pub fn snapshot() -> Result<Snapshot, ClipboardError> {
    let _clip = OpenClip::open()?;
    let mut snap = Snapshot::default();
    let mut total = 0usize;
    let mut fmt = 0u32;
    loop {
        // SAFETY: clipboard is open.
        fmt = unsafe { EnumClipboardFormats(fmt) };
        if fmt == 0 {
            break;
        }
        if !is_memory_format(fmt) {
            snap.skipped.push(fmt);
            continue;
        }
        match read_bytes(fmt) {
            Some(b) if total + b.len() <= MAX_SNAPSHOT_BYTES => {
                total += b.len();
                snap.entries.push((fmt, b));
            }
            _ => snap.skipped.push(fmt),
        }
    }
    Ok(snap)
}

/// Replace the clipboard with `text` (CF_UNICODETEXT). With `exclude_from_history` the three
/// exclusion formats are also set. Returns the clipboard sequence number after our write.
pub fn set_text_transient(text: &str, exclude_from_history: bool) -> Result<u32, ClipboardError> {
    {
        let _clip = OpenClip::open()?;
        // SAFETY: clipboard is open and owned by our window.
        unsafe { EmptyClipboard() }?;
        set_bytes(CF_UNICODETEXT, &unicode_text_bytes(text))?;
        if exclude_from_history {
            for (name, value) in exclusion_formats() {
                set_bytes(register(name), &value.to_le_bytes())?;
            }
        }
    }
    // SAFETY: plain query.
    Ok(unsafe { GetClipboardSequenceNumber() })
}

/// Restore `snap` only if the clipboard sequence number still equals `our_seq`.
/// Returns `Ok(true)` if restored, `Ok(false)` if the user (or another app) changed the
/// clipboard meanwhile and we deliberately left it alone.
pub fn restore(snap: &Snapshot, our_seq: u32) -> Result<bool, ClipboardError> {
    // SAFETY: plain query.
    if unsafe { GetClipboardSequenceNumber() } != our_seq {
        return Ok(false);
    }
    let _clip = OpenClip::open()?;
    // Re-check under the clipboard lock to close the race window.
    // SAFETY: plain query.
    if unsafe { GetClipboardSequenceNumber() } != our_seq {
        return Ok(false);
    }
    // SAFETY: clipboard is open and owned by our window.
    unsafe { EmptyClipboard() }?;
    for (fmt, bytes) in &snap.entries {
        set_bytes(*fmt, bytes)?;
    }
    Ok(true)
}

/// Current clipboard sequence number.
pub fn sequence_number() -> u32 {
    // SAFETY: plain query.
    unsafe { GetClipboardSequenceNumber() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusion_format_names_and_values() {
        let f = exclusion_formats();
        assert_eq!(f[0].0, "ExcludeClipboardContentFromMonitorProcessing");
        assert_eq!(f[1], ("CanIncludeInClipboardHistory", 0));
        assert_eq!(f[2], ("CanUploadToCloudClipboard", 0));
        assert_eq!(f[1].1.to_le_bytes(), [0, 0, 0, 0]);
    }

    #[test]
    fn unicode_bytes_are_nul_terminated_utf16le() {
        assert_eq!(unicode_text_bytes("a"), vec![b'a', 0, 0, 0]);
        assert_eq!(unicode_text_bytes(""), vec![0, 0]);
        assert_eq!(unicode_text_bytes("\u{1F600}").len(), 6);
    }

    #[test]
    fn memory_format_classification() {
        assert!(is_memory_format(CF_UNICODETEXT));
        assert!(is_memory_format(1)); // CF_TEXT
        assert!(is_memory_format(8)); // CF_DIB
        assert!(is_memory_format(15)); // CF_HDROP
        assert!(is_memory_format(0xC000)); // registered
        assert!(!is_memory_format(CF_BITMAP));
        assert!(!is_memory_format(CF_ENHMETAFILE));
        assert!(!is_memory_format(0x0305));
    }

    /// Clobbers the real clipboard. Run manually only.
    #[test]
    #[ignore = "modifies the user's real clipboard"]
    fn manual_roundtrip_restores_text() {
        let before = set_text_transient("original", false).unwrap();
        let snap = snapshot().unwrap();
        assert!(!snap.is_empty());
        let seq = set_text_transient("dictated", true).unwrap();
        assert_ne!(before, seq);
        assert!(restore(&snap, seq).unwrap());
        let again = snapshot().unwrap();
        let text = again.entries.iter().find(|(f, _)| *f == CF_UNICODETEXT);
        assert_eq!(text.unwrap().1, unicode_text_bytes("original"));
    }

    /// Clobbers the real clipboard. Run manually only.
    #[test]
    #[ignore = "modifies the user's real clipboard"]
    fn manual_restore_refuses_after_foreign_change() {
        let snap = snapshot().unwrap();
        let seq = set_text_transient("dictated", true).unwrap();
        set_text_transient("user copied this", false).unwrap();
        assert!(!restore(&snap, seq).unwrap());
    }
}
