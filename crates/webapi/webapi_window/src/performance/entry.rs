//! PerformanceEntry and the subclasses the Window timeline holds
//! (Chromium core/timing at 6c1d401f: performance_entry.{h,cc},
//! performance_mark.cc, performance_measure.cc, performance_event_timing.cc
//! and the resource entries XMLHttpRequest / fetch() report).
//!
//! An entry is one native object for its lifetime: the timeline buffers,
//! observer queues and PerformanceObserverEntryLists share it by `Rc`, and
//! its wrapper is the Window store's one wrapper for that identity
//! (ScriptWrappable). User Timing details stay serialized
//! (SerializedScriptValue) and are deserialized once per world
//! (`deserialized_detail_map_`), as Blink does.

use interaction::dispatch::bindings::script_invocation::{
    ScriptInvocation, ScriptNativeObject, SerializedScriptValue, Value,
};
use javascript::javascript_runtime::HostObjectRef;
use std::{any::Any, cell::RefCell, rc::Rc};

/// PerformanceEntryTypeMask (performance_entry.h:66-90).
pub type PerformanceEntryTypeMask = u32;

/// PerformanceEntry::EntryType (performance_entry.h:66-90).
#[allow(non_upper_case_globals)]
pub mod entry_type {
    use super::PerformanceEntryTypeMask as T;
    pub const kInvalid: T = 0;
    pub const kNavigation: T = 1 << 0;
    pub const kMark: T = 1 << 1;
    pub const kMeasure: T = 1 << 2;
    pub const kResource: T = 1 << 3;
    pub const kLongTask: T = 1 << 4;
    pub const kTaskAttribution: T = 1 << 5;
    pub const kPaint: T = 1 << 6;
    pub const kEvent: T = 1 << 7;
    pub const kFirstInput: T = 1 << 8;
    pub const kElement: T = 1 << 9;
    pub const kLayoutShift: T = 1 << 10;
    pub const kLargestContentfulPaint: T = 1 << 11;
    pub const kVisibilityState: T = 1 << 12;
    pub const kBackForwardCacheRestoration: T = 1 << 13;
    pub const kSoftNavigation: T = 1 << 14;
    pub const kLongAnimationFrame: T = 1 << 15;
    pub const kScript: T = 1 << 16;
    pub const kContainer: T = 1 << 17;
    pub const kInteractionContentfulPaint: T = 1 << 18;
    pub const kScroll: T = 1 << 19;
    pub const kMarkConditional: T = 1 << 20;
    pub const kMeasureConditional: T = 1 << 21;
}
use entry_type::*;

/// The entry type names (performance_entry_names.json5) with their enum
/// value, in PerformanceEntry::ToEntryTypeEnum's order
/// (performance_entry.cc:112-155).
const ENTRY_TYPE_NAMES: &[(&str, PerformanceEntryTypeMask)] = &[
    ("longtask", kLongTask),
    ("mark", kMark),
    ("measure", kMeasure),
    ("resource", kResource),
    ("navigation", kNavigation),
    ("taskattribution", kTaskAttribution),
    ("paint", kPaint),
    ("event", kEvent),
    ("first-input", kFirstInput),
    ("element", kElement),
    ("layout-shift", kLayoutShift),
    ("largest-contentful-paint", kLargestContentfulPaint),
    ("interaction-contentful-paint", kInteractionContentfulPaint),
    ("visibility-state", kVisibilityState),
    ("back-forward-cache-restoration", kBackForwardCacheRestoration),
    ("soft-navigation", kSoftNavigation),
    ("long-animation-frame", kLongAnimationFrame),
    ("container", kContainer),
    ("scroll", kScroll),
];

/// PerformanceEntry::ToEntryTypeEnum (performance_entry.cc:112-155).
pub fn ToEntryTypeEnum(entry_type: &str) -> PerformanceEntryTypeMask {
    ENTRY_TYPE_NAMES
        .iter()
        .find(|(name, _)| *name == entry_type)
        .map_or(kInvalid, |(_, value)| *value)
}

/// The name of an entry type value (PerformanceEntry::entryType of each
/// subclass).
pub fn EntryTypeName(entry_type: PerformanceEntryTypeMask) -> &'static str {
    ENTRY_TYPE_NAMES
        .iter()
        .find(|(_, value)| *value == entry_type)
        .map_or("", |(name, _)| *name)
}

/// PerformanceEntry::IsValidTimelineEntryType (performance_entry.h:144-153).
pub fn IsValidTimelineEntryType(entry_type: PerformanceEntryTypeMask) -> bool {
    if entry_type == kInvalid {
        return true;
    }
    const TIMELINE: PerformanceEntryTypeMask = kNavigation
        | kMark
        | kMeasure
        | kResource
        | kTaskAttribution
        | kPaint
        | kFirstInput
        | kBackForwardCacheRestoration
        | kSoftNavigation
        | kLongAnimationFrame
        | kVisibilityState;
    entry_type & TIMELINE != 0
}

/// A User Timing entry's `detail` (performance_mark.h / performance_measure.h
/// `serialized_detail_` and `deserialized_detail_map_`).
#[derive(Default)]
pub struct UserTimingDetail {
    serialized: Option<Rc<dyn SerializedScriptValue>>,
    /// The deserialized value per world (ScriptState), traced.
    deserialized: RefCell<Vec<(u64, Value)>>,
}

impl UserTimingDetail {
    pub fn new(serialized: Option<Rc<dyn SerializedScriptValue>>) -> Self {
        Self {
            serialized,
            deserialized: RefCell::new(Vec::new()),
        }
    }
    /// PerformanceMark::detail / PerformanceMeasure::detail
    /// (performance_mark.cc:126-139, performance_measure.cc:55-68): null
    /// without a serialized detail; otherwise the world's cached value,
    /// deserialized on first read.
    pub fn Detail(&self, invocation: &dyn ScriptInvocation) -> Result<Value, Value> {
        let Some(serialized) = &self.serialized else {
            return Ok(invocation.Null());
        };
        let world = invocation.WorldIdentity();
        if let Some((_, value)) = self.deserialized.borrow().iter().find(|(w, _)| *w == world) {
            return Ok(value.clone());
        }
        let value = invocation.Deserialize(serialized)?;
        self.deserialized.borrow_mut().push((world, value.clone()));
        Ok(value)
    }
    fn Visit(&self, visit: &mut dyn FnMut(Value)) {
        for (_, value) in self.deserialized.borrow().iter() {
            visit(value.clone());
        }
    }
}

/// PerformanceEventTiming's own members (performance_event_timing.h).
pub struct EventTimingData {
    pub processing_start: f64,
    pub processing_end: f64,
    pub cancelable: bool,
    pub interaction_id: u64,
    /// The target as Performance::CanExposeNode exposed it when the entry
    /// was reported (`None`: not exposable). The host object is the one the
    /// Window's Event Timing records carried (`BindEventTimingEffects`).
    pub target: Option<HostObjectRef>,
}

/// The subclass data of an entry.
pub enum PerformanceEntryKind {
    /// PerformanceMark (performance_mark.h).
    Mark(UserTimingDetail),
    /// PerformanceMeasure (performance_measure.h).
    Measure(UserTimingDetail),
    /// PerformanceResourceTiming's initiatorType (the members beyond
    /// PerformanceEntry are not exposed yet).
    Resource { initiator_type: String },
    /// PerformanceEventTiming of type "event".
    Event(EventTimingData),
    /// PerformanceEventTiming::CreateFirstInputTiming ("first-input").
    FirstInput(EventTimingData),
}

/// PerformanceEntry (performance_entry.h:52-200).
pub struct PerformanceEntry {
    name: String,
    start_time: f64,
    duration: f64,
    /// `index_` (performance_entry.cc:42-44, a global sequence): creation
    /// order, the tie-breaker of StartTimeCompareLessThan.
    index: u64,
    kind: PerformanceEntryKind,
}

impl PerformanceEntry {
    /// PerformanceEntry(duration, name, start_time, ...)
    /// (performance_entry.cc:58-68).
    pub fn new(name: String, start_time: f64, duration: f64, index: u64, kind: PerformanceEntryKind) -> Self {
        Self {
            name,
            start_time,
            duration,
            index,
            kind,
        }
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn startTime(&self) -> f64 {
        self.start_time
    }
    pub fn duration(&self) -> f64 {
        self.duration
    }
    pub fn Kind(&self) -> &PerformanceEntryKind {
        &self.kind
    }
    /// EntryTypeEnum of each subclass.
    pub fn EntryTypeEnum(&self) -> PerformanceEntryTypeMask {
        match self.kind {
            PerformanceEntryKind::Mark(_) => kMark,
            PerformanceEntryKind::Measure(_) => kMeasure,
            PerformanceEntryKind::Resource { .. } => kResource,
            PerformanceEntryKind::Event(_) => kEvent,
            PerformanceEntryKind::FirstInput(_) => kFirstInput,
        }
    }
    /// entryType() of each subclass.
    pub fn entryType(&self) -> &'static str {
        EntryTypeName(self.EntryTypeEnum())
    }
    /// The User Timing detail of a mark or measure.
    pub fn UserTimingDetail(&self) -> Option<&UserTimingDetail> {
        match &self.kind {
            PerformanceEntryKind::Mark(detail) | PerformanceEntryKind::Measure(detail) => Some(detail),
            _ => None,
        }
    }
    /// The PerformanceEventTiming members of an event or first-input entry.
    pub fn EventTiming(&self) -> Option<&EventTimingData> {
        match &self.kind {
            PerformanceEntryKind::Event(data) | PerformanceEntryKind::FirstInput(data) => Some(data),
            _ => None,
        }
    }
    /// PerformanceEntry::StartTimeCompareLessThan (performance_entry.h):
    /// start time, then creation order.
    pub fn StartTimeCompareLessThan(a: &Rc<Self>, b: &Rc<Self>) -> std::cmp::Ordering {
        a.start_time
            .total_cmp(&b.start_time)
            .then(a.index.cmp(&b.index))
    }
    /// The interface of the entry's wrapper.
    pub fn InterfaceName(&self) -> &'static str {
        match self.kind {
            PerformanceEntryKind::Mark(_) => "PerformanceMark",
            PerformanceEntryKind::Measure(_) => "PerformanceMeasure",
            // PerformanceResourceTiming is not bound yet: its entries are
            // plain PerformanceEntry wrappers.
            PerformanceEntryKind::Resource { .. } => "PerformanceEntry",
            PerformanceEntryKind::Event(_) | PerformanceEntryKind::FirstInput(_) => {
                "PerformanceEventTiming"
            }
        }
    }
    /// Whether the entry's wrapper implements generated interface
    /// `interface` (its own and the inherited PerformanceEntry).
    pub fn Implements(&self, interface: &str) -> bool {
        interface == "PerformanceEntry" || interface == self.InterfaceName()
    }
}

impl ScriptNativeObject for PerformanceEntry {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        self.InterfaceName()
    }
    // PerformanceMark::Trace / PerformanceMeasure::Trace trace
    // deserialized_detail_map_.
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(detail) = self.UserTimingDetail() {
            detail.Visit(visit);
        }
    }
}

/// PerformanceTiming::IsAttributeName (performance_timing.cc): the
/// PerformanceTiming attribute names a mark may not use and a measure may
/// name.
pub fn IsPerformanceTimingAttributeName(name: &str) -> bool {
    matches!(
        name,
        "navigationStart"
            | "unloadEventStart"
            | "unloadEventEnd"
            | "redirectStart"
            | "redirectEnd"
            | "fetchStart"
            | "domainLookupStart"
            | "domainLookupEnd"
            | "connectStart"
            | "connectEnd"
            | "secureConnectionStart"
            | "requestStart"
            | "responseStart"
            | "responseEnd"
            | "domLoading"
            | "domInteractive"
            | "domContentLoadedEventStart"
            | "domContentLoadedEventEnd"
            | "domComplete"
            | "loadEventStart"
            | "loadEventEnd"
    )
}
