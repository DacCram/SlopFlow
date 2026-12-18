//! Run-time loaded NVML (`nvml.dll`). No link-time dependency: if the NVIDIA driver library is
//! absent, [`NvmlProbe::new`] returns `None`.

use super::mb;
use slopflow_core::{Millis, VramProbe, VramSnapshot, VramSource};
use std::ffi::c_void;
use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type InitFn = unsafe extern "C" fn() -> i32;
type ShutdownFn = unsafe extern "C" fn() -> i32;
type HandleFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type MemFn = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;

pub struct NvmlProbe {
    module: HMODULE,
    shutdown: ShutdownFn,
    memory: MemFn,
    device: *mut c_void,
}

// The raw device handle is an opaque NVML token; NVML is thread-safe for queries.
unsafe impl Send for NvmlProbe {}
unsafe impl Sync for NvmlProbe {}

impl NvmlProbe {
    /// Load NVML and bind device 0. `None` if the library, symbols or device are unavailable.
    pub fn new() -> Option<Self> {
        unsafe {
            let module = LoadLibraryW(w!("nvml.dll")).ok().or_else(|| {
                let path: Vec<u16> = "C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll\0"
                    .encode_utf16()
                    .collect();
                LoadLibraryW(PCWSTR(path.as_ptr())).ok()
            })?;
            let result = (|| {
                let init = GetProcAddress(module, s!("nvmlInit_v2"))?;
                let shutdown = GetProcAddress(module, s!("nvmlShutdown"))?;
                let handle = GetProcAddress(module, s!("nvmlDeviceGetHandleByIndex_v2"))?;
                let memory = GetProcAddress(module, s!("nvmlDeviceGetMemoryInfo"))?;
                let init: InitFn = std::mem::transmute(init);
                let shutdown: ShutdownFn = std::mem::transmute(shutdown);
                let handle: HandleFn = std::mem::transmute(handle);
                let memory: MemFn = std::mem::transmute(memory);
                if init() != 0 {
                    return None;
                }
                let mut dev: *mut c_void = std::ptr::null_mut();
                if handle(0, &mut dev) != 0 || dev.is_null() {
                    shutdown();
                    return None;
                }
                Some((shutdown, memory, dev))
            })();
            match result {
                Some((shutdown, memory, device)) => Some(NvmlProbe {
                    module,
                    shutdown,
                    memory,
                    device,
                }),
                None => {
                    let _ = FreeLibrary(module);
                    None
                }
            }
        }
    }
}

impl VramProbe for NvmlProbe {
    fn snapshot(&self, now: Millis) -> VramSnapshot {
        let mut m = NvmlMemory::default();
        let rc = unsafe { (self.memory)(self.device, &mut m) };
        if rc != 0 {
            return VramSnapshot {
                at: now,
                ..Default::default()
            };
        }
        VramSnapshot {
            total_mb: Some(mb(m.total)),
            used_mb: Some(mb(m.used)),
            free_mb: Some(mb(m.free)),
            process_budget_mb: None,
            process_usage_mb: None,
            source: VramSource::Nvml,
            at: now,
        }
    }
}

impl Drop for NvmlProbe {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
            let _ = FreeLibrary(self.module);
        }
    }
}
