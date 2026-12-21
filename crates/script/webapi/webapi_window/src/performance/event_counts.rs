//! EventCounts (Chromium core/timing/event_counts.{h,cc} at 6c1d401f):
//! the Window's `performance.eventCounts` maplike.
//!
//! The counting itself is the Window's WindowPerformance
//! (`interaction::performance::WindowPerformance`, whose
//! EventTimingProcessingStart counts every dispatched event type, as
//! WindowPerformance::EventTimingProcessingStart calls
//! `eventCounts()->Add(event_type)`, window_performance.cc:648-649). The map
//! exposes only the event types EventCounts' constructor inserts
//! (event_counts.cc:59-98), each with its count (0 until dispatched);
//! EventCounts::Add ignores any other type, so reading the counts of these
//! keys from WindowPerformance gives the same map.

use interaction::script::ScriptNativeObject;
use std::any::Any;

/// EventCounts' key set (event_counts.cc:63-91), in its insertion order.
/// NavigationEventTiming (navigate / popstate / hashchange) is a disabled
/// runtime feature.
pub const EVENT_COUNTS_TYPES: [&str; 36] = [
    // MouseEvents
    "auxclick",
    "click",
    "contextmenu",
    "dblclick",
    "mousedown",
    "mouseenter",
    "mouseleave",
    "mouseout",
    "mouseover",
    "mouseup",
    // PointerEvents
    "pointerover",
    "pointerenter",
    "pointerdown",
    "pointerup",
    "pointercancel",
    "pointerout",
    "pointerleave",
    "gotpointercapture",
    "lostpointercapture",
    // TouchEvents
    "touchstart",
    "touchend",
    "touchcancel",
    // KeyboardEvents
    "keydown",
    "keypress",
    "keyup",
    // InputEvents
    "beforeinput",
    "input",
    // CompositionEvents
    "compositionstart",
    "compositionupdate",
    "compositionend",
    // Drag & Drop Events
    "dragstart",
    "dragend",
    "dragenter",
    "dragleave",
    "dragover",
    "drop",
];

/// The Window's EventCounts: the native object of its wrapper. Its values
/// are read from the Window's WindowPerformance when script asks
/// (EventCounts::GetMapEntry, CreateIterationSource).
pub struct EventCounts;

impl EventCounts {
    /// EventCounts::GetMapEntry (event_counts.cc:106-116): the count of
    /// `key`, `None` when the map has no such key.
    pub fn GetMapEntry(&self, key: &str, count: impl Fn(&str) -> u64) -> Option<u64> {
        EVENT_COUNTS_TYPES
            .iter()
            .find(|name| **name == key)
            .map(|name| count(name))
    }
    /// The map entry at `index` of its iteration order
    /// (EventCountsIterationSource::FetchNextItem, event_counts.cc:19-30).
    pub fn Entry(&self, index: usize, count: impl Fn(&str) -> u64) -> Option<(&'static str, u64)> {
        EVENT_COUNTS_TYPES
            .get(index)
            .map(|name| (*name, count(name)))
    }
    /// The map's size.
    pub fn Size(&self) -> usize {
        EVENT_COUNTS_TYPES.len()
    }
}

impl ScriptNativeObject for EventCounts {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "EventCounts"
    }
}
