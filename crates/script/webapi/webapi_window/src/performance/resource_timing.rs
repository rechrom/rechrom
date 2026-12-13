//! The member values of the timeline's PerformanceResourceTiming and
//! PerformanceNavigationTiming entries (Chromium core/timing/
//! performance_resource_timing.cc and performance_navigation_timing.cc at
//! 6c1d401f).
//!
//! A resource entry carries its load's [`super::ResourceTimingInfo`]; the
//! members Rechrom's loads do not time (no LoadTimingInfo) follow Blink's
//! null-`timing` branches. A navigation entry reads the Window's
//! PerformanceTiming named attributes (`performance.timing`, epoch
//! milliseconds) converted to the time origin, as Blink's
//! PerformanceNavigationTiming converts the DocumentLoadTiming /
//! DocumentTiming values it reads (Performance::
//! MonotonicTimeToDOMHighResTimeStamp: 0 for an event that has not
//! happened).

use super::entry::{PerformanceEntry, PerformanceEntryKind};
use super::timeline::PerformanceTimingAttributes;
use javascript::javascript_runtime::HostValue;

/// PerformanceResourceTiming::kHeaderSize (performance_resource_timing.h:
/// 126).
const HEADER_SIZE: u64 = 300;

/// kInitiatorTypeValues (performance_resource_timing.cc:75-80).
const INITIATOR_TYPE_VALUES: [&str; 21] = [
    "navigation", "body", "css", "script", "xmlhttprequest", "font", "fetch", "beacon",
    "video", "audio", "track", "img", "image", "input", "ping", "iframe", "frame", "embed",
    "link", "object", "early-hints",
];

/// GetFilteredInitiatorType (performance_resource_timing.cc:82-90).
pub fn GetFilteredInitiatorType(initiator_type: &str) -> String {
    if INITIATOR_TYPE_VALUES.contains(&initiator_type) {
        initiator_type.into()
    } else {
        "other".into()
    }
}

/// The PerformanceResourceTiming members of a resource or navigation
/// entry.
pub struct ResourceTimingValues {
    pub initiator_type: String,
    pub next_hop_protocol: String,
    pub delivery_type: String,
    /// renderBlockingStatus is "blocking".
    pub render_blocking: bool,
    pub content_type: String,
    pub content_encoding: String,
    pub worker_start: f64,
    pub redirect_start: f64,
    pub redirect_end: f64,
    pub fetch_start: f64,
    pub domain_lookup_start: f64,
    pub domain_lookup_end: f64,
    pub connect_start: f64,
    pub connect_end: f64,
    pub secure_connection_start: f64,
    pub request_start: f64,
    pub response_start: f64,
    pub first_interim_response_start: f64,
    pub final_response_headers_start: f64,
    pub response_end: f64,
    pub transfer_size: u64,
    pub encoded_body_size: u64,
    pub decoded_body_size: u64,
    pub response_status: u16,
}

/// PerformanceNavigationTiming's own members.
pub struct NavigationTimingValues {
    pub unload_event_start: f64,
    pub unload_event_end: f64,
    pub dom_interactive: f64,
    pub dom_content_loaded_event_start: f64,
    pub dom_content_loaded_event_end: f64,
    pub dom_complete: f64,
    pub load_event_start: f64,
    pub load_event_end: f64,
    /// NavigationTimingType.
    pub navigation_type: &'static str,
    pub redirect_count: u16,
    pub critical_ch_restart: f64,
}

/// A PerformanceTiming named attribute relative to the time origin
/// (navigationStart): 0 when the event has not happened or the Window
/// exposes no PerformanceTiming.
fn Relative(timing: Option<&dyn PerformanceTimingAttributes>, name: &str) -> f64 {
    let Some(timing) = timing else {
        return 0.0;
    };
    let value = timing.GetNamedAttribute(name);
    if value == 0 {
        return 0.0;
    }
    (value as f64 - timing.navigationStart() as f64).max(0.0)
}

/// PerformanceNavigationTiming::GetNavigationTimingType
/// (performance_navigation_timing.cc:145-161).
pub fn GetNavigationTimingType(navigation_type: navigation_history::WebNavigationType) -> &'static str {
    use navigation_history::WebNavigationType as T;
    match navigation_type {
        T::Reload | T::FormResubmittedReload => "reload",
        T::BackForward | T::FormResubmittedBackForward | T::Restore => "back_forward",
        T::LinkClicked | T::FormSubmitted | T::Other => "navigate",
    }
}

/// The PerformanceResourceTiming members of `entry` (`None` for any other
/// entry). `timing` is the Window's PerformanceTiming (a navigation entry's
/// times).
pub fn ResourceTimingValuesOf(
    entry: &PerformanceEntry,
    timing: Option<&dyn PerformanceTimingAttributes>,
) -> Option<ResourceTimingValues> {
    match entry.Kind() {
        PerformanceEntryKind::Resource(data) => {
            let info = &data.info;
            let allow = info.allow_timing_details;
            let detail = |value: f64| if allow { value } else { 0.0 };
            // fetchStart without LoadTimingInfo: the entry's startTime
            // (cc:308-311).
            let fetch_start = entry.startTime();
            // domainLookupStart / End, connectStart / End without
            // connect timing: the previous step (cc:338-402).
            let domain_lookup_start = detail(fetch_start);
            let domain_lookup_end = domain_lookup_start;
            let connect_start = domain_lookup_end;
            let connect_end = connect_start;
            // secureConnectionStart (cc:404-426).
            let secure_connection_start = if allow && info.is_secure_transport {
                fetch_start
            } else {
                0.0
            };
            // requestStart / responseStart without send / header times
            // (cc:428-439, 476-493).
            let request_start = connect_end;
            let response_start = request_start;
            Some(ResourceTimingValues {
                initiator_type: data.initiator_type.clone(),
                // GetNextHopProtocol of an unknown protocol (cc:201-222).
                next_hop_protocol: String::new(),
                // GetDeliveryType for CacheState::kNone (cc:166-179).
                delivery_type: String::new(),
                render_blocking: false,
                content_type: info.content_type.clone(),
                content_encoding: String::new(),
                // No service worker (cc:224-232), no redirect
                // (cc:287-306).
                worker_start: 0.0,
                redirect_start: 0.0,
                redirect_end: 0.0,
                fetch_start,
                domain_lookup_start,
                domain_lookup_end,
                connect_start,
                connect_end,
                secure_connection_start,
                request_start,
                response_start,
                // No LoadTimingInfo (cc:441-469).
                first_interim_response_start: 0.0,
                final_response_headers_start: 0.0,
                // responseEnd: the entry's end (cc:495-503).
                response_end: entry.startTime() + entry.duration(),
                // transferSize for CacheState::kNone (cc:147-159, 505-511).
                transfer_size: if allow {
                    info.encoded_body_size + HEADER_SIZE
                } else {
                    0
                },
                encoded_body_size: info.encoded_body_size,
                decoded_body_size: info.decoded_body_size,
                response_status: info.response_status,
            })
        }
        // The navigation's ResourceTimingInfo times are the Window's
        // PerformanceTiming values (performance_navigation_timing.cc:
        // 244-272 for the redirect / fetch / response overrides).
        PerformanceEntryKind::Navigation(data) => {
            let at = |name| Relative(timing, name);
            Some(ResourceTimingValues {
                initiator_type: "navigation".into(),
                next_hop_protocol: String::new(),
                delivery_type: String::new(),
                render_blocking: false,
                content_type: data.content_type.clone(),
                content_encoding: String::new(),
                worker_start: 0.0,
                redirect_start: at("redirectStart"),
                redirect_end: at("redirectEnd"),
                fetch_start: at("fetchStart"),
                domain_lookup_start: at("domainLookupStart"),
                domain_lookup_end: at("domainLookupEnd"),
                connect_start: at("connectStart"),
                connect_end: at("connectEnd"),
                secure_connection_start: at("secureConnectionStart"),
                request_start: at("requestStart"),
                response_start: at("responseStart"),
                first_interim_response_start: 0.0,
                final_response_headers_start: 0.0,
                response_end: at("responseEnd"),
                // The navigation's body sizes are not reported to the
                // Window (WindowPerformance::OnBodyLoadFinished).
                transfer_size: 0,
                encoded_body_size: 0,
                decoded_body_size: 0,
                response_status: data.response_status,
            })
        }
        _ => None,
    }
}

/// The PerformanceNavigationTiming members of `entry` (`None` for any
/// other entry), performance_navigation_timing.cc:163-242, 312-316.
pub fn NavigationTimingValuesOf(
    entry: &PerformanceEntry,
    timing: Option<&dyn PerformanceTimingAttributes>,
) -> Option<NavigationTimingValues> {
    let data = entry.NavigationTiming()?;
    let at = |name| Relative(timing, name);
    Some(NavigationTimingValues {
        unload_event_start: at("unloadEventStart"),
        unload_event_end: at("unloadEventEnd"),
        dom_interactive: at("domInteractive"),
        dom_content_loaded_event_start: at("domContentLoadedEventStart"),
        dom_content_loaded_event_end: at("domContentLoadedEventEnd"),
        dom_complete: at("domComplete"),
        load_event_start: at("loadEventStart"),
        load_event_end: at("loadEventEnd"),
        navigation_type: GetNavigationTimingType(data.navigation_type),
        redirect_count: data.redirect_count,
        // No Critical-CH restart.
        critical_ch_restart: 0.0,
    })
}

/// The entry's duration: PerformanceNavigationTiming::duration is
/// loadEventEnd (performance_navigation_timing.cc:275-277); any other
/// entry's is its own.
pub fn EntryDuration(entry: &PerformanceEntry, timing: Option<&dyn PerformanceTimingAttributes>) -> f64 {
    match NavigationTimingValuesOf(entry, timing) {
        Some(navigation) => navigation.load_event_end,
        None => entry.duration(),
    }
}

/// PerformanceResourceTiming::BuildJSONValue's own members
/// (performance_resource_timing.cc:526-568, its runtime features off) and
/// PerformanceNavigationTiming::BuildJSONValue's (performance_navigation_
/// timing.cc:368-402: activationStart 0 for a page that was not
/// prerendered, notRestoredReasons off, confidence null), appended to
/// `fields`.
pub fn AppendResourceTimingJSON(
    entry: &PerformanceEntry,
    timing: Option<&dyn PerformanceTimingAttributes>,
    fields: &mut Vec<(String, HostValue)>,
) {
    let Some(resource) = ResourceTimingValuesOf(entry, timing) else {
        return;
    };
    let mut string = |name: &str, value: String| fields.push((name.into(), HostValue::String(value)));
    string("initiatorType", resource.initiator_type.clone());
    string("deliveryType", resource.delivery_type.clone());
    string("nextHopProtocol", resource.next_hop_protocol.clone());
    let render_blocking_status = if resource.render_blocking {
        "blocking"
    } else {
        "non-blocking"
    };
    string("renderBlockingStatus", render_blocking_status.to_string());
    string("contentType", resource.content_type.clone());
    string("contentEncoding", resource.content_encoding.clone());
    let mut number = |name: &str, value: f64| fields.push((name.into(), HostValue::Number(value)));
    number("workerStart", resource.worker_start);
    number("redirectStart", resource.redirect_start);
    number("redirectEnd", resource.redirect_end);
    number("fetchStart", resource.fetch_start);
    number("domainLookupStart", resource.domain_lookup_start);
    number("domainLookupEnd", resource.domain_lookup_end);
    number("connectStart", resource.connect_start);
    number("secureConnectionStart", resource.secure_connection_start);
    number("connectEnd", resource.connect_end);
    number("requestStart", resource.request_start);
    number("responseStart", resource.response_start);
    number("firstInterimResponseStart", resource.first_interim_response_start);
    number("finalResponseHeadersStart", resource.final_response_headers_start);
    number("responseEnd", resource.response_end);
    number("transferSize", resource.transfer_size as f64);
    number("encodedBodySize", resource.encoded_body_size as f64);
    number("decodedBodySize", resource.decoded_body_size as f64);
    number("responseStatus", resource.response_status as f64);
    // No Server-Timing entries.
    fields.push(("serverTiming".into(), HostValue::Array(Vec::new())));
    let Some(navigation) = NavigationTimingValuesOf(entry, timing) else {
        return;
    };
    let mut number = |name: &str, value: f64| fields.push((name.into(), HostValue::Number(value)));
    number("unloadEventStart", navigation.unload_event_start);
    number("unloadEventEnd", navigation.unload_event_end);
    number("domInteractive", navigation.dom_interactive);
    number("domContentLoadedEventStart", navigation.dom_content_loaded_event_start);
    number("domContentLoadedEventEnd", navigation.dom_content_loaded_event_end);
    number("domComplete", navigation.dom_complete);
    number("loadEventStart", navigation.load_event_start);
    number("loadEventEnd", navigation.load_event_end);
    fields.push(("type".into(), HostValue::String(navigation.navigation_type.into())));
    let mut number = |name: &str, value: f64| fields.push((name.into(), HostValue::Number(value)));
    number("redirectCount", navigation.redirect_count as f64);
    number("activationStart", 0.0);
    number("criticalCHRestart", navigation.critical_ch_restart);
    fields.push((
        "confidence".into(),
        HostValue::Null(javascript::javascript_runtime::JavaScriptNull),
    ));
}
