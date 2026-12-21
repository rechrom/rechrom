//! The generated Performance-family traits (idl/performance.idl,
//! performance_entry.idl, performance_mark.idl, performance_measure.idl,
//! performance_event_timing.idl, performance_observer.idl,
//! performance_observer_entry_list.idl and their dictionaries) over the
//! Window's [`PerformanceTimeline`] (Chromium core/timing at 6c1d401f).
//!
//! Routed by the facade (`dom_bindings/window_store/performance.rs`). The
//! receiver is a wrapper of the Window's store (the timeline itself for
//! Performance, an entry, an observer, an entry list; 0 for a constructor
//! or a static member). The members run in the
//! facade's script invocation ([CallWith=ScriptState]: User Timing details
//! are serialized and deserialized per world), with the Window's script
//! value conversion (`HistoryScriptValues`, the facade's
//! `webapi_fetch::script_value`).

use super::entry::{
    DOMPaintTimingInfo, LayoutShiftAttribution, PerformanceEntry, PerformanceEntryKind, TimingRect,
};
use super::event_counts::EventCounts;
use super::observer::{PerformanceObserver, PerformanceObserverDelivery, PerformanceObserverEntryList};
use super::resource_timing::{
    AppendResourceTimingJSON, EntryDuration, NavigationTimingValues, NavigationTimingValuesOf,
    ResourceTimingValues, ResourceTimingValuesOf,
};
use super::timeline::{
    MarkOrTime, ObserveOptions, PerformanceError, PerformanceTimeline, PerformanceTimingAttributes,
};
use super::WindowPerformanceTiming;
use crate::history::HistoryScriptValues;
use crate::idl;
use interaction::script::{
    ScriptInvocation, ScriptNativeObject, Value,
};
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptFunction};
use std::{any::Any, rc::Rc};
use webapi_bindings::idl::{
    DOMString, FromIDLValue, IDLContext, IDLException, IDLOperation, IDLResult, ScriptException,
};

/// The Window's wrapper store as the Performance family sees it (Blink's
/// DOMDataStore: one wrapper per ScriptWrappable). The facade implements
/// it over the Window store it lends the fetch area.
pub trait PerformanceWrapperStore {
    /// The wrapper id of `object`, binding a new one if it has none.
    fn EnsureObject(&self, object: Rc<dyn ScriptNativeObject>) -> u64;
    /// The native object bound to the wrapper `id`.
    fn ScriptObject(&self, id: u64) -> Option<Rc<dyn ScriptNativeObject>>;
    /// Publish `object`'s trace edges (a retained callback, deserialized
    /// details, queued entries).
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>);
    /// The wrapper of `object` as a value of the store's namespace (a
    /// callback argument outside any host call).
    fn WrapValue(&self, object: Rc<dyn ScriptNativeObject>) -> HostValue;
    /// DOMRectReadOnly::FromRectF: a new DOMRectReadOnly native of the DOM
    /// area (geometry), for the store to wrap.
    fn CreateDOMRectReadOnly(&self, x: f64, y: f64, width: f64, height: f64) -> Rc<dyn ScriptNativeObject>;
}

/// The generated interfaces this module binds.
pub const PERFORMANCE_INTERFACES: [&str; 18] = [
    "Performance",
    "PerformanceEntry",
    "PerformanceMark",
    "PerformanceMeasure",
    "PerformanceEventTiming",
    "PerformanceResourceTiming",
    "PerformanceNavigationTiming",
    "PerformanceObserver",
    "PerformanceObserverEntryList",
    "PerformancePaintTiming",
    "LargestContentfulPaint",
    "LayoutShift",
    "LayoutShiftAttribution",
    "PerformanceLongTaskTiming",
    "TaskAttributionTiming",
    "PerformanceElementTiming",
    "VisibilityStateEntry",
    "EventCounts",
];

/// Whether the native object of a Window store wrapper implements the
/// generated interface `interface` (Blink's WrapperTypeInfo check).
pub fn PerformanceImplements(object: &Rc<dyn ScriptNativeObject>, interface: &str) -> bool {
    let any: &dyn Any = object.AsAny();
    if let Some(entry) = any.downcast_ref::<PerformanceEntry>() {
        return entry.Implements(interface);
    }
    match interface {
        "Performance" => any.is::<PerformanceTimeline>(),
        "PerformanceObserver" => any.is::<PerformanceObserver>(),
        "PerformanceObserverEntryList" => any.is::<PerformanceObserverEntryList>(),
        "LayoutShiftAttribution" => any.is::<LayoutShiftAttribution>(),
        "EventCounts" => any.is::<EventCounts>(),
        _ => false,
    }
}

/// The most derived generated interface declaring operation `member` of
/// `object` (PerformanceEventTiming, PerformanceResourceTiming,
/// PerformanceNavigationTiming and PerformanceEntry each declare toJSON;
/// marks and measures inherit PerformanceEntry's).
pub fn PerformanceOperationInterface(
    object: &Rc<dyn ScriptNativeObject>,
    member: &str,
) -> Option<&'static str> {
    let any: &dyn Any = object.AsAny();
    let interface = if let Some(entry) = any.downcast_ref::<PerformanceEntry>() {
        match entry.InterfaceName() {
            own @ ("PerformanceEventTiming"
            | "PerformanceResourceTiming"
            | "PerformanceNavigationTiming"
            | "PerformancePaintTiming"
            | "LargestContentfulPaint"
            | "LayoutShift"
            | "PerformanceLongTaskTiming"
            | "TaskAttributionTiming"
            | "PerformanceElementTiming")
                if member == "toJSON" =>
            {
                own
            }
            _ => "PerformanceEntry",
        }
    } else if any.is::<EventCounts>() {
        // An iterable's step (`__idlIterate`) is no declared member: it runs
        // on the interface that declares the iterable.
        if member == "__idlIterate" {
            return Some("EventCounts");
        }
        "EventCounts"
    } else if any.is::<LayoutShiftAttribution>() {
        "LayoutShiftAttribution"
    } else if any.is::<PerformanceTimeline>() {
        "Performance"
    } else if any.is::<PerformanceObserver>() {
        "PerformanceObserver"
    } else if any.is::<PerformanceObserverEntryList>() {
        "PerformanceObserverEntryList"
    } else {
        return None;
    };
    // Inherited members (EventTarget's on Performance) belong to their own
    // interface's bindings.
    crate::idl::INTERFACES
        .iter()
        .find(|entry| entry.name == interface)
        .and_then(|entry| entry.Member(member))
        .map(|_| interface)
}

/// The receiver of one generated Performance-family member.
pub struct PerformanceBinding<'a> {
    pub timing: &'a WindowPerformanceTiming,
    pub timeline: &'a PerformanceTimeline,
    pub store: &'a dyn PerformanceWrapperStore,
    pub invocation: &'a dyn ScriptInvocation,
    pub values: &'a dyn HistoryScriptValues,
    /// The Window's PerformanceTiming named attributes (measure() with a
    /// PerformanceTiming attribute name).
    pub timing_attributes: Option<&'a dyn PerformanceTimingAttributes>,
    /// The wrapper of the receiving entry / observer / entry list (0 for
    /// Performance itself and for constructors).
    pub receiver: u64,
}

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

impl PerformanceBinding<'_> {
    fn Raise(&self, error: PerformanceError) -> IDLException {
        match error {
            PerformanceError::TypeError(message) => IDLException::TypeError(message),
            PerformanceError::DOMException(name, message) => IDLException::DOM(name, message),
            PerformanceError::Script(value) => IDLException::Script(ScriptException {
                thrown: Some(self.values.Host(&value)),
                exception: None,
            }),
        }
    }
    fn Native<T: Any>(&self) -> IDLResult<Rc<T>> {
        let object: Rc<dyn Any> = self.store.ScriptObject(self.receiver).ok_or_else(Illegal)?;
        object.downcast::<T>().map_err(|_| Illegal())
    }
    fn Wrap(&self, object: Rc<dyn ScriptNativeObject>) -> HostObjectRef {
        HostObjectRef {
            id: self.store.EnsureObject(object),
        }
    }
    fn WrapEntries(&self, entries: Vec<Rc<PerformanceEntry>>) -> Vec<HostObjectRef> {
        entries
            .into_iter()
            .map(|entry| self.Wrap(entry as Rc<dyn ScriptNativeObject>))
            .collect()
    }
    /// A present `any` detail (an absent member, or undefined, is none:
    /// PerformanceMarkOptions::hasDetail, ScriptValue::IsEmpty).
    fn Detail(&self, detail: Option<HostValue>) -> Option<Value> {
        match detail {
            None | Some(HostValue::Undefined(_)) => None,
            Some(detail) => Some(self.values.Value(detail)),
        }
    }
    fn UserTimingDetail(&self) -> IDLResult<HostValue> {
        let entry = self.Native::<PerformanceEntry>()?;
        let detail = entry.UserTimingDetail().ok_or_else(Illegal)?;
        let value = detail
            .Detail(self.invocation)
            .map_err(|error| self.Raise(PerformanceError::Script(error)))?;
        // The deserialized detail is cached per world and traced.
        self.store.Trace(entry.clone() as Rc<dyn ScriptNativeObject>);
        Ok(self.values.Host(&value))
    }
    /// PerformanceEntry::BuildJSONValue (performance_entry.cc:174-189;
    /// NavigationId is a disabled runtime feature),
    /// PerformanceEventTiming::BuildJSONValue (performance_event_timing.cc:
    /// 204-213) and PerformanceResourceTiming /
    /// PerformanceNavigationTiming::BuildJSONValue
    /// (`resource_timing::AppendResourceTimingJSON`).
    fn EntryJSON(&self, entry: &Rc<PerformanceEntry>) -> HostValue {
        let mut fields = vec![
            ("name".to_string(), HostValue::String(entry.name().into())),
            ("entryType".to_string(), HostValue::String(entry.entryType().into())),
            ("startTime".to_string(), HostValue::Number(entry.startTime())),
            (
                "duration".to_string(),
                HostValue::Number(EntryDuration(entry, self.timing_attributes)),
            ),
        ];
        if let Some(timing) = entry.EventTiming() {
            fields.push(("interactionId".into(), HostValue::Number(timing.interaction_id as f64)));
            fields.push(("processingStart".into(), HostValue::Number(timing.processing_start)));
            fields.push(("processingEnd".into(), HostValue::Number(timing.processing_end)));
            fields.push(("cancelable".into(), HostValue::Boolean(timing.cancelable)));
        }
        AppendResourceTimingJSON(entry, self.timing_attributes, &mut fields);
        self.AppendTimingEntryJSON(entry, &mut fields);
        HostValue::Record(fields)
    }
    /// The BuildJSONValue members of the paint, LCP, layout shift, long
    /// task, task attribution and element timing entries
    /// (largest_contentful_paint.cc:46-53, layout_shift.cc:43-51,
    /// performance_long_task_timing.cc, task_attribution_timing.cc,
    /// performance_element_timing.cc): their objects (sources,
    /// attribution, intersectionRect) are the entry's own wrappers.
    fn AppendTimingEntryJSON(&self, entry: &Rc<PerformanceEntry>, fields: &mut Vec<(String, HostValue)>) {
        let number = |name: &str, value: f64| (name.to_string(), HostValue::Number(value));
        let string = |name: &str, value: &str| (name.to_string(), HostValue::String(value.into()));
        match entry.Kind() {
            PerformanceEntryKind::LargestContentfulPaint(data) => {
                fields.push(number("size", data.size as f64));
                fields.push(number("renderTime", data.render_time));
                fields.push(number("loadTime", data.load_time));
                fields.push(string("id", &data.id));
                fields.push(string("url", &data.url));
            }
            PerformanceEntryKind::LayoutShift(data) => {
                fields.push(number("value", data.value));
                fields.push(("hadRecentInput".into(), HostValue::Boolean(data.had_recent_input)));
                fields.push(number("lastInputTime", data.last_input_time));
                let sources = data
                    .sources
                    .iter()
                    .map(|source| self.store.WrapValue(source.clone() as Rc<dyn ScriptNativeObject>))
                    .collect();
                fields.push(("sources".into(), HostValue::Array(sources)));
                self.store.Trace(entry.clone() as Rc<dyn ScriptNativeObject>);
            }
            PerformanceEntryKind::LongTask(data) => {
                let attribution = data
                    .attribution
                    .iter()
                    .map(|item| self.store.WrapValue(item.clone() as Rc<dyn ScriptNativeObject>))
                    .collect();
                fields.push(("attribution".into(), HostValue::Array(attribution)));
                self.store.Trace(entry.clone() as Rc<dyn ScriptNativeObject>);
            }
            PerformanceEntryKind::TaskAttribution(data) => {
                fields.push(string("containerType", &data.container_type));
                fields.push(string("containerSrc", &data.container_src));
                fields.push(string("containerId", &data.container_id));
                fields.push(string("containerName", &data.container_name));
            }
            PerformanceEntryKind::Element(data) => {
                fields.push(number("renderTime", data.render_time));
                fields.push(number("loadTime", data.load_time));
                let rect = self.RectObject(&data.intersection_rect);
                fields.push(("intersectionRect".into(), self.store.WrapValue(rect)));
                self.store.Trace(entry.clone() as Rc<dyn ScriptNativeObject>);
                fields.push(string("identifier", &data.identifier));
                fields.push(number("naturalWidth", data.natural_width as f64));
                fields.push(number("naturalHeight", data.natural_height as f64));
                fields.push(string("id", &data.id));
                fields.push(string("url", &data.url));
            }
            _ => {}
        }
    }
    /// The DOMRectReadOnly native of `rect` (created once).
    fn RectObject(&self, rect: &TimingRect) -> Rc<dyn ScriptNativeObject> {
        rect.Object(|x, y, width, height| self.store.CreateDOMRectReadOnly(x, y, width, height))
    }
    /// The wrapper of `rect`'s DOMRectReadOnly, its owner `owner` traced
    /// (the owner keeps the rect).
    fn WrapRect(&self, owner: Rc<dyn ScriptNativeObject>, rect: &TimingRect) -> HostObjectRef {
        let object = self.RectObject(rect);
        let wrapper = self.Wrap(object);
        self.store.Trace(owner);
        wrapper
    }
    /// PaintTimingMixin's DOMPaintTimingInfo of the receiving entry.
    fn PaintTiming<R>(&self, read: impl FnOnce(DOMPaintTimingInfo) -> R) -> IDLResult<R> {
        let entry = self.Native::<PerformanceEntry>()?;
        let info = entry.PaintTimingInfo().ok_or_else(Illegal)?;
        Ok(read(info))
    }
    fn Entry(&self) -> IDLResult<Rc<PerformanceEntry>> {
        self.Native::<PerformanceEntry>()
    }
    /// The Window's WindowPerformance event count of `name`
    /// (EventCounts' value of a key).
    fn EventCount(&self, name: &str) -> u64 {
        self.timing
            .ExistingEventTimingSource()
            .map_or(0, |performance| performance.EventCount(name))
    }
    /// The PerformanceResourceTiming members of the receiving entry.
    fn Resource<R>(&self, read: impl FnOnce(ResourceTimingValues) -> R) -> IDLResult<R> {
        let entry = self.Native::<PerformanceEntry>()?;
        let values = ResourceTimingValuesOf(&entry, self.timing_attributes).ok_or_else(Illegal)?;
        Ok(read(values))
    }
    /// The PerformanceNavigationTiming members of the receiving entry.
    fn Navigation<R>(&self, read: impl FnOnce(NavigationTimingValues) -> R) -> IDLResult<R> {
        let entry = self.Native::<PerformanceEntry>()?;
        let values =
            NavigationTimingValuesOf(&entry, self.timing_attributes).ok_or_else(Illegal)?;
        Ok(read(values))
    }
    fn Event<R>(&self, read: impl FnOnce(&super::entry::EventTimingData) -> R) -> IDLResult<R> {
        let entry = self.Native::<PerformanceEntry>()?;
        let timing = entry.EventTiming().ok_or_else(Illegal)?;
        Ok(read(timing))
    }
    /// A `(DOMString or DOMHighResTimeStamp)` member of
    /// PerformanceMeasureOptions as converted by the bootstrap.
    fn MarkOrTime(value: Option<HostValue>) -> IDLResult<Option<MarkOrTime>> {
        let context = IDLContext {
            interface: "Performance",
            member: "measure",
            operation: IDLOperation::Call,
            argument: 2,
            type_name: "(DOMString or DOMHighResTimeStamp)",
        };
        Ok(match value {
            None | Some(HostValue::Undefined(_)) => None,
            Some(HostValue::Number(time)) => Some(MarkOrTime::Time(time)),
            Some(value) => Some(MarkOrTime::Mark(DOMString::FromIDLValue(&value, &context)?.ToText())),
        })
    }
}

// cpp: third_party/blink/renderer/core/timing/performance.cc
// Performance::now (performance.cc:1354-1356) is not a generated member:
// the Window bootstrap installs the realm global host's native number
// operation (`__performanceNow`, V8Performance::NowOperationCallback with no
// host dispatch) as Performance.prototype.now.
impl idl::PerformanceImpl for PerformanceBinding<'_> {
    /// Performance::timeOrigin (performance.cc:350-357).
    fn timeOrigin(&self) -> IDLResult<f64> {
        Ok(self.timing.TimeOrigin())
    }
    /// WindowPerformance::eventCounts (window_performance.cc:1655-1660,
    /// [SameObject]): the timeline's one EventCounts, traced by the
    /// Performance (Performance::Trace).
    fn eventCounts(&self) -> IDLResult<HostObjectRef> {
        let counts = self.timeline.EventCounts();
        let wrapper = self.Wrap(counts as Rc<dyn ScriptNativeObject>);
        Ok(wrapper)
    }
    fn getEntries(&mut self) -> IDLResult<Vec<HostObjectRef>> {
        Ok(self.WrapEntries(self.timeline.GetEntriesForCurrentFrame(None)))
    }
    fn getEntriesByType(&mut self, entryType: DOMString) -> IDLResult<Vec<HostObjectRef>> {
        let entries = self
            .timeline
            .GetEntriesByTypeForCurrentFrame(&entryType.ToText(), None);
        Ok(self.WrapEntries(entries))
    }
    fn getEntriesByName(
        &mut self,
        name: DOMString,
        entryType: Option<DOMString>,
    ) -> IDLResult<Vec<HostObjectRef>> {
        let entry_type = entryType.map(|t| t.ToText());
        let entries = self
            .timeline
            .GetEntriesByName(&name.ToText(), entry_type.as_deref());
        Ok(self.WrapEntries(entries))
    }
    fn clearResourceTimings(&mut self) -> IDLResult<()> {
        self.timeline.ClearResourceTimings();
        Ok(())
    }
    fn setResourceTimingBufferSize(&mut self, maxSize: u32) -> IDLResult<()> {
        self.timeline.SetResourceTimingBufferSize(maxSize);
        Ok(())
    }
    /// Performance::mark (performance.cc:882-1026).
    fn mark(
        &mut self,
        markName: DOMString,
        markOptions: idl::PerformanceMarkOptions,
    ) -> IDLResult<HostObjectRef> {
        let detail = self.Detail(markOptions.detail);
        let entry = self
            .timeline
            .Mark(
                self.invocation,
                markName.ToText(),
                markOptions.startTime,
                detail,
                self.timing.Now(),
            )
            .map_err(|error| self.Raise(error))?;
        Ok(self.Wrap(entry))
    }
    fn clearMarks(&mut self, markName: Option<DOMString>) -> IDLResult<()> {
        let name = markName.map(|n| n.ToText());
        self.timeline.ClearMarks(name.as_deref());
        Ok(())
    }
    /// Performance::measure -> MeasureInternal (performance.cc:1079-1186):
    /// a non-empty PerformanceMeasureOptions excludes `endMark` and needs
    /// `start` or `end` but not all of start / duration / end; a string is
    /// the start mark.
    fn measure(
        &mut self,
        measureName: DOMString,
        startOrMeasureOptions: HostValue,
        endMark: Option<DOMString>,
    ) -> IDLResult<HostObjectRef> {
        let name = measureName.ToText();
        let now = self.timing.Now();
        let context = IDLContext {
            interface: "Performance",
            member: "measure",
            operation: IDLOperation::Call,
            argument: 2,
            type_name: "PerformanceMeasureOptions",
        };
        let result = match startOrMeasureOptions {
            HostValue::Record(_) => {
                let options =
                    idl::PerformanceMeasureOptions::FromIDLValue(&startOrMeasureOptions, &context)?;
                let empty = options.detail.is_none()
                    && options.start.is_none()
                    && options.duration.is_none()
                    && options.end.is_none();
                if empty {
                    let end = endMark.map(|mark| MarkOrTime::Mark(mark.ToText()));
                    self.timeline.Measure(
                        self.invocation,
                        name,
                        None,
                        None,
                        end,
                        None,
                        now,
                        self.timing_attributes,
                    )
                } else {
                    if endMark.is_some() {
                        return Err(IDLException::TypeError(
                            "If a non-empty PerformanceMeasureOptions object was passed, |end_mark| must not be passed.".into(),
                        ));
                    }
                    let start = Self::MarkOrTime(options.start)?;
                    let end = Self::MarkOrTime(options.end)?;
                    if start.is_none() && end.is_none() {
                        return Err(IDLException::TypeError(
                            "If a non-empty PerformanceMeasureOptions object was passed, at least one of its 'start' or 'end' properties must be present.".into(),
                        ));
                    }
                    if start.is_some() && options.duration.is_some() && end.is_some() {
                        return Err(IDLException::TypeError(
                            "If a non-empty PerformanceMeasureOptions object was passed, it must not have all of its 'start', 'duration', and 'end' properties defined".into(),
                        ));
                    }
                    let detail = self.Detail(options.detail);
                    self.timeline.Measure(
                        self.invocation,
                        name,
                        start,
                        options.duration,
                        end,
                        detail,
                        now,
                        self.timing_attributes,
                    )
                }
            }
            other => {
                let start = match other {
                    HostValue::Undefined(_) | HostValue::Null(_) => None,
                    value => Some(MarkOrTime::Mark(DOMString::FromIDLValue(&value, &context)?.ToText())),
                };
                let end = endMark.map(|mark| MarkOrTime::Mark(mark.ToText()));
                self.timeline.Measure(
                    self.invocation,
                    name,
                    start,
                    None,
                    end,
                    None,
                    now,
                    self.timing_attributes,
                )
            }
        };
        let entry = result.map_err(|error| self.Raise(error))?;
        Ok(self.Wrap(entry))
    }
    fn clearMeasures(&mut self, measureName: Option<DOMString>) -> IDLResult<()> {
        let name = measureName.map(|n| n.ToText());
        self.timeline.ClearMeasures(name.as_deref());
        Ok(())
    }
    /// Performance::BuildJSONValue (performance.cc:1393-1396) and
    /// WindowPerformance::BuildJSONValue (window_performance.cc:490-494):
    /// the Window-owned PerformanceTiming and PerformanceNavigation objects.
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let window_owned = |id| HostValue::Object(HostObjectRef { id });
        Ok(HostValue::Record(vec![
            ("timeOrigin".into(), HostValue::Number(self.timing.TimeOrigin())),
            (
                "timing".into(),
                window_owned(crate::window_objects::PERFORMANCE_TIMING),
            ),
            (
                "navigation".into(),
                window_owned(crate::window_objects::PERFORMANCE_NAVIGATION),
            ),
        ]))
    }
}

// cpp: third_party/blink/renderer/core/timing/performance_entry.cc
impl idl::PerformanceEntryImpl for PerformanceBinding<'_> {
    fn name(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Native::<PerformanceEntry>()?.name().into()))
    }
    fn entryType(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Native::<PerformanceEntry>()?.entryType().into()))
    }
    fn startTime(&self) -> IDLResult<f64> {
        Ok(self.Native::<PerformanceEntry>()?.startTime())
    }
    /// PerformanceEntry::duration, overridden by PerformanceNavigationTiming
    /// (performance_navigation_timing.cc:275-277).
    fn duration(&self) -> IDLResult<f64> {
        let entry = self.Native::<PerformanceEntry>()?;
        Ok(EntryDuration(&entry, self.timing_attributes))
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let entry = self.Native::<PerformanceEntry>()?;
        Ok(self.EntryJSON(&entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/performance_mark.cc
impl idl::PerformanceMarkImpl for PerformanceBinding<'_> {
    /// PerformanceMark::detail (performance_mark.cc:126-139).
    fn detail(&self) -> IDLResult<HostValue> {
        self.UserTimingDetail()
    }
    /// `new PerformanceMark(name, options)`: PerformanceMark::Create
    /// (performance_mark.cc:39-104), not added to the timeline.
    fn Constructor(
        &mut self,
        markName: DOMString,
        markOptions: idl::PerformanceMarkOptions,
    ) -> IDLResult<HostObjectRef> {
        let detail = self.Detail(markOptions.detail);
        let entry = self
            .timeline
            .CreateMark(
                self.invocation,
                markName.ToText(),
                markOptions.startTime,
                detail,
                self.timing.Now(),
            )
            .map_err(|error| self.Raise(error))?;
        Ok(self.Wrap(entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/performance_measure.cc
impl idl::PerformanceMeasureImpl for PerformanceBinding<'_> {
    /// PerformanceMeasure::detail (performance_measure.cc:55-68).
    fn detail(&self) -> IDLResult<HostValue> {
        self.UserTimingDetail()
    }
}

// cpp: third_party/blink/renderer/core/timing/performance_event_timing.cc
impl idl::PerformanceEventTimingImpl for PerformanceBinding<'_> {
    fn processingStart(&self) -> IDLResult<f64> {
        self.Event(|timing| timing.processing_start)
    }
    fn processingEnd(&self) -> IDLResult<f64> {
        self.Event(|timing| timing.processing_end)
    }
    fn cancelable(&self) -> IDLResult<bool> {
        self.Event(|timing| timing.cancelable)
    }
    /// PerformanceEventTiming::target (performance_event_timing.cc): the
    /// target when Performance::CanExposeNode holds, else null. The record
    /// carries the target that was exposable when it was reported.
    fn target(&self) -> IDLResult<Option<HostObjectRef>> {
        self.Event(|timing| timing.target)
    }
    fn interactionId(&self) -> IDLResult<u64> {
        self.Event(|timing| timing.interaction_id)
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let entry = self.Native::<PerformanceEntry>()?;
        Ok(self.EntryJSON(&entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/performance_resource_timing.cc
// (the member values: `resource_timing::ResourceTimingValuesOf`).
impl idl::PerformanceResourceTimingImpl for PerformanceBinding<'_> {
    fn initiatorType(&self) -> IDLResult<DOMString> {
        self.Resource(|r| DOMString::Text(r.initiator_type))
    }
    fn nextHopProtocol(&self) -> IDLResult<DOMString> {
        self.Resource(|r| DOMString::Text(r.next_hop_protocol))
    }
    fn deliveryType(&self) -> IDLResult<DOMString> {
        self.Resource(|r| DOMString::Text(r.delivery_type))
    }
    fn workerStart(&self) -> IDLResult<f64> {
        self.Resource(|r| r.worker_start)
    }
    fn redirectStart(&self) -> IDLResult<f64> {
        self.Resource(|r| r.redirect_start)
    }
    fn redirectEnd(&self) -> IDLResult<f64> {
        self.Resource(|r| r.redirect_end)
    }
    fn fetchStart(&self) -> IDLResult<f64> {
        self.Resource(|r| r.fetch_start)
    }
    fn domainLookupStart(&self) -> IDLResult<f64> {
        self.Resource(|r| r.domain_lookup_start)
    }
    fn domainLookupEnd(&self) -> IDLResult<f64> {
        self.Resource(|r| r.domain_lookup_end)
    }
    fn connectStart(&self) -> IDLResult<f64> {
        self.Resource(|r| r.connect_start)
    }
    fn connectEnd(&self) -> IDLResult<f64> {
        self.Resource(|r| r.connect_end)
    }
    fn secureConnectionStart(&self) -> IDLResult<f64> {
        self.Resource(|r| r.secure_connection_start)
    }
    fn requestStart(&self) -> IDLResult<f64> {
        self.Resource(|r| r.request_start)
    }
    fn responseStart(&self) -> IDLResult<f64> {
        self.Resource(|r| r.response_start)
    }
    fn responseEnd(&self) -> IDLResult<f64> {
        self.Resource(|r| r.response_end)
    }
    fn transferSize(&self) -> IDLResult<u64> {
        self.Resource(|r| r.transfer_size)
    }
    fn encodedBodySize(&self) -> IDLResult<u64> {
        self.Resource(|r| r.encoded_body_size)
    }
    fn decodedBodySize(&self) -> IDLResult<u64> {
        self.Resource(|r| r.decoded_body_size)
    }
    /// No Server-Timing entries (PerformanceServerTiming is not bound).
    fn serverTiming(&self) -> IDLResult<Vec<HostObjectRef>> {
        self.Resource(|_| Vec::new())
    }
    fn renderBlockingStatus(&self) -> IDLResult<idl::RenderBlockingStatusType> {
        self.Resource(|r| {
            if r.render_blocking {
                idl::RenderBlockingStatusType::Blocking
            } else {
                idl::RenderBlockingStatusType::NonBlocking
            }
        })
    }
    /// The IDL type is `short`; Blink returns the uint16_t status
    /// (performance_resource_timing.cc:197-199).
    fn responseStatus(&self) -> IDLResult<i16> {
        self.Resource(|r| r.response_status as i16)
    }
    fn contentType(&self) -> IDLResult<DOMString> {
        self.Resource(|r| DOMString::Text(r.content_type))
    }
    fn contentEncoding(&self) -> IDLResult<DOMString> {
        self.Resource(|r| DOMString::Text(r.content_encoding))
    }
    fn finalResponseHeadersStart(&self) -> IDLResult<f64> {
        self.Resource(|r| r.final_response_headers_start)
    }
    fn firstInterimResponseStart(&self) -> IDLResult<f64> {
        self.Resource(|r| r.first_interim_response_start)
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let entry = self.Native::<PerformanceEntry>()?;
        Ok(self.EntryJSON(&entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/performance_navigation_timing.cc
// (the member values: `resource_timing::NavigationTimingValuesOf`).
impl idl::PerformanceNavigationTimingImpl for PerformanceBinding<'_> {
    fn unloadEventStart(&self) -> IDLResult<f64> {
        self.Navigation(|n| n.unload_event_start)
    }
    fn unloadEventEnd(&self) -> IDLResult<f64> {
        self.Navigation(|n| n.unload_event_end)
    }
    fn domInteractive(&self) -> IDLResult<f64> {
        self.Navigation(|n| n.dom_interactive)
    }
    fn domContentLoadedEventStart(&self) -> IDLResult<f64> {
        self.Navigation(|n| n.dom_content_loaded_event_start)
    }
    fn domContentLoadedEventEnd(&self) -> IDLResult<f64> {
        self.Navigation(|n| n.dom_content_loaded_event_end)
    }
    fn domComplete(&self) -> IDLResult<f64> {
        self.Navigation(|n| n.dom_complete)
    }
    fn loadEventStart(&self) -> IDLResult<f64> {
        self.Navigation(|n| n.load_event_start)
    }
    fn loadEventEnd(&self) -> IDLResult<f64> {
        self.Navigation(|n| n.load_event_end)
    }
    /// PerformanceNavigationTiming::type (performance_navigation_timing.cc:
    /// 221-223).
    fn r#type(&self) -> IDLResult<idl::NavigationTimingType> {
        self.Navigation(|n| match n.navigation_type {
            "reload" => idl::NavigationTimingType::Reload,
            "back_forward" => idl::NavigationTimingType::BackForward,
            _ => idl::NavigationTimingType::Navigate,
        })
    }
    fn redirectCount(&self) -> IDLResult<u16> {
        self.Navigation(|n| n.redirect_count)
    }
    fn criticalCHRestart(&self) -> IDLResult<f64> {
        self.Navigation(|n| n.critical_ch_restart)
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let entry = self.Native::<PerformanceEntry>()?;
        Ok(self.EntryJSON(&entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/performance_observer.cc
impl idl::PerformanceObserverImpl for PerformanceBinding<'_> {
    /// PerformanceObserver::Create for a Window (performance_observer.cc:
    /// 34-55).
    fn Constructor(&mut self, callback: JavaScriptFunction) -> IDLResult<HostObjectRef> {
        let observer =
            PerformanceObserver::new(self.values.Value(HostValue::JavaScriptFunction(callback)));
        let wrapper = self.Wrap(observer.clone() as Rc<dyn ScriptNativeObject>);
        self.store.Trace(observer as Rc<dyn ScriptNativeObject>);
        Ok(wrapper)
    }
    fn observe(&mut self, options: idl::PerformanceObserverInit) -> IDLResult<()> {
        let observer = self.Native::<PerformanceObserver>()?;
        let init = ObserveOptions {
            entry_types: options
                .entryTypes
                .map(|types| types.iter().map(DOMString::ToText).collect()),
            entry_type: options.r#type.map(|t| t.ToText()),
            buffered: options.buffered,
            duration_threshold: options.durationThreshold,
        };
        self.timeline
            .Observe(&observer, init)
            .map_err(|error| self.Raise(error))?;
        self.store.Trace(observer as Rc<dyn ScriptNativeObject>);
        Ok(())
    }
    fn disconnect(&mut self) -> IDLResult<()> {
        let observer = self.Native::<PerformanceObserver>()?;
        self.timeline.Disconnect(&observer);
        self.store.Trace(observer as Rc<dyn ScriptNativeObject>);
        Ok(())
    }
    fn takeRecords(&mut self) -> IDLResult<Vec<HostObjectRef>> {
        let observer = self.Native::<PerformanceObserver>()?;
        let records = observer.TakeRecords();
        self.store.Trace(observer as Rc<dyn ScriptNativeObject>);
        Ok(self.WrapEntries(records))
    }
    /// The static supportedEntryTypes ([SameObject]: the facade caches the
    /// frozen array per world).
    fn supportedEntryTypes(&self) -> IDLResult<Vec<DOMString>> {
        Ok(PerformanceTimeline::SupportedEntryTypes()
            .into_iter()
            .map(|name| DOMString::Text(name.into()))
            .collect())
    }
}

// cpp: third_party/blink/renderer/core/timing/
//      performance_observer_entry_list.cc
impl idl::PerformanceObserverEntryListImpl for PerformanceBinding<'_> {
    fn getEntries(&mut self) -> IDLResult<Vec<HostObjectRef>> {
        let list = self.Native::<PerformanceObserverEntryList>()?;
        Ok(self.WrapEntries(list.getEntries()))
    }
    fn getEntriesByType(&mut self, entryType: DOMString) -> IDLResult<Vec<HostObjectRef>> {
        let list = self.Native::<PerformanceObserverEntryList>()?;
        Ok(self.WrapEntries(list.getEntriesByType(&entryType.ToText())))
    }
    fn getEntriesByName(
        &mut self,
        name: DOMString,
        entryType: Option<DOMString>,
    ) -> IDLResult<Vec<HostObjectRef>> {
        let list = self.Native::<PerformanceObserverEntryList>()?;
        let entry_type = entryType.map(|t| t.ToText());
        Ok(self.WrapEntries(list.getEntriesByName(&name.ToText(), entry_type.as_deref())))
    }
}

// cpp: third_party/blink/renderer/core/timing/performance_paint_timing.cc
// (PaintTimingMixin: paint_timing_mixin.cc).
impl idl::PerformancePaintTimingImpl for PerformanceBinding<'_> {
    fn paintTime(&self) -> IDLResult<f64> {
        self.PaintTiming(|info| info.paint_time)
    }
    fn presentationTime(&self) -> IDLResult<Option<f64>> {
        self.PaintTiming(|info| info.presentation_time)
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let entry = self.Entry()?;
        Ok(self.EntryJSON(&entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/largest_contentful_paint.cc
impl idl::LargestContentfulPaintImpl for PerformanceBinding<'_> {
    fn renderTime(&self) -> IDLResult<f64> {
        Ok(self.Entry()?.LargestContentfulPaint().ok_or_else(Illegal)?.render_time)
    }
    fn loadTime(&self) -> IDLResult<f64> {
        Ok(self.Entry()?.LargestContentfulPaint().ok_or_else(Illegal)?.load_time)
    }
    fn size(&self) -> IDLResult<u64> {
        Ok(self.Entry()?.LargestContentfulPaint().ok_or_else(Illegal)?.size)
    }
    fn id(&self) -> IDLResult<DOMString> {
        let entry = self.Entry()?;
        let data = entry.LargestContentfulPaint().ok_or_else(Illegal)?;
        Ok(DOMString::Text(data.id.clone()))
    }
    fn url(&self) -> IDLResult<DOMString> {
        let entry = self.Entry()?;
        let data = entry.LargestContentfulPaint().ok_or_else(Illegal)?;
        Ok(DOMString::Text(data.url.clone()))
    }
    /// LargestContentfulPaint::element (largest_contentful_paint.cc:33-44):
    /// the element the Page found exposable when it reported the entry.
    fn element(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Entry()?.LargestContentfulPaint().ok_or_else(Illegal)?.element)
    }
    fn paintTime(&self) -> IDLResult<f64> {
        self.PaintTiming(|info| info.paint_time)
    }
    fn presentationTime(&self) -> IDLResult<Option<f64>> {
        self.PaintTiming(|info| info.presentation_time)
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let entry = self.Entry()?;
        Ok(self.EntryJSON(&entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/layout_shift.cc
impl idl::LayoutShiftImpl for PerformanceBinding<'_> {
    fn value(&self) -> IDLResult<f64> {
        Ok(self.Entry()?.LayoutShift().ok_or_else(Illegal)?.value)
    }
    fn hadRecentInput(&self) -> IDLResult<bool> {
        Ok(self.Entry()?.LayoutShift().ok_or_else(Illegal)?.had_recent_input)
    }
    fn lastInputTime(&self) -> IDLResult<f64> {
        Ok(self.Entry()?.LayoutShift().ok_or_else(Illegal)?.last_input_time)
    }
    /// LayoutShift::sources: the entry's LayoutShiftAttributions, traced by
    /// the entry (LayoutShift::Trace).
    fn sources(&self) -> IDLResult<Vec<HostObjectRef>> {
        let entry = self.Entry()?;
        let data = entry.LayoutShift().ok_or_else(Illegal)?;
        let sources = data
            .sources
            .iter()
            .map(|source| self.Wrap(source.clone() as Rc<dyn ScriptNativeObject>))
            .collect();
        self.store.Trace(entry.clone() as Rc<dyn ScriptNativeObject>);
        Ok(sources)
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let entry = self.Entry()?;
        Ok(self.EntryJSON(&entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/layout_shift_attribution.cc
impl idl::LayoutShiftAttributionImpl for PerformanceBinding<'_> {
    fn node(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Native::<LayoutShiftAttribution>()?.node)
    }
    fn previousRect(&self) -> IDLResult<HostObjectRef> {
        let attribution = self.Native::<LayoutShiftAttribution>()?;
        Ok(self.WrapRect(attribution.clone(), &attribution.previous_rect))
    }
    fn currentRect(&self) -> IDLResult<HostObjectRef> {
        let attribution = self.Native::<LayoutShiftAttribution>()?;
        Ok(self.WrapRect(attribution.clone(), &attribution.current_rect))
    }
    /// LayoutShiftAttribution::toJSONForBinding: node, previousRect and
    /// currentRect.
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let attribution = self.Native::<LayoutShiftAttribution>()?;
        let previous = self.RectObject(&attribution.previous_rect);
        let current = self.RectObject(&attribution.current_rect);
        let node = attribution
            .node
            .map_or(HostValue::Null(javascript::javascript_runtime::JavaScriptNull), HostValue::Object);
        let fields = vec![
            ("node".to_string(), node),
            ("previousRect".to_string(), self.store.WrapValue(previous)),
            ("currentRect".to_string(), self.store.WrapValue(current)),
        ];
        self.store.Trace(attribution as Rc<dyn ScriptNativeObject>);
        Ok(HostValue::Record(fields))
    }
}

// cpp: third_party/blink/renderer/core/timing/performance_long_task_timing.cc
impl idl::PerformanceLongTaskTimingImpl for PerformanceBinding<'_> {
    fn attribution(&self) -> IDLResult<Vec<HostObjectRef>> {
        let entry = self.Entry()?;
        let data = entry.LongTask().ok_or_else(Illegal)?;
        let attribution = data
            .attribution
            .iter()
            .map(|item| self.Wrap(item.clone() as Rc<dyn ScriptNativeObject>))
            .collect();
        self.store.Trace(entry.clone() as Rc<dyn ScriptNativeObject>);
        Ok(attribution)
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let entry = self.Entry()?;
        Ok(self.EntryJSON(&entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/task_attribution_timing.cc
impl idl::TaskAttributionTimingImpl for PerformanceBinding<'_> {
    fn containerType(&self) -> IDLResult<DOMString> {
        let entry = self.Entry()?;
        let data = entry.TaskAttribution().ok_or_else(Illegal)?;
        Ok(DOMString::Text(data.container_type.clone()))
    }
    fn containerSrc(&self) -> IDLResult<DOMString> {
        let entry = self.Entry()?;
        let data = entry.TaskAttribution().ok_or_else(Illegal)?;
        Ok(DOMString::Text(data.container_src.clone()))
    }
    fn containerId(&self) -> IDLResult<DOMString> {
        let entry = self.Entry()?;
        let data = entry.TaskAttribution().ok_or_else(Illegal)?;
        Ok(DOMString::Text(data.container_id.clone()))
    }
    fn containerName(&self) -> IDLResult<DOMString> {
        let entry = self.Entry()?;
        let data = entry.TaskAttribution().ok_or_else(Illegal)?;
        Ok(DOMString::Text(data.container_name.clone()))
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let entry = self.Entry()?;
        Ok(self.EntryJSON(&entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/performance_element_timing.cc
impl idl::PerformanceElementTimingImpl for PerformanceBinding<'_> {
    fn renderTime(&self) -> IDLResult<f64> {
        Ok(self.Entry()?.ElementTiming().ok_or_else(Illegal)?.render_time)
    }
    fn loadTime(&self) -> IDLResult<f64> {
        Ok(self.Entry()?.ElementTiming().ok_or_else(Illegal)?.load_time)
    }
    fn intersectionRect(&self) -> IDLResult<HostObjectRef> {
        let entry = self.Entry()?;
        let data = entry.ElementTiming().ok_or_else(Illegal)?;
        Ok(self.WrapRect(entry.clone() as Rc<dyn ScriptNativeObject>, &data.intersection_rect))
    }
    fn identifier(&self) -> IDLResult<DOMString> {
        let entry = self.Entry()?;
        let data = entry.ElementTiming().ok_or_else(Illegal)?;
        Ok(DOMString::Text(data.identifier.clone()))
    }
    fn naturalWidth(&self) -> IDLResult<u32> {
        Ok(self.Entry()?.ElementTiming().ok_or_else(Illegal)?.natural_width)
    }
    fn naturalHeight(&self) -> IDLResult<u32> {
        Ok(self.Entry()?.ElementTiming().ok_or_else(Illegal)?.natural_height)
    }
    fn id(&self) -> IDLResult<DOMString> {
        let entry = self.Entry()?;
        let data = entry.ElementTiming().ok_or_else(Illegal)?;
        Ok(DOMString::Text(data.id.clone()))
    }
    fn element(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Entry()?.ElementTiming().ok_or_else(Illegal)?.element)
    }
    fn url(&self) -> IDLResult<DOMString> {
        let entry = self.Entry()?;
        let data = entry.ElementTiming().ok_or_else(Illegal)?;
        Ok(DOMString::Text(data.url.clone()))
    }
    fn paintTime(&self) -> IDLResult<f64> {
        self.PaintTiming(|info| info.paint_time)
    }
    fn presentationTime(&self) -> IDLResult<Option<f64>> {
        self.PaintTiming(|info| info.presentation_time)
    }
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let entry = self.Entry()?;
        Ok(self.EntryJSON(&entry))
    }
}

// cpp: third_party/blink/renderer/core/timing/event_counts.cc
impl idl::EventCountsImpl for PerformanceBinding<'_> {
    /// EventCountsIterationSource::FetchNextItem (event_counts.cc:19-30).
    fn iterationItem(&mut self, index: u32) -> IDLResult<Option<(DOMString, u64)>> {
        let counts = self.Native::<EventCounts>()?;
        Ok(counts
            .Entry(index as usize, |name| self.EventCount(name))
            .map(|(name, count)| (DOMString::Text(name.into()), count)))
    }
    /// The maplike's size.
    fn size(&self) -> IDLResult<u32> {
        Ok(self.Native::<EventCounts>()?.Size() as u32)
    }
    /// The maplike's get: EventCounts::GetMapEntry (event_counts.cc:
    /// 106-116), undefined for a key the map does not hold.
    fn get(&mut self, key: DOMString) -> IDLResult<HostValue> {
        let counts = self.Native::<EventCounts>()?;
        Ok(counts
            .GetMapEntry(&key.ToText(), |name| self.EventCount(name))
            .map_or(
                HostValue::Undefined(javascript::javascript_runtime::JavaScriptUndefined),
                |count| HostValue::Number(count as f64),
            ))
    }
    /// The maplike's has.
    fn has(&mut self, key: DOMString) -> IDLResult<bool> {
        let counts = self.Native::<EventCounts>()?;
        Ok(counts.GetMapEntry(&key.ToText(), |_| 0).is_some())
    }
}

/// Dispatch `member` of the generated Performance-family `interface` (the
/// most derived declaring interface the receiver implements:
/// `PerformanceOperationInterface`). `None` when the interface binds
/// no such member natively.
pub fn DispatchPerformance(
    binding: &mut PerformanceBinding<'_>,
    interface: &str,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    match interface {
        "Performance" => idl::DispatchPerformance(binding, operation, member, arguments),
        "PerformanceEntry" => idl::DispatchPerformanceEntry(binding, operation, member, arguments),
        "PerformanceMark" => idl::DispatchPerformanceMark(binding, operation, member, arguments),
        "PerformanceMeasure" => {
            idl::DispatchPerformanceMeasure(binding, operation, member, arguments)
        }
        "PerformanceEventTiming" => {
            idl::DispatchPerformanceEventTiming(binding, operation, member, arguments)
        }
        "PerformanceResourceTiming" => {
            idl::DispatchPerformanceResourceTiming(binding, operation, member, arguments)
        }
        "PerformanceNavigationTiming" => {
            idl::DispatchPerformanceNavigationTiming(binding, operation, member, arguments)
        }
        "PerformanceObserver" => {
            idl::DispatchPerformanceObserver(binding, operation, member, arguments)
        }
        "PerformanceObserverEntryList" => {
            idl::DispatchPerformanceObserverEntryList(binding, operation, member, arguments)
        }
        "PerformancePaintTiming" => {
            idl::DispatchPerformancePaintTiming(binding, operation, member, arguments)
        }
        "LargestContentfulPaint" => {
            idl::DispatchLargestContentfulPaint(binding, operation, member, arguments)
        }
        "LayoutShift" => idl::DispatchLayoutShift(binding, operation, member, arguments),
        "LayoutShiftAttribution" => {
            idl::DispatchLayoutShiftAttribution(binding, operation, member, arguments)
        }
        "PerformanceLongTaskTiming" => {
            idl::DispatchPerformanceLongTaskTiming(binding, operation, member, arguments)
        }
        "TaskAttributionTiming" => {
            idl::DispatchTaskAttributionTiming(binding, operation, member, arguments)
        }
        "PerformanceElementTiming" => {
            idl::DispatchPerformanceElementTiming(binding, operation, member, arguments)
        }
        "EventCounts" => idl::DispatchEventCounts(binding, operation, member, arguments),
        _ => None,
    }
}

/// The callback invocation of one delivery (V8PerformanceObserverCallback::
/// InvokeAndReportException(this, entry_list, this, options)): the callback,
/// the `this` value and the three arguments, wrapped in the Window store.
pub fn PerformanceObserverCallbackArguments(
    store: &dyn PerformanceWrapperStore,
    values: &dyn HistoryScriptValues,
    delivery: &PerformanceObserverDelivery,
) -> (HostValue, HostValue, [HostValue; 3]) {
    let observer = store.WrapValue(delivery.observer.clone() as Rc<dyn ScriptNativeObject>);
    let entries = delivery.entries.clone() as Rc<dyn ScriptNativeObject>;
    store.Trace(entries.clone());
    let entries = store.WrapValue(entries);
    let mut options = Vec::new();
    if let Some(dropped) = delivery.dropped_entries_count {
        options.push(("droppedEntriesCount".to_string(), HostValue::Number(dropped as f64)));
    }
    (
        values.Host(delivery.observer.Callback()),
        observer.clone(),
        [entries, observer, HostValue::Record(options)],
    )
}

/// Report one ready Event Timing record of `BindEventTimingEffects` (the
/// fields it projects from interaction's PerformanceEventTiming) to the
/// timeline: WindowPerformance::ReportEvent's TryReportAsFirstInputTiming
/// (an interaction, interactionId != 0, becomes first-input once) and
/// ReportEventTimingToPerformanceTimeline (window_performance.cc:1230-1284,
/// 1560-1586).
pub fn ReportEventTimingRecord(timeline: &PerformanceTimeline, record: &HostValue) {
    let HostValue::Record(fields) = record else {
        return;
    };
    let field = |name: &str| fields.iter().find(|(key, _)| key == name).map(|(_, v)| v);
    let number = |name: &str| match field(name) {
        Some(HostValue::Number(n)) => *n,
        _ => 0.0,
    };
    let name = match field("name") {
        Some(HostValue::String(name)) => name.clone(),
        _ => String::new(),
    };
    let cancelable = matches!(field("cancelable"), Some(HostValue::Boolean(true)));
    let target = match field("target") {
        Some(HostValue::Object(target)) => Some(*target),
        _ => None,
    };
    let data = |interaction_id| super::entry::EventTimingData {
        processing_start: number("processingStart"),
        processing_end: number("processingEnd"),
        cancelable,
        interaction_id,
        target,
    };
    let interaction_id = number("interactionId") as u64;
    let start_time = number("startTime");
    let duration = number("duration");
    if interaction_id != 0 && !timeline.HasFirstInputTiming() {
        let first_input = timeline.CreateEntry(
            name.clone(),
            start_time,
            duration,
            PerformanceEntryKind::FirstInput(data(interaction_id)),
        );
        timeline.ReportFirstInputTiming(first_input);
    }
    let entry = timeline.CreateEntry(
        name,
        start_time,
        duration,
        PerformanceEntryKind::Event(data(interaction_id)),
    );
    timeline.ReportEventTiming(entry);
}
