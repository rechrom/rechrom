use platform::memory::MemoryInfo;
use std::fs;

fn bytes(text: &str, key: &str) -> Option<u64> {
    let mut fields = text
        .lines()
        .find_map(|line| line.strip_prefix(key))?
        .split_ascii_whitespace();
    let kib = fields.next()?.parse::<u64>().ok()?;
    if fields.next()? != "kB" || fields.next().is_some() {
        return None;
    }
    kib.checked_mul(1024)
}

// Linux Documentation/accounting/psi.rst. The kernel reports a percentage
// of stalled time, not a categorical low-memory notification.
fn stall(text: &str) -> Option<f64> {
    let some = text.lines().find_map(|line| line.strip_prefix("some "))?;
    let avg = some
        .split_ascii_whitespace()
        .find_map(|field| field.strip_prefix("avg10="))?;
    avg.parse()
        .ok()
        .filter(|value| (0.0..=100.0).contains(value))
}

pub(crate) fn sample() -> MemoryInfo {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let system = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let pressure = fs::read_to_string("/proc/pressure/memory").unwrap_or_default();
    MemoryInfo {
        resident_bytes: bytes(&status, "VmRSS:"),
        physical_bytes: bytes(&system, "MemTotal:"),
        available_bytes: bytes(&system, "MemAvailable:"),
        stall_percent_10s: stall(&pressure),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_unknown_and_distinguishes_available_from_free() {
        let text = "MemFree: 2048 kB\nMemAvailable:\t4096 kB\n";
        assert_eq!(bytes(text, "MemAvailable:"), Some(4 << 20));
        assert_eq!(bytes(text, "MemTotal:"), None);
        assert_eq!(bytes("VmRSS: 0 kB", "VmRSS:"), Some(0));
        assert_eq!(bytes("VmRSS: 42 MB", "VmRSS:"), None);
        assert_eq!(bytes("VmRSS: 18446744073709551615 kB", "VmRSS:"), None);
        assert_eq!(
            stall("full avg10=0.00\nsome avg60=0.1 avg10=3.25 total=8"),
            Some(3.25)
        );
        assert_eq!(stall("some avg10=NaN"), None);
        assert_eq!(stall(""), None);
    }
}
