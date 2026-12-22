//! Native sampling CPU profiler behind the DevTools `Profiler.startSampling` /
//! `Profiler.stopSampling` extension (crates/browser/devtools).
//!
//! Span traces name the lifecycle step that is slow (for example one long
//! `PendingJob`), not the Rust functions inside it. This profiler samples the
//! native call stacks of the selected threads at a fixed interval, in the
//! manner of Chromium's base/profiler StackSamplingProfiler: a dedicated
//! sampler thread suspends each target, copies its stack, resumes it, and
//! unwinds the copy (base/profiler/stack_sampler_impl.cc,
//! base/profiler/native_unwinder_win.cc). Symbolization happens once, when
//! sampling stops.
//!
//! The capture is platform code of the embedding: Windows x86-64 is
//! implemented (`windows`); other platforms report that sampling is
//! unsupported.

use devtools::SamplingOptions;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod windows;

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
use windows::{start as start_sampler, Symbolizer};

/// Entries in each `top_self` / `top_total` list.
const TOP_ENTRIES: usize = 60;
/// Lines in each thread's collapsed-stack text.
const FOLDED_LINES: usize = 2000;

/// Samples of one thread. Each sample is a leaf-first run of program
/// counters in `frames`; return addresses are already moved back into their
/// call instruction so they symbolize to the calling function.
#[cfg_attr(
    not(all(target_os = "windows", target_arch = "x86_64")),
    allow(dead_code)
)]
pub(crate) struct ThreadSamples {
    pub(crate) name: String,
    pub(crate) tid: u64,
    /// Samples with a recorded stack.
    pub(crate) samples: u64,
    /// Ticks skipped because the thread used no CPU since its last sample.
    pub(crate) idle_samples: u64,
    /// Ticks whose stack could not be captured.
    pub(crate) failed_samples: u64,
    pub(crate) frames: Vec<u64>,
    /// End index in `frames` of each sample.
    pub(crate) stack_ends: Vec<usize>,
}

#[cfg_attr(
    not(all(target_os = "windows", target_arch = "x86_64")),
    allow(dead_code)
)]
pub(crate) struct Capture {
    pub(crate) threads: Vec<ThreadSamples>,
    /// Sampling rounds run.
    pub(crate) ticks: u64,
    /// The frame budget filled up and later samples were dropped.
    pub(crate) truncated: bool,
}

struct Session {
    stop: Arc<AtomicBool>,
    sampler: JoinHandle<Capture>,
    started: Instant,
    interval_us: u64,
    folded: bool,
}

fn session() -> &'static Mutex<Option<Session>> {
    static SESSION: Mutex<Option<Session>> = Mutex::new(None);
    &SESSION
}

pub(crate) fn attach() {
    devtools::set_sampling_profiler_handler(Arc::new(handle));
}

fn handle(request: Option<SamplingOptions>) -> Result<Value, String> {
    let mut current = session().lock().unwrap();
    match request {
        Some(options) => {
            if current.is_some() {
                return Err("sampling is already running".into());
            }
            let stop = Arc::new(AtomicBool::new(false));
            let sampler = start_sampler(&options, stop.clone())?;
            *current = Some(Session {
                stop,
                sampler,
                started: Instant::now(),
                interval_us: options.interval_us,
                folded: options.folded,
            });
            Ok(json!({
                "interval_us": options.interval_us,
                "threads": options.threads,
                "include_idle": options.include_idle,
            }))
        }
        None => {
            let running = current.take().ok_or("sampling is not running")?;
            drop(current);
            running.stop.store(true, Ordering::Release);
            let duration = running.started.elapsed();
            let capture = running
                .sampler
                .join()
                .map_err(|_| "the sampler thread panicked".to_owned())?;
            build_report(capture, running.interval_us, running.folded, duration)
        }
    }
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
fn start_sampler(
    _options: &SamplingOptions,
    _stop: Arc<AtomicBool>,
) -> Result<JoinHandle<Capture>, String> {
    Err("the native sampling profiler is unsupported on this platform (Windows x86-64 only)".into())
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
struct Symbolizer;

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
impl Symbolizer {
    fn new() -> Result<Self, String> {
        Err("the native sampling profiler is unsupported on this platform".into())
    }
    fn symbol(&mut self, address: u64) -> String {
        format!("0x{address:x}")
    }
}

fn build_report(
    capture: Capture,
    interval_us: u64,
    folded: bool,
    duration: Duration,
) -> Result<Value, String> {
    let symbolize_started = Instant::now();
    let mut symbolizer = Symbolizer::new()?;
    // Symbols are interned: every address maps to one symbol id, and
    // addresses inside one function share it.
    let mut names: Vec<String> = Vec::new();
    let mut name_ids: HashMap<String, u32> = HashMap::new();
    let mut by_address: HashMap<u64, u32> = HashMap::new();
    let mut threads = Vec::with_capacity(capture.threads.len());
    for thread in &capture.threads {
        let mut self_counts: HashMap<u32, u64> = HashMap::new();
        let mut total_counts: HashMap<u32, u64> = HashMap::new();
        let mut stacks: HashMap<Vec<u32>, u64> = HashMap::new();
        let mut ids: Vec<u32> = Vec::new();
        let mut seen: Vec<u32> = Vec::new();
        let mut start = 0;
        for &end in &thread.stack_ends {
            ids.clear();
            for &address in &thread.frames[start..end] {
                let id = match by_address.get(&address) {
                    Some(&id) => id,
                    None => {
                        let name = demangle(&symbolizer.symbol(address));
                        let next = names.len() as u32;
                        let id = *name_ids.entry(name.clone()).or_insert(next);
                        if id == next {
                            names.push(name);
                        }
                        by_address.insert(address, id);
                        id
                    }
                };
                ids.push(id);
            }
            start = end;
            let Some(&leaf) = ids.first() else {
                continue;
            };
            *self_counts.entry(leaf).or_default() += 1;
            // Inclusive time counts a function once per sample, however
            // deeply it recurses.
            seen.clear();
            for &id in &ids {
                if !seen.contains(&id) {
                    seen.push(id);
                    *total_counts.entry(id).or_default() += 1;
                }
            }
            if folded {
                *stacks.entry(ids.clone()).or_default() += 1;
            }
        }
        let samples = thread.samples;
        let top = |counts: HashMap<u32, u64>| -> Vec<Value> {
            let mut entries: Vec<(u32, u64)> = counts.into_iter().collect();
            entries.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            entries
                .into_iter()
                .take(TOP_ENTRIES)
                .map(|(id, count)| {
                    json!({
                        "symbol": names[id as usize],
                        "samples": count,
                        "pct": percent(count, samples),
                    })
                })
                .collect()
        };
        let mut entry = json!({
            "name": thread.name,
            "tid": thread.tid,
            "samples": thread.samples,
            "idle_samples": thread.idle_samples,
            "failed_samples": thread.failed_samples,
            "top_self": top(self_counts),
            "top_total": top(total_counts),
        });
        if folded {
            entry["folded"] = Value::String(folded_text(stacks, &names));
        }
        threads.push(entry);
    }
    // Busiest threads first.
    threads.sort_by(|a, b| {
        b["samples"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["samples"].as_u64().unwrap_or(0))
    });
    let duration_ms = duration.as_secs_f64() * 1000.;
    // Above `interval_us` when the timer or the suspensions run late.
    let mean_tick_interval_us = if capture.ticks > 0 {
        duration_ms * 1000. / capture.ticks as f64
    } else {
        0.
    };
    Ok(json!({
        "interval_us": interval_us,
        "duration_ms": duration_ms,
        "ticks": capture.ticks,
        "mean_tick_interval_us": mean_tick_interval_us,
        "truncated": capture.truncated,
        "unique_addresses": by_address.len(),
        "unique_symbols": names.len(),
        "symbolize_ms": symbolize_started.elapsed().as_secs_f64() * 1000.,
        "threads": threads,
    }))
}

fn percent(count: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.;
    }
    (count as f64 * 10000. / total as f64).round() / 100.
}

/// Brendan Gregg's collapsed-stack format, root first: `a;b;c count`.
fn folded_text(stacks: HashMap<Vec<u32>, u64>, names: &[String]) -> String {
    let mut stacks: Vec<(Vec<u32>, u64)> = stacks.into_iter().collect();
    stacks.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut text = String::new();
    for (ids, count) in stacks.into_iter().take(FOLDED_LINES) {
        for (index, id) in ids.iter().rev().enumerate() {
            if index > 0 {
                text.push(';');
            }
            // `;` separates frames; Rust array types such as `[u8; 4]` use it.
            text.extend(names[*id as usize].chars().map(|c| match c {
                ';' => ',',
                '\n' | '\r' => ' ',
                c => c,
            }));
        }
        text.push(' ');
        text.push_str(&count.to_string());
        text.push('\n');
    }
    text
}

/// Thread-name pattern match; `*` matches any run of characters.
#[cfg_attr(
    not(all(target_os = "windows", target_arch = "x86_64")),
    allow(dead_code)
)]
pub(crate) fn pattern_matches(pattern: &str, name: &str) -> bool {
    let pattern = pattern.as_bytes();
    let name = name.as_bytes();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<usize> = None;
    let mut mark = 0;
    while n < name.len() {
        if p < pattern.len() && pattern[p] == b'*' {
            star = Some(p);
            mark = n;
            p += 1;
        } else if p < pattern.len() && pattern[p] == name[n] {
            p += 1;
            n += 1;
        } else if let Some(star) = star {
            p = star + 1;
            mark += 1;
            n = mark;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == b'*' {
        p += 1;
    }
    p == pattern.len()
}

/// MSVC-target Rust PDBs usually carry demangled names already; legacy
/// mangled names (`_ZN...E`) that reach the report are demangled here. v0
/// names (`_R...`) are left as they are.
fn demangle(symbol: &str) -> String {
    let (prefix, name) = match symbol.rfind('!') {
        Some(at) => symbol.split_at(at + 1),
        None => ("", symbol),
    };
    match demangle_legacy(name) {
        Some(name) => format!("{prefix}{name}"),
        None => symbol.to_owned(),
    }
}

fn demangle_legacy(symbol: &str) -> Option<String> {
    let mut rest = symbol
        .strip_prefix("_ZN")
        .or_else(|| symbol.strip_prefix("__ZN"))?;
    let mut parts: Vec<&str> = Vec::new();
    loop {
        if rest.starts_with('E') {
            break;
        }
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let length: usize = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        parts.push(rest.get(..length)?);
        rest = &rest[length..];
    }
    // Drop the trailing `h<16 hex digits>` disambiguation hash.
    if let Some(last) = parts.last() {
        if last.len() == 17
            && last.starts_with('h')
            && last[1..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            parts.pop();
        }
    }
    if parts.is_empty() {
        return None;
    }
    let decoded: Vec<String> = parts.iter().map(|part| decode_legacy_part(part)).collect();
    Some(decoded.join("::"))
}

fn decode_legacy_part(part: &str) -> String {
    // A part that would start with `$` is written `_$`.
    let part = part
        .strip_prefix('_')
        .filter(|rest| rest.starts_with('$'))
        .unwrap_or(part);
    const ESCAPES: &[(&str, &str)] = &[
        ("$SP$", "@"),
        ("$BP$", "*"),
        ("$RF$", "&"),
        ("$LT$", "<"),
        ("$GT$", ">"),
        ("$LP$", "("),
        ("$RP$", ")"),
        ("$C$", ","),
        ("$u20$", " "),
        ("$u22$", "\""),
        ("$u27$", "'"),
        ("$u2b$", "+"),
        ("$u3b$", ";"),
        ("$u5b$", "["),
        ("$u5d$", "]"),
        ("$u7b$", "{"),
        ("$u7d$", "}"),
        ("$u7e$", "~"),
    ];
    let mut text = part.replace("..", "::");
    for (from, to) in ESCAPES {
        if text.contains(from) {
            text = text.replace(from, to);
        }
    }
    text
}

