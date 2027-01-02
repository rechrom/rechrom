#[cfg(feature = "allocation_diagnostics")]
use platform_desktop::memory::report_allocator;

/// Sample counters and host facts. Never access Page or JS objects here.
pub(crate) fn start_sampler(
    scope: browser_app::MemoryAllocator,
    provider: platform::memory::MemoryProvider,
) {
    if std::env::var_os("RECHROM_MEMORY_DIAGNOSTICS").is_some() {
        let _ = std::thread::Builder::new()
            .name("allocation-census".into())
            .spawn(move || {
                #[cfg(feature = "allocation_diagnostics")]
                let _phase = browser_tracing::diagnostics::AllocationScope::new(17);
                loop {
                    {
                        let report = browser_app::MemoryReport::sample(&scope, &provider);
                        let report = report.view();
                        let json = serde_json::json!({
                            "global": report.captured_heap, "instance": report.heap, "platform": report.platform,
                        });
                        eprintln!("memory-report {json}");
                    }
                    #[cfg(feature = "allocation_diagnostics")]
                    {
                        let time_ns = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos();
                        browser_tracing::allocation::report(time_ns);
                        report_allocator(time_ns, "sampler");
                    }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            });
    }
}

#[cfg(all(test, feature = "allocation_diagnostics", feature = "cdp"))]
mod tests {
    #[test]
    #[ignore = "bounded explicit diagnostic memory experiment"]
    fn bounded_trace_snapshot_memory() {
        let _scope = browser_tracing::diagnostics::AllocationScope::new(16);
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_worker = stop.clone();
        let sampler = std::thread::spawn(move || {
            let mut peak = 0;
            while !stop_worker.load(std::sync::atomic::Ordering::Relaxed) {
                peak = peak.max(browser_tracing::allocation::requested_bytes());
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            peak
        });
        let id = browser_tracing::start(browser_tracing::StartOptions {
            max_events: 200_000,
            target_id: 1,
            ..Default::default()
        })
        .unwrap();
        let _context = browser_tracing::scope(browser_tracing::Context {
            target_id: 1,
            ..Default::default()
        });
        for index in 0..100_000 {
            let mut span = browser_tracing::span("fixture", "BoundedSnapshot");
            span.set("index", index as f64);
            span.set("requested", 512.0);
        }
        browser_tracing::stop().unwrap();
        eprintln!(
            "snapshot-stage buffered status={}",
            browser_tracing::status()
        );
        browser_tracing::allocation::report(1);
        super::report_allocator(1, "buffered");
        let snapshot = browser_tracing::snapshot(Some(id)).unwrap();
        assert_eq!(snapshot.spans.len(), 100_000);
        eprintln!("snapshot-stage collected");
        browser_tracing::allocation::report(2);
        super::report_allocator(2, "collected");
        let summary = browser_app::analyze_snapshot(&snapshot);
        let mut value = serde_json::to_value(snapshot).unwrap();
        value["summary"] = summary;
        eprintln!("snapshot-stage json-value");
        browser_tracing::allocation::report(3);
        super::report_allocator(3, "json-value");
        let encoded = serde_json::to_vec(&value).unwrap();
        eprintln!("snapshot-stage encoded bytes={}", encoded.len());
        browser_tracing::allocation::report(4);
        super::report_allocator(4, "encoded");
        drop(encoded);
        drop(value);
        eprintln!("snapshot-stage released");
        browser_tracing::allocation::report(5);
        super::report_allocator(5, "released");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        eprintln!(
            "snapshot-sampled-peak requested={}",
            sampler.join().unwrap()
        );
        for line in platform_desktop::memory::resident_memory_lines() {
            eprintln!("snapshot-process {line}");
        }
    }
}
