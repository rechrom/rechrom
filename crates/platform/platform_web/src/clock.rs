//! Keep the Preview 1 ABI inside Wasm. Only scalar milliseconds cross the
//! host boundary, including for std::time and native users of clock_gettime.

#[link(wasm_import_module = "rechrom")]
extern "C" {
    fn now_ms() -> f64;
    fn realtime_ms() -> f64;
}

const REALTIME: u32 = 0;
const MONOTONIC: u32 = 1;
const NOTSUP: u16 = 58;

// Use the same host time origin as CLOCK_MONOTONIC when anchoring DOM times.
pub(super) fn now_seconds() -> f64 {
    unsafe { now_ms() / 1000.0 }
}

// wasm-ld --wrap=__wasi_clock_time_get. The caller supplies eight writable
// bytes for the timestamp. Keep Date.now()'s integer milliseconds exact.
#[export_name = "__wrap___wasi_clock_time_get"]
unsafe extern "C" fn clock_time_get(id: u32, _precision: u64, result: *mut u64) -> u16 {
    let ns = match id {
        REALTIME => (unsafe { realtime_ms() } as u64) * 1_000_000,
        MONOTONIC => (unsafe { now_ms() } * 1_000_000.0) as u64,
        _ => return NOTSUP,
    };
    unsafe { result.write_unaligned(ns) };
    0
}
