//! Host measurements, sampled on demand outside allocation hooks.
use serde::Serialize;
use std::sync::Arc;

pub type MemoryProvider = Arc<dyn Fn() -> MemoryInfo + Send + Sync>;

pub use memory_allocator::MemoryPressure;

/// Independent views of memory, never additive. None means unavailable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInfo {
    /// Resident set of the entire process, including non-Rust allocations.
    pub resident_bytes: Option<u64>,
    /// System RAM. Neither field is a process allocation budget.
    pub physical_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
    #[serde(serialize_with = "serialize_pressure")]
    pub pressure: Option<MemoryPressure>,
    /// Linux PSI "some", average percentage of time over the last 10s.
    pub stall_percent_10s: Option<f64>,
    /// Current and maximum addressable length of one shared WASM memory.
    pub linear_bytes: Option<u64>,
    pub limit_bytes: Option<u64>,
}

fn serialize_pressure<S: serde::Serializer>(
    value: &Option<MemoryPressure>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    #[serde(rename = "MemoryPressure", rename_all = "lowercase")]
    enum Pressure {
        Normal,
        Warning,
        Critical,
    }
    value
        .map(|pressure| match pressure {
            MemoryPressure::Normal => Pressure::Normal,
            MemoryPressure::Warning => Pressure::Warning,
            MemoryPressure::Critical => Pressure::Critical,
        })
        .serialize(serializer)
}
