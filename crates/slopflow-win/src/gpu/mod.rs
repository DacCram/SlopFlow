//! GPU memory probes (work package P1-C). NVML is loaded at run time (no link-time
//! dependency); DXGI (`IDXGIAdapter3::QueryVideoMemoryInfo`) is the fallback and additionally
//! supplies our own process budget/usage.

mod dxgi;
mod nvml;

use slopflow_core::{Millis, VramProbe, VramSnapshot, VramSource};

pub use dxgi::DxgiProbe;
pub use nvml::NvmlProbe;

const MIB: u64 = 1024 * 1024;

pub(crate) fn mb(bytes: u64) -> u32 {
    (bytes / MIB).min(u32::MAX as u64) as u32
}

/// Probe that never has data (no NVIDIA driver and no DXGI adapter).
pub struct NullProbe;

impl VramProbe for NullProbe {
    fn snapshot(&self, now: Millis) -> VramSnapshot {
        VramSnapshot {
            at: now,
            ..Default::default()
        }
    }
}

/// NVML for system-wide numbers, enriched with DXGI per-process budget/usage when available.
struct CombinedProbe {
    nvml: NvmlProbe,
    dxgi: Option<DxgiProbe>,
}

impl VramProbe for CombinedProbe {
    fn snapshot(&self, now: Millis) -> VramSnapshot {
        let mut s = self.nvml.snapshot(now);
        if s.source == VramSource::Nvml {
            if let Some(d) = &self.dxgi {
                let ds = d.snapshot(now);
                s.process_budget_mb = ds.process_budget_mb;
                s.process_usage_mb = ds.process_usage_mb;
            }
            return s;
        }
        // NVML call failed at run time: fall back to DXGI.
        self.dxgi.as_ref().map(|d| d.snapshot(now)).unwrap_or(s)
    }
}

/// Best available probe: NVML (+DXGI process info) -> DXGI -> null.
pub fn best_probe() -> Box<dyn VramProbe> {
    let dxgi = DxgiProbe::new();
    match NvmlProbe::new() {
        Some(nvml) => Box::new(CombinedProbe { nvml, dxgi }),
        None => match dxgi {
            Some(d) => Box::new(d),
            None => Box::new(NullProbe),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_probe_does_not_panic() {
        let p = best_probe();
        let s = p.snapshot(42);
        assert_eq!(s.at, 42);
        if let (Some(t), Some(f)) = (s.total_mb, s.free_mb) {
            assert!(f <= t, "free {f} > total {t}");
        }
    }

    #[test]
    fn null_probe_is_empty() {
        let s = NullProbe.snapshot(7);
        assert_eq!(s.total_mb, None);
        assert_eq!(s.source, VramSource::Unknown);
    }

    #[test]
    fn dxgi_probe_reports_total_if_adapter_exists() {
        if let Some(d) = DxgiProbe::new() {
            let s = d.snapshot(1);
            assert_eq!(s.source, VramSource::Dxgi);
            assert!(s.total_mb.is_some());
        }
    }

    /// Hardware-specific: the dev machine's RTX 4060 8 GB reports ~8188 MiB total.
    #[test]
    #[ignore = "requires the RTX 4060 dev machine"]
    fn rtx_4060_total_is_about_8188_mib() {
        let s = best_probe().snapshot(0);
        let t = s.total_mb.expect("total");
        assert!((8100..=8300).contains(&t), "total {t}");
        assert_eq!(s.source, VramSource::Nvml);
    }
}
