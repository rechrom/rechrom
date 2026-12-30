//! The Window's PerformanceTimeline: Blink's Performance entry owner for
//! one Window (Chromium core/timing/performance.{h,cc},
//! performance_user_timing.cc and window_performance.cc at 6c1d401f).

use super::entry::{
    entry_type, DOMPaintTimingInfo, ElementTimingData, EntryTypeName,
    IsPerformanceTimingAttributeName, IsValidTimelineEntryType, LargestContentfulPaintData,
    LayoutShiftData, LongTaskData, NavigationTimingData, PerformanceEntry, PerformanceEntryKind,
    PerformanceEntryTypeMask, ResourceTimingData, ResourceTimingInfo, TaskAttributionData,
    ToEntryTypeEnum, UserTimingDetail,
};
use super::event_counts::EventCounts;
use super::resource_timing::GetFilteredInitiatorType;
use super::WindowPerformanceTiming;
use super::observer::{
    PerformanceObserver, PerformanceObserverDelivery, PerformanceObserverEntryList,
    PerformanceObserverType, DEFAULT_DURATION_THRESHOLD,
};
use interaction::script::{
    ScriptInvocation, ScriptNativeObject, Value,
};
use interaction::events::EventTarget;
use std::{
    any::Any,
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
};

/// Performance's default buffer sizes (performance.cc:256-272).
const DEFAULT_RESOURCE_TIMING_BUFFER_SIZE: usize = 250;
const DEFAULT_EVENT_TIMING_BUFFER_SIZE: usize = 150;
const DEFAULT_ELEMENT_TIMING_BUFFER_SIZE: usize = 150;
const DEFAULT_LAYOUT_SHIFT_BUFFER_SIZE: usize = 150;
const DEFAULT_LARGEST_CONTENTFUL_PAINT_SIZE: usize = 150;
const DEFAULT_LONG_TASK_BUFFER_SIZE: usize = 200;
const DEFAULT_SOFT_NAVIGATION_BUFFER_SIZE: usize = 50;
/// kDefaultPaintEntriesBufferSize (performance.cc:271-272).
const DEFAULT_PAINT_ENTRIES_BUFFER_SIZE: usize = DEFAULT_SOFT_NAVIGATION_BUFFER_SIZE * 2 + 2;
/// kDefaultVisibilityStateEntrySize (window_performance.cc:256).
const DEFAULT_VISIBILITY_STATE_ENTRY_SIZE: usize = 50;

/// kDroppableEntryTypes (performance.cc:156-168).
const DROPPABLE_ENTRY_TYPES: [PerformanceEntryTypeMask; 11] = [
    entry_type::kResource,
    entry_type::kLongTask,
    entry_type::kElement,
    entry_type::kEvent,
    entry_type::kLayoutShift,
    entry_type::kLargestContentfulPaint,
    entry_type::kPaint,
    entry_type::kBackForwardCacheRestoration,
    entry_type::kSoftNavigation,
    entry_type::kInteractionContentfulPaint,
    entry_type::kScroll,
];

/// Every entry type value, for supportedEntryTypes.
const ENTRY_TYPE_ORDER: [PerformanceEntryTypeMask; 19] = [
    entry_type::kNavigation,
    entry_type::kMark,
    entry_type::kMeasure,
    entry_type::kResource,
    entry_type::kLongTask,
    entry_type::kTaskAttribution,
    entry_type::kPaint,
    entry_type::kEvent,
    entry_type::kFirstInput,
    entry_type::kElement,
    entry_type::kLayoutShift,
    entry_type::kLargestContentfulPaint,
    entry_type::kVisibilityState,
    entry_type::kBackForwardCacheRestoration,
    entry_type::kSoftNavigation,
    entry_type::kLongAnimationFrame,
    entry_type::kContainer,
    entry_type::kInteractionContentfulPaint,
    entry_type::kScroll,
];

/// An exception a User Timing or PerformanceObserver algorithm throws
/// (ExceptionState): the binding converts it to the IDL exception.
pub enum PerformanceError {
    TypeError(String),
    DOMException(&'static str, String),
    /// A value script threw (the SerializedScriptValue serializer's
    /// DataCloneError).
    Script(Value),
}

/// PerformanceTiming's named attributes (performance_timing.cc
/// GetNamedAttribute / navigationStart), for measure() names that are
/// PerformanceTiming attributes (UserTiming::FindExistingMarkStartTime).
/// Values are milliseconds since the Unix epoch; 0 when the event has not
/// happened (or would expose cross-origin timing).
pub trait PerformanceTimingAttributes {
    fn GetNamedAttribute(&self, name: &str) -> u64;
    fn navigationStart(&self) -> u64;
}

/// One `start` / `end` of a measure: a time stamp or a mark name
/// (V8UnionDoubleOrString).
pub enum MarkOrTime {
    Time(f64),
    Mark(String),
}

/// PerformanceObserverInit after its conversion (the binding's).
pub struct ObserveOptions {
    pub entry_types: Option<Vec<String>>,
    pub entry_type: Option<String>,
    pub buffered: bool,
    pub duration_threshold: Option<f64>,
}

/// Native, read-only delivery. Entry handles never leave this Window's thread.
pub type MetricObserver = Rc<dyn Fn(&PerformanceEntry)>;

/// Blink's Performance entry owner for one Window (performance.h:110-511):
/// the User Timing marks and measures (by name and in start-time order),
/// the resource and Event Timing buffers, first-input, the dropped-entry
/// counts, and the registered / active / suspended PerformanceObservers.
///
/// The delivery timer (`deliver_observations_timer_`, a zero-delay
/// one-shot on the Window's TaskType::kPerformanceTimeline runner) is a
/// task the facade posts on the Window task source when
/// [`Self::TakeDeliveryTaskRequest`] returns true; the task runs
/// [`Self::DeliverObservationsTimerFired`] and invokes each returned
/// delivery's callback.
pub struct PerformanceTimeline {
    metric_observer: RefCell<Option<MetricObserver>>,
    marks_map: RefCell<HashMap<String, Vec<Rc<PerformanceEntry>>>>,
    marks_buffer: RefCell<Vec<Rc<PerformanceEntry>>>,
    measures_map: RefCell<HashMap<String, Vec<Rc<PerformanceEntry>>>>,
    measures_buffer: RefCell<Vec<Rc<PerformanceEntry>>>,
    resource_timing_buffer: RefCell<Vec<Rc<PerformanceEntry>>>,
    resource_timing_buffer_size_limit: Cell<usize>,
    event_timing_buffer: RefCell<Vec<Rc<PerformanceEntry>>>,
    event_timing_buffer_max_size: Cell<usize>,
    first_input_timing: RefCell<Option<Rc<PerformanceEntry>>>,
    /// `paint_entries_timing_`, `largest_contentful_paint_buffer_`,
    /// `layout_shift_buffer_`, `longtask_buffer_`, `element_timing_buffer_`
    /// (performance.h) and WindowPerformance's `visibility_state_buffer_`.
    paint_entries_timing: RefCell<Vec<Rc<PerformanceEntry>>>,
    largest_contentful_paint_buffer: RefCell<Vec<Rc<PerformanceEntry>>>,
    layout_shift_buffer: RefCell<Vec<Rc<PerformanceEntry>>>,
    longtask_buffer: RefCell<Vec<Rc<PerformanceEntry>>>,
    element_timing_buffer: RefCell<Vec<Rc<PerformanceEntry>>>,
    visibility_state_buffer: RefCell<Vec<Rc<PerformanceEntry>>>,
    /// The initial visibility-state entry was added
    /// (WindowPerformance's constructor, window_performance.cc:315-316).
    initial_visibility_state_added: Cell<bool>,
    /// WindowPerformance::eventCounts (window_performance.cc:1655-1660).
    event_counts: OnceCell<Rc<EventCounts>>,
    /// `navigation_timing_` (performance.h) with the commit generation of
    /// the Window navigation it was created for.
    navigation_timing: RefCell<Option<(u64, Rc<PerformanceEntry>)>>,
    dropped_entries_count: RefCell<HashMap<PerformanceEntryTypeMask, u64>>,
    observers: RefCell<Vec<Rc<PerformanceObserver>>>,
    active_observers: RefCell<Vec<Rc<PerformanceObserver>>>,
    suspended_observers: RefCell<Vec<Rc<PerformanceObserver>>>,
    observer_filter_options: Cell<PerformanceEntryTypeMask>,
    /// `deliver_observations_timer_` was started and not yet handed to the
    /// facade.
    delivery_task_requested: Cell<bool>,
    /// PerformanceEntry `index_seq` (performance_entry.cc:42-44).
    next_index: Cell<u64>,
    /// Entries that entered / left the buffers since the last
    /// [`Self::TakeTraceChanges`]: Performance::Trace traces its buffers
    /// (performance.cc:1418-1433), so their wrappers live as long as the
    /// Performance's; the facade publishes the edges incrementally.
    trace_added: RefCell<Vec<Rc<PerformanceEntry>>>,
    trace_removed: RefCell<Vec<Rc<PerformanceEntry>>>,
}

impl Default for PerformanceTimeline {
    fn default() -> Self {
        Self::new()
    }
}

/// Performance::InsertEntryIntoSortedBuffer (performance.cc:1401-1416):
/// bubble from the tail.
fn InsertEntryIntoSortedBuffer(entries: &mut Vec<Rc<PerformanceEntry>>, entry: Rc<PerformanceEntry>) {
    entries.push(entry);
    let mut right = entries.len() - 1;
    while right > 0 && entries[right - 1].startTime() > entries[right].startTime() {
        entries.swap(right - 1, right);
        right -= 1;
    }
}

/// MergePerformanceEntryVectors (performance.cc): the start-time merge of
/// `first` and the entries of `second` named `name` (all when `None`).
fn Merge(
    first: Vec<Rc<PerformanceEntry>>,
    second: &[Rc<PerformanceEntry>],
    name: Option<&str>,
) -> Vec<Rc<PerformanceEntry>> {
    let mut merged = Vec::with_capacity(first.len() + second.len());
    let mut second = second
        .iter()
        .filter(|entry| name.is_none_or(|name| entry.name() == name))
        .peekable();
    let mut first = first.into_iter().peekable();
    loop {
        let take_first = match (first.peek(), second.peek()) {
            (Some(a), Some(b)) => a.startTime() <= b.startTime(),
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        if take_first {
            merged.extend(first.next());
        } else {
            merged.extend(second.next().cloned());
        }
    }
    merged
}

impl PerformanceTimeline {
    pub fn new() -> Self {
        Self {
            metric_observer: RefCell::new(None),
            marks_map: RefCell::new(HashMap::new()),
            marks_buffer: RefCell::new(Vec::new()),
            measures_map: RefCell::new(HashMap::new()),
            measures_buffer: RefCell::new(Vec::new()),
            resource_timing_buffer: RefCell::new(Vec::new()),
            resource_timing_buffer_size_limit: Cell::new(DEFAULT_RESOURCE_TIMING_BUFFER_SIZE),
            event_timing_buffer: RefCell::new(Vec::new()),
            event_timing_buffer_max_size: Cell::new(DEFAULT_EVENT_TIMING_BUFFER_SIZE),
            first_input_timing: RefCell::new(None),
            paint_entries_timing: RefCell::new(Vec::new()),
            largest_contentful_paint_buffer: RefCell::new(Vec::new()),
            layout_shift_buffer: RefCell::new(Vec::new()),
            longtask_buffer: RefCell::new(Vec::new()),
            element_timing_buffer: RefCell::new(Vec::new()),
            visibility_state_buffer: RefCell::new(Vec::new()),
            initial_visibility_state_added: Cell::new(false),
            event_counts: OnceCell::new(),
            navigation_timing: RefCell::new(None),
            dropped_entries_count: RefCell::new(
                DROPPABLE_ENTRY_TYPES.iter().map(|t| (*t, 0)).collect(),
            ),
            observers: RefCell::new(Vec::new()),
            active_observers: RefCell::new(Vec::new()),
            suspended_observers: RefCell::new(Vec::new()),
            observer_filter_options: Cell::new(entry_type::kInvalid),
            delivery_task_requested: Cell::new(false),
            next_index: Cell::new(0),
            trace_added: RefCell::new(Vec::new()),
            trace_removed: RefCell::new(Vec::new()),
        }
    }

    /// The buffered entries' changes since the last call: (entered, left).
    pub fn TakeTraceChanges(&self) -> (Vec<Rc<PerformanceEntry>>, Vec<Rc<PerformanceEntry>>) {
        (
            std::mem::take(&mut *self.trace_added.borrow_mut()),
            std::mem::take(&mut *self.trace_removed.borrow_mut()),
        )
    }
    /// Every buffered entry (the edges of a newly created wrapper).
    pub fn BufferedEntries(&self) -> Vec<Rc<PerformanceEntry>> {
        let mut entries = self.resource_timing_buffer.borrow().clone();
        entries.extend(self.event_timing_buffer.borrow().iter().cloned());
        entries.extend(self.first_input_timing.borrow().iter().cloned());
        entries.extend(self.NavigationEntry());
        for buffer in [
            &self.paint_entries_timing,
            &self.largest_contentful_paint_buffer,
            &self.layout_shift_buffer,
            &self.longtask_buffer,
            &self.element_timing_buffer,
            &self.visibility_state_buffer,
        ] {
            entries.extend(buffer.borrow().iter().cloned());
        }
        entries.extend(self.marks_buffer.borrow().iter().cloned());
        entries.extend(self.measures_buffer.borrow().iter().cloned());
        entries
    }
    fn Retained(&self, entry: &Rc<PerformanceEntry>) {
        self.trace_added.borrow_mut().push(entry.clone());
    }

    /// Native observers receive the existing entry buffers on attach
    /// and subsequent entries at the same point as PerformanceObserver.
    pub fn ObserveMetrics(&self, observer: Option<MetricObserver>) {
        if let Some(callback) = &observer {
            for buffer in [&self.largest_contentful_paint_buffer, &self.layout_shift_buffer, &self.event_timing_buffer] {
                for entry in buffer.borrow().iter() { callback(entry); }
            }
        }
        self.metric_observer.replace(observer);
    }

    /// The registered observers (Performance::observers_), whose wrappers
    /// stay alive while registered (PerformanceObserver::HasPendingActivity).
    pub fn RegisteredObservers(&self) -> Vec<Rc<PerformanceObserver>> {
        self.observers.borrow().clone()
    }

    /// A new entry of this timeline, with its creation index.
    pub fn CreateEntry(
        &self,
        name: String,
        start_time: f64,
        duration: f64,
        kind: PerformanceEntryKind,
    ) -> Rc<PerformanceEntry> {
        let index = self.next_index.get();
        self.next_index.set(index + 1);
        Rc::new(PerformanceEntry::new(name, start_time, duration, index, kind))
    }

    fn CountDropped(&self, entry_type: PerformanceEntryTypeMask) {
        *self
            .dropped_entries_count
            .borrow_mut()
            .entry(entry_type)
            .or_default() += 1;
    }

    // ---------------------------------------------------- Performance Timeline

    /// Performance::GetEntriesForCurrentFrame (performance.cc:363-428): the
    /// resource buffer, first-input, navigation, the paint entries, the
    /// visibility-state entries, then the User Timing marks and measures,
    /// merged by start time; `name` filters (getEntriesByName). Rechrom
    /// reports no back-forward cache, soft navigation or long animation
    /// frame entries.
    pub fn GetEntriesForCurrentFrame(&self, name: Option<&str>) -> Vec<Rc<PerformanceEntry>> {
        let mut entries = Merge(Vec::new(), &self.resource_timing_buffer.borrow(), name);
        if let Some(first_input) = self.first_input_timing.borrow().clone() {
            if name.is_none_or(|name| first_input.name() == name) {
                InsertEntryIntoSortedBuffer(&mut entries, first_input);
            }
        }
        // performance.cc:374-376.
        if let Some(navigation) = self.NavigationEntry() {
            if name.is_none_or(|name| navigation.name() == name) {
                InsertEntryIntoSortedBuffer(&mut entries, navigation);
            }
        }
        // performance.cc:378-381, 400-403.
        entries = Merge(entries, &self.paint_entries_timing.borrow(), name);
        entries = Merge(entries, &self.visibility_state_buffer.borrow(), name);
        entries = Merge(entries, &self.GetMarks(name), None);
        Merge(entries, &self.GetMeasures(name), None)
    }

    /// Performance::getEntriesByTypeInternal (performance.cc:460-607) for
    /// the entry types this timeline holds (the others are empty).
    pub fn GetEntriesByTypeInternal(
        &self,
        entry_type: PerformanceEntryTypeMask,
        name: Option<&str>,
    ) -> Vec<Rc<PerformanceEntry>> {
        let (entries, filtered) = match entry_type {
            entry_type::kResource => (self.resource_timing_buffer.borrow().clone(), false),
            // performance.cc:498-501.
            entry_type::kNavigation => (self.NavigationEntry().into_iter().collect(), false),
            entry_type::kEvent => (self.event_timing_buffer.borrow().clone(), false),
            entry_type::kFirstInput => (
                self.first_input_timing.borrow().iter().cloned().collect(),
                false,
            ),
            entry_type::kMark => (self.GetMarks(name), name.is_some()),
            entry_type::kMeasure => (self.GetMeasures(name), name.is_some()),
            // performance.cc:479-481, 526-565.
            entry_type::kElement => (self.element_timing_buffer.borrow().clone(), false),
            entry_type::kPaint => (self.paint_entries_timing.borrow().clone(), false),
            entry_type::kLongTask => (self.longtask_buffer.borrow().clone(), false),
            entry_type::kLayoutShift => (self.layout_shift_buffer.borrow().clone(), false),
            entry_type::kLargestContentfulPaint => {
                (self.largest_contentful_paint_buffer.borrow().clone(), false)
            }
            entry_type::kVisibilityState => (self.visibility_state_buffer.borrow().clone(), false),
            _ => (Vec::new(), false),
        };
        match name {
            Some(name) if !filtered => entries
                .into_iter()
                .filter(|entry| entry.name() == name)
                .collect(),
            _ => entries,
        }
    }

    /// Performance::GetEntriesByTypeForCurrentFrame (performance.cc:
    /// 442-458): only Performance Timeline types; any other is empty (with
    /// Blink's "Deprecated API for given entry type." console warning, not
    /// reported here).
    pub fn GetEntriesByTypeForCurrentFrame(
        &self,
        entry_type: &str,
        name: Option<&str>,
    ) -> Vec<Rc<PerformanceEntry>> {
        let entry_type = ToEntryTypeEnum(entry_type);
        if !IsValidTimelineEntryType(entry_type) {
            return Vec::new();
        }
        self.GetEntriesByTypeInternal(entry_type, name)
    }

    /// Performance::getBufferedEntriesByType (performance.cc:430-435).
    pub fn GetBufferedEntriesByType(&self, entry_type: &str) -> Vec<Rc<PerformanceEntry>> {
        self.GetEntriesByTypeInternal(ToEntryTypeEnum(entry_type), None)
    }

    /// Performance::getEntriesByName (performance.cc:609-622).
    pub fn GetEntriesByName(&self, name: &str, entry_type: Option<&str>) -> Vec<Rc<PerformanceEntry>> {
        match entry_type {
            None => self.GetEntriesForCurrentFrame(Some(name)),
            Some(entry_type) => self.GetEntriesByTypeForCurrentFrame(entry_type, Some(name)),
        }
    }

    /// Performance::clearResourceTimings (performance.cc:624-626).
    pub fn ClearResourceTimings(&self) {
        let removed = std::mem::take(&mut *self.resource_timing_buffer.borrow_mut());
        self.trace_removed.borrow_mut().extend(removed);
    }

    /// Performance::setResourceTimingBufferSize (performance.cc:628-630).
    pub fn SetResourceTimingBufferSize(&self, size: u32) {
        self.resource_timing_buffer_size_limit.set(size as usize);
    }

    /// Performance::AddResourceTiming (performance.cc:641-669) for an
    /// XMLHttpRequest / fetch() load (the facade's
    /// `__xmlHttpRequestResourceTiming` record today): observers first, then
    /// the primary buffer while it has room. The secondary buffer and the
    /// resourcetimingbufferfull event are not translated (no
    /// onresourcetimingbufferfull binding): a full buffer counts a drop.
    /// The entry is a PerformanceResourceTiming over the load's
    /// [`ResourceTimingInfo`] (performance_resource_timing.cc:95-135:
    /// startTime is the load's start, duration its responseEnd).
    pub fn AddResourceTiming(
        &self,
        name: String,
        initiator_type: &str,
        info: ResourceTimingInfo,
        start_time: f64,
        duration: f64,
    ) {
        let entry = self.CreateEntry(
            name,
            start_time,
            duration,
            PerformanceEntryKind::Resource(ResourceTimingData {
                initiator_type: GetFilteredInitiatorType(initiator_type),
                info,
            }),
        );
        self.NotifyObserversOfEntry(&entry);
        let has_room = self.resource_timing_buffer.borrow().len()
            < self.resource_timing_buffer_size_limit.get();
        if has_room {
            self.Retained(&entry);
            InsertEntryIntoSortedBuffer(&mut self.resource_timing_buffer.borrow_mut(), entry);
        } else {
            self.CountDropped(entry_type::kResource);
        }
    }

    /// The responseEnd of the latest buffered resource timing entry named
    /// `url`: an image's load end (ImageResourceContent's LoadEnd, the time
    /// its resource timing entry reports) for the LCP and element timing
    /// entries' loadTime.
    pub fn ResourceResponseEnd(&self, url: &str) -> Option<f64> {
        if url.is_empty() {
            return None;
        }
        self.resource_timing_buffer
            .borrow()
            .iter()
            .rev()
            .find(|entry| entry.name() == url)
            .map(|entry| entry.startTime() + entry.duration())
    }

    /// The navigation entry (`navigation_timing_`).
    pub fn NavigationEntry(&self) -> Option<Rc<PerformanceEntry>> {
        self.navigation_timing
            .borrow()
            .as_ref()
            .map(|(_, entry)| entry.clone())
    }

    /// WindowPerformance::CreateNavigationTimingInstance
    /// (window_performance.cc:461-480) for the Window's committed
    /// navigation: a PerformanceNavigationTiming named by the committed
    /// URL, starting at the time origin (performance_navigation_timing.cc:
    /// 47-71), replacing the entry of an earlier commit of a reused Window.
    /// Blink creates it when the DocumentLoader commits; Rechrom's Page
    /// pushes the commit to the Window's [`WindowPerformanceTiming`] and
    /// the timeline creates the entry before its next script-visible read
    /// (the facade calls this before every Performance member).
    /// NotifyNavigationTimingToObservers (performance.cc:671-674, at the
    /// load event) is not reached: an observer sees the entry through
    /// `buffered: true`.
    pub fn EnsureNavigationTiming(&self, timing: &WindowPerformanceTiming) {
        let Some((generation, navigation)) = timing.CommittedNavigation() else {
            return;
        };
        let current = self
            .navigation_timing
            .borrow()
            .as_ref()
            .is_some_and(|(created, _)| *created == generation);
        if current {
            return;
        }
        let entry = self.CreateEntry(
            navigation.url,
            0.0,
            0.0,
            PerformanceEntryKind::Navigation(NavigationTimingData {
                navigation_type: navigation.navigation_type,
                redirect_count: navigation.redirect_count,
                response_status: navigation.response_status,
                content_type: navigation.content_type,
            }),
        );
        // Performance::Trace traces navigation_timing_ (performance.cc:
        // 1433).
        self.Retained(&entry);
        let replaced = self
            .navigation_timing
            .borrow_mut()
            .replace((generation, entry));
        if let Some((_, replaced)) = replaced {
            self.trace_removed.borrow_mut().push(replaced);
        }
    }

    /// WindowPerformance::ReportEventTimingToPerformanceTimeline
    /// (window_performance.cc:1264-1284): observers of "event" first, then
    /// the Event Timing buffer when the duration reaches the default
    /// threshold (Performance::AddToEventTimingBuffer, performance.cc:
    /// 751-757; a full 150-entry buffer counts a drop). The entry is the
    /// projection of interaction's ready PerformanceEventTiming
    /// (`super::BindEventTimingEffects`).
    pub fn ReportEventTiming(&self, entry: Rc<PerformanceEntry>) {
        if let Some(observer) = self.metric_observer.borrow().as_ref() {
            observer(&entry);
        }
        if self.HasObserverFor(entry_type::kEvent) {
            self.NotifyObserversOfEntry(&entry);
        }
        if entry.duration() >= DEFAULT_DURATION_THRESHOLD {
            let has_room = self.event_timing_buffer.borrow().len()
                < self.event_timing_buffer_max_size.get();
            if has_room {
                self.Retained(&entry);
                InsertEntryIntoSortedBuffer(&mut self.event_timing_buffer.borrow_mut(), entry);
            } else {
                self.CountDropped(entry_type::kEvent);
            }
        }
    }

    /// WindowPerformance::TryReportAsFirstInputTiming (window_performance.cc:
    /// 1560-1586): the first reported event becomes the first-input entry.
    /// `first_input` is PerformanceEventTiming::CreateFirstInputTiming's
    /// entry; the caller creates it only while
    /// [`Self::HasFirstInputTiming`] is false.
    pub fn ReportFirstInputTiming(&self, first_input: Rc<PerformanceEntry>) {
        if self.first_input_timing.borrow().is_some() {
            return;
        }
        if self.HasObserverFor(entry_type::kFirstInput) {
            self.NotifyObserversOfEntry(&first_input);
        }
        self.Retained(&first_input);
        *self.first_input_timing.borrow_mut() = Some(first_input);
    }
    pub fn HasFirstInputTiming(&self) -> bool {
        self.first_input_timing.borrow().is_some()
    }

    // ------------------------------------- Paint, LCP, layout shift, long tasks

    /// Insert `entry` into `buffer` while it holds fewer than `limit`
    /// entries, else count a drop (Performance::AddToLayoutShiftBuffer and
    /// its siblings, performance.cc:731-790).
    fn AddToSortedBuffer(
        &self,
        buffer: &RefCell<Vec<Rc<PerformanceEntry>>>,
        limit: usize,
        entry: &Rc<PerformanceEntry>,
    ) {
        if buffer.borrow().len() < limit {
            self.Retained(entry);
            InsertEntryIntoSortedBuffer(&mut buffer.borrow_mut(), entry.clone());
        } else {
            self.CountDropped(entry.EntryTypeEnum());
        }
    }

    /// Performance::AddPaintTiming (performance.cc:1371-1384) for
    /// WindowPerformance::AddFirstPaintTiming / AddFirstContentfulPaintTiming
    /// (window_performance.cc:1412-1422): a PerformancePaintTiming named
    /// "first-paint" or "first-contentful-paint" whose startTime is the
    /// default paint timestamp (performance_paint_timing.cc:35-50).
    pub fn AddPaintTiming(&self, first_contentful: bool, info: DOMPaintTimingInfo) {
        let name = if first_contentful {
            "first-contentful-paint"
        } else {
            "first-paint"
        };
        let entry = self.CreateEntry(
            name.into(),
            info.DefaultPaintTimestamp(),
            0.0,
            PerformanceEntryKind::Paint(info),
        );
        self.AddToSortedBuffer(&self.paint_entries_timing, DEFAULT_PAINT_ENTRIES_BUFFER_SIZE, &entry);
        self.NotifyObserversOfEntry(&entry);
    }

    /// WindowPerformance::OnLargestContentfulPaintUpdated
    /// (window_performance.cc:1728-1768): a LargestContentfulPaint whose
    /// startTime and renderTime are the presentation time, then
    /// Performance::AddLargestContentfulPaint (performance.cc:768-790).
    pub fn OnLargestContentfulPaintUpdated(&self, data: LargestContentfulPaintData) {
        let start = data.paint_timing.DefaultPaintTimestamp();
        let entry = self.CreateEntry(
            String::new(),
            start,
            0.0,
            PerformanceEntryKind::LargestContentfulPaint(data),
        );
        if let Some(observer) = self.metric_observer.borrow().as_ref() { observer(&entry); }
        if self.HasObserverFor(entry_type::kLargestContentfulPaint) {
            self.NotifyObserversOfEntry(&entry);
        }
        self.AddToSortedBuffer(
            &self.largest_contentful_paint_buffer,
            DEFAULT_LARGEST_CONTENTFUL_PAINT_SIZE,
            &entry,
        );
    }

    /// LayoutShiftTracker::SubmitPerformanceEntry (layout_shift_tracker.cc:
    /// 634-652): LayoutShift::Create at `start_time` (performance->now()),
    /// then WindowPerformance::AddLayoutShiftEntry (window_performance.cc:
    /// 1588-1593) and Performance::AddToLayoutShiftBuffer
    /// (performance.cc:759-766).
    pub fn AddLayoutShiftEntry(&self, start_time: f64, data: LayoutShiftData) {
        let entry = self.CreateEntry(
            String::new(),
            start_time,
            0.0,
            PerformanceEntryKind::LayoutShift(data),
        );
        if let Some(observer) = self.metric_observer.borrow().as_ref() { observer(&entry); }
        if self.HasObserverFor(entry_type::kLayoutShift) {
            self.NotifyObserversOfEntry(&entry);
        }
        self.AddToSortedBuffer(&self.layout_shift_buffer, DEFAULT_LAYOUT_SHIFT_BUFFER_SIZE, &entry);
    }

    /// Performance::AddLongTaskTiming (performance.cc:821-853): a
    /// PerformanceLongTaskTiming named by the culprit attribution, its
    /// duration truncated to whole milliseconds, with one
    /// TaskAttributionTiming ("unknown", performance_long_task_timing.cc).
    #[allow(clippy::too_many_arguments)]
    pub fn AddLongTaskTiming(
        &self,
        start_time: f64,
        end_time: f64,
        name: &str,
        container_type: &str,
        container_src: &str,
        container_id: &str,
        container_name: &str,
    ) {
        let attribution = self.CreateEntry(
            "unknown".into(),
            0.0,
            0.0,
            PerformanceEntryKind::TaskAttribution(TaskAttributionData {
                container_type: container_type.into(),
                container_src: container_src.into(),
                container_id: container_id.into(),
                container_name: container_name.into(),
            }),
        );
        let entry = self.CreateEntry(
            name.into(),
            start_time,
            ((end_time - start_time) as i64) as f64,
            PerformanceEntryKind::LongTask(LongTaskData {
                attribution: vec![attribution],
            }),
        );
        self.AddToSortedBuffer(&self.longtask_buffer, DEFAULT_LONG_TASK_BUFFER_SIZE, &entry);
        self.NotifyObserversOfEntry(&entry);
    }

    /// WindowPerformance::AddElementTiming (window_performance.cc:1432-1463):
    /// a PerformanceElementTiming whose startTime is its renderTime (the
    /// presentation time, performance_element_timing.cc), observers first,
    /// then Performance::AddToElementTimingBuffer (performance.cc:731-737).
    pub fn AddElementTiming(&self, name: String, data: ElementTimingData) {
        let start = if data.render_time != 0.0 {
            data.render_time
        } else {
            data.load_time
        };
        let entry = self.CreateEntry(name, start, 0.0, PerformanceEntryKind::Element(data));
        if self.HasObserverFor(entry_type::kElement) {
            self.NotifyObserversOfEntry(&entry);
        }
        self.AddToSortedBuffer(&self.element_timing_buffer, DEFAULT_ELEMENT_TIMING_BUFFER_SIZE, &entry);
    }

    /// WindowPerformance::AddVisibilityStateEntry (window_performance.cc:
    /// 1595-1609): a VisibilityStateEntry named "visible" or "hidden"
    /// (PageHiddenStateString), observers first, then the 50-entry buffer
    /// in arrival order.
    pub fn AddVisibilityStateEntry(&self, visible: bool, start_time: f64) {
        let name = if visible { "visible" } else { "hidden" };
        let entry =
            self.CreateEntry(name.into(), start_time, 0.0, PerformanceEntryKind::VisibilityState);
        if self.HasObserverFor(entry_type::kVisibilityState) {
            self.NotifyObserversOfEntry(&entry);
        }
        if self.visibility_state_buffer.borrow().len() < DEFAULT_VISIBILITY_STATE_ENTRY_SIZE {
            self.Retained(&entry);
            self.visibility_state_buffer.borrow_mut().push(entry);
        }
    }

    /// WindowPerformance's constructor adds the page's visibility state at
    /// the time origin (`AddVisibilityStateEntry(GetPage()->IsPageVisible(),
    /// base::TimeTicks())`, window_performance.cc:315-316). Rechrom's Page
    /// records the visibility on the Window's [`WindowPerformanceTiming`];
    /// the timeline adds the entry before its first script-visible read,
    /// as it creates the navigation entry.
    pub fn EnsureInitialVisibilityState(&self, timing: &WindowPerformanceTiming) {
        if self.initial_visibility_state_added.replace(true) {
            return;
        }
        self.AddVisibilityStateEntry(timing.InitialPageVisible(), 0.0);
    }

    /// WindowPerformance::eventCounts (window_performance.cc:1655-1660):
    /// the Window's one EventCounts.
    pub fn EventCounts(&self) -> Rc<EventCounts> {
        self.event_counts.get_or_init(|| Rc::new(EventCounts)).clone()
    }

    // ------------------------------------------------------------ User Timing

    /// UserTiming::GetMarks (performance_user_timing.cc:315-325).
    pub fn GetMarks(&self, name: Option<&str>) -> Vec<Rc<PerformanceEntry>> {
        match name {
            None => self.marks_buffer.borrow().clone(),
            Some(name) => self.marks_map.borrow().get(name).cloned().unwrap_or_default(),
        }
    }
    /// UserTiming::GetMeasures (performance_user_timing.cc:327-339).
    pub fn GetMeasures(&self, name: Option<&str>) -> Vec<Rc<PerformanceEntry>> {
        match name {
            None => self.measures_buffer.borrow().clone(),
            Some(name) => self.measures_map.borrow().get(name).cloned().unwrap_or_default(),
        }
    }

    /// UserTiming::InsertPerformanceEntry (performance_user_timing.cc:
    /// 341-355).
    fn InsertPerformanceEntry(
        map: &RefCell<HashMap<String, Vec<Rc<PerformanceEntry>>>>,
        buffer: &RefCell<Vec<Rc<PerformanceEntry>>>,
        entry: &Rc<PerformanceEntry>,
    ) {
        InsertEntryIntoSortedBuffer(&mut buffer.borrow_mut(), entry.clone());
        let mut map = map.borrow_mut();
        InsertEntryIntoSortedBuffer(map.entry(entry.name().to_string()).or_default(), entry.clone());
    }

    /// UserTiming::ClearPerformanceEntries (performance_user_timing.cc:
    /// 357-378).
    fn ClearPerformanceEntries(
        &self,
        map: &RefCell<HashMap<String, Vec<Rc<PerformanceEntry>>>>,
        buffer: &RefCell<Vec<Rc<PerformanceEntry>>>,
        name: Option<&str>,
    ) {
        let Some(name) = name else {
            map.borrow_mut().clear();
            let removed = std::mem::take(&mut *buffer.borrow_mut());
            self.trace_removed.borrow_mut().extend(removed);
            return;
        };
        if let Some(removed) = map.borrow_mut().remove(name) {
            buffer.borrow_mut().retain(|entry| entry.name() != name);
            self.trace_removed.borrow_mut().extend(removed);
        }
    }

    /// Serialize a User Timing detail (SerializedScriptValue::Serialize in
    /// PerformanceMark::Create / PerformanceMeasure::Create).
    fn SerializeDetail(
        invocation: &dyn ScriptInvocation,
        detail: Option<Value>,
    ) -> Result<UserTimingDetail, PerformanceError> {
        let serialized = match detail {
            None => None,
            Some(detail) => Some(
                invocation
                    .SerializeForStorage(&detail)
                    .map_err(PerformanceError::Script)?,
            ),
        };
        Ok(UserTimingDetail::new(serialized))
    }

    /// PerformanceMark::Create (performance_mark.cc:39-104), also the
    /// `new PerformanceMark()` constructor (which does not add the mark to
    /// the timeline): a negative startTime throws, a PerformanceTiming
    /// attribute name is a SyntaxError, the detail is serialized. `now` is
    /// Performance::now() (the mark's start without a startTime).
    pub fn CreateMark(
        &self,
        invocation: &dyn ScriptInvocation,
        name: String,
        start_time: Option<f64>,
        detail: Option<Value>,
        now: f64,
    ) -> Result<Rc<PerformanceEntry>, PerformanceError> {
        let start = match start_time {
            Some(start) if start < 0.0 => {
                return Err(PerformanceError::TypeError(format!(
                    "'{name}' cannot have a negative start time."
                )));
            }
            Some(start) => start,
            None => now,
        };
        if IsPerformanceTimingAttributeName(&name) {
            return Err(PerformanceError::DOMException(
                "SyntaxError",
                format!(
                    "'{name}' is part of the PerformanceTiming interface, and cannot be used as a mark name."
                ),
            ));
        }
        let detail = Self::SerializeDetail(invocation, detail)?;
        Ok(self.CreateEntry(name, start, 0.0, PerformanceEntryKind::Mark(detail)))
    }

    /// Performance::mark (performance.cc:882-1026): PerformanceMark::Create,
    /// UserTiming::AddMarkToPerformanceTimeline (performance_user_timing.cc:
    /// 75-128, without its trace event), then the observers. The
    /// DocumentLoader timing marks (mark_fully_loaded, mark_fully_visible,
    /// mark_interactive), the feature-usage marks and the parser-yield
    /// marks have no Rechrom consumer.
    pub fn Mark(
        &self,
        invocation: &dyn ScriptInvocation,
        name: String,
        start_time: Option<f64>,
        detail: Option<Value>,
        now: f64,
    ) -> Result<Rc<PerformanceEntry>, PerformanceError> {
        let entry = self.CreateMark(invocation, name, start_time, detail, now)?;
        Self::InsertPerformanceEntry(&self.marks_map, &self.marks_buffer, &entry);
        self.Retained(&entry);
        self.NotifyObserversOfEntry(&entry);
        Ok(entry)
    }

    /// Performance::clearMarks (performance.cc:1075-1077).
    pub fn ClearMarks(&self, name: Option<&str>) {
        self.ClearPerformanceEntries(&self.marks_map, &self.marks_buffer, name);
    }

    /// Performance::clearMeasures (performance.cc:1204-1206).
    pub fn ClearMeasures(&self, name: Option<&str>) {
        self.ClearPerformanceEntries(&self.measures_map, &self.measures_buffer, name);
    }

    /// UserTiming::FindExistingMarkStartTime (performance_user_timing.cc:
    /// 146-191).
    fn FindExistingMarkStartTime(
        &self,
        name: &str,
        timing: Option<&dyn PerformanceTimingAttributes>,
    ) -> Result<f64, PerformanceError> {
        if let Some(mark) = self.marks_map.borrow().get(name).and_then(|marks| marks.last()) {
            return Ok(mark.startTime());
        }
        if !IsPerformanceTimingAttributeName(name) {
            return Err(PerformanceError::DOMException(
                "SyntaxError",
                format!("The mark '{name}' does not exist."),
            ));
        }
        let Some(timing) = timing else {
            return Err(PerformanceError::TypeError(format!(
                "When converting a mark name ('{name}') to a timestamp given a name that is a read only attribute in the PerformanceTiming interface, the global object has to be a Window object."
            )));
        };
        let value = timing.GetNamedAttribute(name);
        if value == 0 {
            return Err(PerformanceError::DOMException(
                "InvalidAccessError",
                format!(
                    "'{name}' is empty: either the event hasn't happened yet, or it would provide cross-origin timing information."
                ),
            ));
        }
        Ok(value as f64 - timing.navigationStart() as f64)
    }

    /// UserTiming::GetTimeOrFindMarkTime (performance_user_timing.cc:
    /// 193-213).
    fn GetTimeOrFindMarkTime(
        &self,
        measure_name: &str,
        mark_or_time: &MarkOrTime,
        timing: Option<&dyn PerformanceTimingAttributes>,
    ) -> Result<f64, PerformanceError> {
        match mark_or_time {
            MarkOrTime::Time(time) if *time < 0.0 => Err(PerformanceError::TypeError(format!(
                "'{measure_name}' cannot have a negative time stamp."
            ))),
            MarkOrTime::Time(time) => Ok(*time),
            MarkOrTime::Mark(name) => self.FindExistingMarkStartTime(name, timing),
        }
    }

    /// Performance::MeasureWithDetail (performance.cc:1188-1202) over
    /// UserTiming::Measure (performance_user_timing.cc:228-309, without its
    /// trace events) and PerformanceMeasure::Create (performance_measure.cc:
    /// 30-53). MeasureInternal's argument checks are the binding's.
    #[allow(clippy::too_many_arguments)]
    pub fn Measure(
        &self,
        invocation: &dyn ScriptInvocation,
        name: String,
        start: Option<MarkOrTime>,
        duration: Option<f64>,
        end: Option<MarkOrTime>,
        detail: Option<Value>,
        now: f64,
        timing: Option<&dyn PerformanceTimingAttributes>,
    ) -> Result<Rc<PerformanceEntry>, PerformanceError> {
        let mut start_time = match &start {
            Some(start) => self.GetTimeOrFindMarkTime(&name, start, timing)?,
            None => 0.0,
        };
        let mut end_time = match &end {
            Some(end) => self.GetTimeOrFindMarkTime(&name, end, timing)?,
            None => now,
        };
        if let Some(duration) = duration {
            if start.is_none() {
                start_time = end_time - duration;
            } else {
                end_time = start_time + duration;
            }
        }
        let detail = Self::SerializeDetail(invocation, detail)?;
        let entry = self.CreateEntry(
            name,
            start_time,
            end_time - start_time,
            PerformanceEntryKind::Measure(detail),
        );
        Self::InsertPerformanceEntry(&self.measures_map, &self.measures_buffer, &entry);
        self.Retained(&entry);
        self.NotifyObserversOfEntry(&entry);
        Ok(entry)
    }

    // ---------------------------------------------------- PerformanceObserver

    /// Performance::RegisterPerformanceObserver (performance.cc:1216-1219).
    pub fn RegisterPerformanceObserver(&self, observer: &Rc<PerformanceObserver>) {
        self.observer_filter_options
            .set(self.observer_filter_options.get() | observer.FilterOptions());
        let registered = self.observers.borrow().iter().any(|o| Rc::ptr_eq(o, observer));
        if !registered {
            self.observers.borrow_mut().push(observer.clone());
        }
    }
    /// Performance::UnregisterPerformanceObserver (performance.cc:1221-1225).
    pub fn UnregisterPerformanceObserver(&self, observer: &Rc<PerformanceObserver>) {
        self.observers.borrow_mut().retain(|o| !Rc::ptr_eq(o, observer));
        self.UpdatePerformanceObserverFilterOptions();
    }
    /// Performance::UpdatePerformanceObserverFilterOptions
    /// (performance.cc:1227-1232).
    pub fn UpdatePerformanceObserverFilterOptions(&self) {
        let options = self
            .observers
            .borrow()
            .iter()
            .fold(entry_type::kInvalid, |options, o| options | o.FilterOptions());
        self.observer_filter_options.set(options);
    }
    /// Performance::HasObserverFor (performance.cc:1272-1275).
    pub fn HasObserverFor(&self, filter_type: PerformanceEntryTypeMask) -> bool {
        self.observer_filter_options.get() & filter_type != 0
    }
    /// Performance::NotifyObserversOfEntry (performance.cc:1234-1245) with
    /// PerformanceObserver::EnqueuePerformanceEntry
    /// (performance_observer.cc:376-382).
    pub fn NotifyObserversOfEntry(&self, entry: &Rc<PerformanceEntry>) {
        let observers = self.observers.borrow().clone();
        for observer in observers {
            if observer.FilterOptions() & entry.EntryTypeEnum() != 0 && observer.CanObserve(entry) {
                observer.performance_entries.borrow_mut().push(entry.clone());
                self.ActivateObserver(&observer);
            }
        }
    }
    /// Performance::ActivateObserver (performance.cc:1277-1284).
    pub fn ActivateObserver(&self, observer: &Rc<PerformanceObserver>) {
        if self.active_observers.borrow().is_empty() {
            self.delivery_task_requested.set(true);
        }
        self.suspended_observers
            .borrow_mut()
            .retain(|o| !Rc::ptr_eq(o, observer));
        let active = self.active_observers.borrow().iter().any(|o| Rc::ptr_eq(o, observer));
        if !active {
            self.active_observers.borrow_mut().push(observer.clone());
        }
    }
    /// Performance::SuspendObserver (performance.cc:1286-1293), from
    /// PerformanceObserver::ContextLifecycleStateChanged when the Window
    /// is paused (performance_observer.cc:400-406; the running state
    /// calls [`Self::ActivateObserver`]).
    pub fn SuspendObserver(&self, observer: &Rc<PerformanceObserver>) {
        let removed = {
            let mut active = self.active_observers.borrow_mut();
            match active.iter().position(|o| Rc::ptr_eq(o, observer)) {
                Some(index) => {
                    active.remove(index);
                    true
                }
                None => false,
            }
        };
        if removed {
            self.suspended_observers.borrow_mut().push(observer.clone());
        }
    }
    /// Whether `deliver_observations_timer_` was started since the last
    /// call: the facade then posts the delivery task (a zero-delay task on
    /// the Window's task source, TaskType::kPerformanceTimeline).
    pub fn TakeDeliveryTaskRequest(&self) -> bool {
        self.delivery_task_requested.replace(false)
    }
    /// Performance::DeliverObservationsTimerFired (performance.cc:
    /// 1295-1307) with PerformanceObserver::Deliver (performance_observer.cc:
    /// 394-408): the active observers are swapped out; each with queued
    /// entries yields its callback invocation, in activation order. The
    /// facade invokes them in order, reporting each exception.
    pub fn DeliverObservationsTimerFired(&self) -> Vec<PerformanceObserverDelivery> {
        let observers = std::mem::take(&mut *self.active_observers.borrow_mut());
        let mut deliveries = Vec::new();
        for observer in observers {
            let dropped = if observer.RequiresDroppedEntries() {
                Some(self.GetDroppedEntriesForTypes(observer.FilterOptions()))
            } else {
                None
            };
            let entries = observer.TakeRecords();
            if entries.is_empty() {
                continue;
            }
            observer.requires_dropped_entries.set(false);
            deliveries.push(PerformanceObserverDelivery {
                observer,
                entries: PerformanceObserverEntryList::new(entries),
                dropped_entries_count: dropped,
            });
        }
        deliveries
    }
    /// Performance::GetDroppedEntriesForTypes (performance.cc:1309-1316).
    pub fn GetDroppedEntriesForTypes(&self, types: PerformanceEntryTypeMask) -> u64 {
        let counts = self.dropped_entries_count.borrow();
        DROPPABLE_ENTRY_TYPES
            .iter()
            .filter(|t| types & **t != 0)
            .map(|t| counts.get(t).copied().unwrap_or(0))
            .sum()
    }

    /// PerformanceObserver::supportedEntryTypeMask for a Window
    /// (performance_observer.cc:59-104) with its runtime features off
    /// (BackForwardCacheRestorationPerformanceEntry, SoftNavigation
    /// Heuristics, ContainerTiming, ScrollPerformanceTiming).
    pub fn SupportedEntryTypeMask() -> PerformanceEntryTypeMask {
        use entry_type::*;
        kMark
            | kMeasure
            | kResource
            | kNavigation
            | kLongTask
            | kPaint
            | kEvent
            | kFirstInput
            | kElement
            | kLayoutShift
            | kLargestContentfulPaint
            | kVisibilityState
            | kLongAnimationFrame
    }
    /// PerformanceObserver::supportedEntryTypes (performance_observer.cc:
    /// 106-200): the supported names in alphabetical order.
    pub fn SupportedEntryTypes() -> Vec<&'static str> {
        let mask = Self::SupportedEntryTypeMask();
        let mut names: Vec<&'static str> = ENTRY_TYPE_ORDER
            .iter()
            .filter(|t| mask & **t != 0)
            .map(|t| EntryTypeName(*t))
            .collect();
        names.sort_unstable();
        names
    }

    /// PerformanceObserver::observe (performance_observer.cc:218-361) after
    /// the dictionary conversion. The console warnings (unsupported types,
    /// buffered with entryTypes) are not reported.
    pub fn Observe(
        &self,
        observer: &Rc<PerformanceObserver>,
        init: ObserveOptions,
    ) -> Result<(), PerformanceError> {
        let supported = Self::SupportedEntryTypeMask();
        let mut is_buffered = false;
        if let Some(entry_types) = init.entry_types {
            if init.entry_type.is_some() {
                return Err(PerformanceError::TypeError(
                    "An observe() call must not include both entryTypes and type arguments.".into(),
                ));
            }
            if observer.observer_type.get() == PerformanceObserverType::TypeObserver {
                return Err(PerformanceError::DOMException(
                    "InvalidModificationError",
                    "This PerformanceObserver has performed observe({type:...}, therefore it cannot perform observe({entryTypes:...})".into(),
                ));
            }
            observer
                .observer_type
                .set(PerformanceObserverType::EntryTypesObserver);
            let types = entry_types
                .iter()
                .map(|name| ToEntryTypeEnum(name))
                .filter(|t| supported & *t != 0)
                .fold(entry_type::kInvalid, |types, t| types | t);
            if types == entry_type::kInvalid {
                return Ok(());
            }
            observer.filter_options.set(types);
        } else {
            let Some(name) = init.entry_type else {
                return Err(PerformanceError::TypeError(
                    "An observe() call must include either entryTypes or type arguments.".into(),
                ));
            };
            if observer.observer_type.get() == PerformanceObserverType::EntryTypesObserver {
                return Err(PerformanceError::DOMException(
                    "InvalidModificationError",
                    "This observer has performed observe({entryTypes:...}, therefore it cannot perform observe({type:...})".into(),
                ));
            }
            observer
                .observer_type
                .set(PerformanceObserverType::TypeObserver);
            let entry_type = ToEntryTypeEnum(&name);
            if supported & entry_type == 0 {
                return Ok(());
            }
            if init.buffered {
                let buffered = self.GetBufferedEntriesByType(&name);
                let mut entries = observer.performance_entries.borrow_mut();
                entries.extend(buffered);
                entries.sort_by(PerformanceEntry::StartTimeCompareLessThan);
                is_buffered = true;
            }
            if entry_type == entry_type::kEvent {
                if let Some(threshold) = init.duration_threshold {
                    observer.duration_threshold.set(threshold.max(16.0));
                }
            }
            observer
                .filter_options
                .set(observer.filter_options.get() | entry_type);
        }
        observer.requires_dropped_entries.set(true);
        if observer.is_registered.get() {
            self.UpdatePerformanceObserverFilterOptions();
        } else {
            self.RegisterPerformanceObserver(observer);
        }
        observer.is_registered.set(true);
        if is_buffered {
            self.ActivateObserver(observer);
        }
        Ok(())
    }

    /// PerformanceObserver::disconnect (performance_observer.cc:362-368).
    pub fn Disconnect(&self, observer: &Rc<PerformanceObserver>) {
        observer.performance_entries.borrow_mut().clear();
        self.UnregisterPerformanceObserver(observer);
        observer.is_registered.set(false);
        observer.filter_options.set(entry_type::kInvalid);
    }
}

/// DOMWindowPerformance::performance always returns one EventTarget.
/// The clock has no entry buffers until the profile installs the timeline.
#[derive(Default)]
pub struct Performance {
    event_target: OnceCell<Rc<EventTarget>>,
    timeline: [Option<Box<PerformanceTimeline>>; super::TIMELINE_AVAILABLE as usize],
}

impl Performance {
    pub(crate) fn new(enabled: bool) -> Self {
        Self {
            event_target: OnceCell::new(),
            timeline: std::array::from_fn(|_| enabled.then(Box::default)),
        }
    }

    pub(crate) fn Timeline(&self) -> Option<&PerformanceTimeline> {
        self.timeline.first()?.as_deref()
    }

    /// Bind the EventTarget of the Window's Performance wrapper (once).
    pub fn BindEventTarget(&self, target: Rc<EventTarget>) {
        let _ = self.event_target.set(target);
    }
    pub fn HasEventTarget(&self) -> bool {
        self.event_target.get().is_some()
    }
}

impl ScriptNativeObject for Performance {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Performance"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        self.event_target.get().cloned()
    }
    // WindowPerformance::Trace traces event_counts_.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(counts) = self.Timeline().and_then(|timeline| timeline.event_counts.get()) {
            visit(counts.clone() as Rc<dyn ScriptNativeObject>);
        }
    }
}
