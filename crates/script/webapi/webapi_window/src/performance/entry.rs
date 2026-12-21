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

use interaction::script::{
    ScriptInvocation, ScriptNativeObject, SerializedScriptValue, Value,
};
use javascript::javascript_runtime::HostObjectRef;
use std::{
    any::Any,
    cell::{OnceCell, RefCell},
    rc::Rc,
};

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

/// The members of mojom::blink::ResourceTimingInfo
/// (resource_timing.mojom) a Rechrom XMLHttpRequest / fetch() load
/// carries. Rechrom's loads report no LoadTimingInfo (`info_->timing` is
/// null: no DNS / connect / send / header times), no redirect end time, no
/// cache state (kNone), no ALPN / connection protocol, no Server-Timing
/// and no render-blocking status, so PerformanceResourceTiming derives
/// those members from startTime as Blink does for a null `timing`
/// (performance_resource_timing.cc:224-503).
#[derive(Clone, Debug, Default)]
pub struct ResourceTimingInfo {
    /// `allow_timing_details` (the Timing-Allow-Origin check passed).
    pub allow_timing_details: bool,
    /// `is_secure_transport`.
    pub is_secure_transport: bool,
    pub response_status: u16,
    pub content_type: String,
    pub encoded_body_size: u64,
    pub decoded_body_size: u64,
}

/// PerformanceResourceTiming's own members (performance_resource_timing.h).
pub struct ResourceTimingData {
    /// GetFilteredInitiatorType of the reported initiator type
    /// (performance_resource_timing.cc:82-90).
    pub initiator_type: String,
    pub info: ResourceTimingInfo,
}

/// PerformanceNavigationTiming's own members (performance_navigation_timing
/// .h): the DocumentLoader facts captured when the entry is created
/// (performance_navigation_timing.cc:47-71).
pub struct NavigationTimingData {
    /// `navigation_type_`.
    pub navigation_type: navigation_history::WebNavigationType,
    /// DocumentLoadTimingValues::redirect_count.
    pub redirect_count: u16,
    /// The navigation response's status and MIME type (the navigation's
    /// ResourceTimingInfo).
    pub response_status: u16,
    pub content_type: String,
}

/// DOMPaintTimingInfo (core/timing/dom_paint_timing_info.h) as
/// PaintTimingMixin exposes it (paint_timing_mixin.cc): `paintTime`, the end
/// of the rendering update that painted, and `presentationTime`, the
/// frame's presentation (null when the frame reported none).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DOMPaintTimingInfo {
    pub paint_time: f64,
    pub presentation_time: Option<f64>,
}

impl DOMPaintTimingInfo {
    /// The "default paint timestamp" (paint-timing #report-paint-timing):
    /// the presentation time when there is one, else the paint time.
    pub fn DefaultPaintTimestamp(&self) -> f64 {
        self.presentation_time.unwrap_or(self.paint_time)
    }
}

/// A gfx::RectF a timing entry carries (LayoutShiftAttribution's
/// previous / current visual rects, PerformanceElementTiming's
/// intersectionRect) and the DOMRectReadOnly Blink creates for it once
/// (DOMRectReadOnly::FromRectF at construction): the DOM area's object is
/// created on the first read through the Window store and kept, so later
/// reads answer the same object.
pub struct TimingRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    object: OnceCell<Rc<dyn ScriptNativeObject>>,
}

impl TimingRect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
            object: OnceCell::new(),
        }
    }
    /// The DOMRectReadOnly of this rect, `create` making it on first use.
    pub fn Object(
        &self,
        create: impl FnOnce(f64, f64, f64, f64) -> Rc<dyn ScriptNativeObject>,
    ) -> Rc<dyn ScriptNativeObject> {
        self.object
            .get_or_init(|| create(self.x, self.y, self.width, self.height))
            .clone()
    }
    fn Visit(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(object) = self.object.get() {
            visit(object.clone());
        }
    }
    /// DOMRectReadOnly::toJSON's members (the JSON of an attribution or
    /// element timing entry).
    pub fn JSONFields(&self) -> Vec<(String, f64)> {
        vec![
            ("x".into(), self.x),
            ("y".into(), self.y),
            ("width".into(), self.width),
            ("height".into(), self.height),
            ("top".into(), self.height.min(0.0) + self.y),
            ("right".into(), self.width.max(0.0) + self.x),
            ("bottom".into(), self.height.max(0.0) + self.y),
            ("left".into(), self.width.min(0.0) + self.x),
        ]
    }
}

/// LargestContentfulPaint's own members (largest_contentful_paint.h).
pub struct LargestContentfulPaintData {
    pub render_time: f64,
    pub load_time: f64,
    pub size: u64,
    pub id: String,
    pub url: String,
    /// The candidate's Element, when LargestContentfulPaint::element()
    /// exposed it (connected, not in a shadow tree, its Document active)
    /// as the Page reported the entry.
    pub element: Option<HostObjectRef>,
    pub paint_timing: DOMPaintTimingInfo,
}

/// LayoutShiftAttribution (layout_shift_attribution.h): a shifted node and
/// its visible rects before and after the shift, in the root frame's
/// coordinates. Not a PerformanceEntry: LayoutShift::sources holds it.
pub struct LayoutShiftAttribution {
    pub node: Option<HostObjectRef>,
    pub previous_rect: TimingRect,
    pub current_rect: TimingRect,
}

impl ScriptNativeObject for LayoutShiftAttribution {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "LayoutShiftAttribution"
    }
    // LayoutShiftAttribution::Trace traces its rects.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        self.previous_rect.Visit(visit);
        self.current_rect.Visit(visit);
    }
}

/// LayoutShift's own members (layout_shift.h).
pub struct LayoutShiftData {
    pub value: f64,
    pub had_recent_input: bool,
    pub last_input_time: f64,
    pub sources: Vec<Rc<LayoutShiftAttribution>>,
}

/// PerformanceLongTaskTiming's own members (performance_long_task_timing.h):
/// its TaskAttributionTiming entries.
pub struct LongTaskData {
    pub attribution: Vec<Rc<PerformanceEntry>>,
}

/// TaskAttributionTiming's own members (task_attribution_timing.h).
pub struct TaskAttributionData {
    pub container_type: String,
    pub container_src: String,
    pub container_id: String,
    pub container_name: String,
}

/// PerformanceElementTiming's own members (performance_element_timing.h).
pub struct ElementTimingData {
    pub render_time: f64,
    pub load_time: f64,
    pub intersection_rect: TimingRect,
    pub identifier: String,
    pub natural_width: u32,
    pub natural_height: u32,
    pub id: String,
    /// The Element as PerformanceElementTiming::element() exposed it when
    /// the Page reported the entry.
    pub element: Option<HostObjectRef>,
    pub url: String,
    pub paint_timing: DOMPaintTimingInfo,
}

/// The subclass data of an entry.
pub enum PerformanceEntryKind {
    /// PerformanceMark (performance_mark.h).
    Mark(UserTimingDetail),
    /// PerformanceMeasure (performance_measure.h).
    Measure(UserTimingDetail),
    /// PerformanceResourceTiming (performance_resource_timing.h).
    Resource(ResourceTimingData),
    /// PerformanceNavigationTiming (performance_navigation_timing.h), a
    /// PerformanceResourceTiming of initiatorType "navigation".
    Navigation(NavigationTimingData),
    /// PerformanceEventTiming of type "event".
    Event(EventTimingData),
    /// PerformanceEventTiming::CreateFirstInputTiming ("first-input").
    FirstInput(EventTimingData),
    /// PerformancePaintTiming ("first-paint" / "first-contentful-paint",
    /// performance_paint_timing.cc).
    Paint(DOMPaintTimingInfo),
    /// LargestContentfulPaint (largest_contentful_paint.cc).
    LargestContentfulPaint(LargestContentfulPaintData),
    /// LayoutShift (layout_shift.cc).
    LayoutShift(LayoutShiftData),
    /// PerformanceLongTaskTiming (performance_long_task_timing.cc).
    LongTask(LongTaskData),
    /// TaskAttributionTiming (task_attribution_timing.cc), only reachable
    /// through a long task's `attribution`.
    TaskAttribution(TaskAttributionData),
    /// PerformanceElementTiming (performance_element_timing.cc).
    Element(ElementTimingData),
    /// VisibilityStateEntry (visibility_state_entry.cc): its name is the
    /// page's visibility state.
    VisibilityState,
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
            PerformanceEntryKind::Resource(_) => kResource,
            PerformanceEntryKind::Navigation(_) => kNavigation,
            PerformanceEntryKind::Event(_) => kEvent,
            PerformanceEntryKind::FirstInput(_) => kFirstInput,
            PerformanceEntryKind::Paint(_) => kPaint,
            PerformanceEntryKind::LargestContentfulPaint(_) => kLargestContentfulPaint,
            PerformanceEntryKind::LayoutShift(_) => kLayoutShift,
            PerformanceEntryKind::LongTask(_) => kLongTask,
            PerformanceEntryKind::TaskAttribution(_) => kTaskAttribution,
            PerformanceEntryKind::Element(_) => kElement,
            PerformanceEntryKind::VisibilityState => kVisibilityState,
        }
    }
    /// PaintTimingMixin's DOMPaintTimingInfo of a paint, largest
    /// contentful paint or element timing entry.
    pub fn PaintTimingInfo(&self) -> Option<DOMPaintTimingInfo> {
        match &self.kind {
            PerformanceEntryKind::Paint(info) => Some(*info),
            PerformanceEntryKind::LargestContentfulPaint(data) => Some(data.paint_timing),
            PerformanceEntryKind::Element(data) => Some(data.paint_timing),
            _ => None,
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
            PerformanceEntryKind::Resource(_) => "PerformanceResourceTiming",
            PerformanceEntryKind::Navigation(_) => "PerformanceNavigationTiming",
            PerformanceEntryKind::Event(_) | PerformanceEntryKind::FirstInput(_) => {
                "PerformanceEventTiming"
            }
            PerformanceEntryKind::Paint(_) => "PerformancePaintTiming",
            PerformanceEntryKind::LargestContentfulPaint(_) => "LargestContentfulPaint",
            PerformanceEntryKind::LayoutShift(_) => "LayoutShift",
            PerformanceEntryKind::LongTask(_) => "PerformanceLongTaskTiming",
            PerformanceEntryKind::TaskAttribution(_) => "TaskAttributionTiming",
            PerformanceEntryKind::Element(_) => "PerformanceElementTiming",
            PerformanceEntryKind::VisibilityState => "VisibilityStateEntry",
        }
    }
    /// Whether the entry's wrapper implements generated interface
    /// `interface` (its own and the inherited ones: PerformanceEntry, and
    /// PerformanceResourceTiming for a PerformanceNavigationTiming).
    pub fn Implements(&self, interface: &str) -> bool {
        interface == "PerformanceEntry"
            || interface == self.InterfaceName()
            || (interface == "PerformanceResourceTiming"
                && matches!(self.kind, PerformanceEntryKind::Navigation(_)))
    }
    /// The PerformanceResourceTiming data of a resource entry.
    pub fn ResourceTiming(&self) -> Option<&ResourceTimingData> {
        match &self.kind {
            PerformanceEntryKind::Resource(data) => Some(data),
            _ => None,
        }
    }
    pub fn LargestContentfulPaint(&self) -> Option<&LargestContentfulPaintData> {
        match &self.kind {
            PerformanceEntryKind::LargestContentfulPaint(data) => Some(data),
            _ => None,
        }
    }
    pub fn LayoutShift(&self) -> Option<&LayoutShiftData> {
        match &self.kind {
            PerformanceEntryKind::LayoutShift(data) => Some(data),
            _ => None,
        }
    }
    pub fn LongTask(&self) -> Option<&LongTaskData> {
        match &self.kind {
            PerformanceEntryKind::LongTask(data) => Some(data),
            _ => None,
        }
    }
    pub fn TaskAttribution(&self) -> Option<&TaskAttributionData> {
        match &self.kind {
            PerformanceEntryKind::TaskAttribution(data) => Some(data),
            _ => None,
        }
    }
    pub fn ElementTiming(&self) -> Option<&ElementTimingData> {
        match &self.kind {
            PerformanceEntryKind::Element(data) => Some(data),
            _ => None,
        }
    }
    /// The PerformanceNavigationTiming data of a navigation entry.
    pub fn NavigationTiming(&self) -> Option<&NavigationTimingData> {
        match &self.kind {
            PerformanceEntryKind::Navigation(data) => Some(data),
            _ => None,
        }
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
    // LayoutShift::Trace (sources_), PerformanceLongTaskTiming::Trace
    // (attribution_) and PerformanceElementTiming's intersection rect.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        match &self.kind {
            PerformanceEntryKind::LayoutShift(data) => {
                for source in &data.sources {
                    visit(source.clone() as Rc<dyn ScriptNativeObject>);
                }
            }
            PerformanceEntryKind::LongTask(data) => {
                for attribution in &data.attribution {
                    visit(attribution.clone() as Rc<dyn ScriptNativeObject>);
                }
            }
            PerformanceEntryKind::Element(data) => data.intersection_rect.Visit(visit),
            _ => {}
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
