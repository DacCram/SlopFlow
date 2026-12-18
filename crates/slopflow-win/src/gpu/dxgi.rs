//! DXGI fallback: `IDXGIAdapter3::QueryVideoMemoryInfo` on the first discrete adapter.
//!
//! DXGI only reports OUR process' local-memory `Budget` (what the OS lets us use right now,
//! already net of other apps) and `CurrentUsage`. System-wide used/free are therefore
//! approximated as `free = budget - usage`; `used_mb` stays `None`.

use super::mb;
use slopflow_core::{Millis, VramProbe, VramSnapshot, VramSource};
use windows::core::Interface;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
};

pub struct DxgiProbe {
    _priv: (),
}

/// (dedicated bytes, budget bytes, usage bytes) of the discrete adapter with most VRAM.
fn query() -> Option<(u64, u64, u64)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut best: Option<(u64, IDXGIAdapter3)> = None;
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let dedicated = desc.DedicatedVideoMemory as u64;
            if dedicated == 0 {
                continue;
            }
            if let Ok(a3) = adapter.cast::<IDXGIAdapter3>() {
                if best.as_ref().map(|(d, _)| dedicated > *d).unwrap_or(true) {
                    best = Some((dedicated, a3));
                }
            }
        }
        let (dedicated, a3) = best?;
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        a3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
            .ok()?;
        Some((dedicated, info.Budget, info.CurrentUsage))
    }
}

impl DxgiProbe {
    /// `None` if there is no usable (non-software, adapter3-capable) adapter.
    pub fn new() -> Option<Self> {
        query().map(|_| DxgiProbe { _priv: () })
    }
}

impl VramProbe for DxgiProbe {
    fn snapshot(&self, now: Millis) -> VramSnapshot {
        match query() {
            Some((total, budget, usage)) => VramSnapshot {
                total_mb: Some(mb(total)),
                used_mb: None,
                free_mb: Some(mb(budget.saturating_sub(usage))),
                process_budget_mb: Some(mb(budget)),
                process_usage_mb: Some(mb(usage)),
                source: VramSource::Dxgi,
                at: now,
            },
            None => VramSnapshot {
                at: now,
                ..Default::default()
            },
        }
    }
}
