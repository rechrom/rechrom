//! PerformanceObserver and PerformanceObserverEntryList (Chromium
//! core/timing/performance_observer.{h,cc} and
//! performance_observer_entry_list.cc at 6c1d401f).
//!
//! The observer retains its callback as a traced script value and its
//! queued entries; the Window's [`super::PerformanceTimeline`] registers it,
//! enqueues the entries it observes and activates it for delivery. The
//! callback is invoked by the facade with the [`PerformanceObserverDelivery`]
//! the timeline's delivery task returns (V8PerformanceObserverCallback::
//! InvokeAndReportException runs in the facade's script invocation).

use super::entry::{
    entry_type::*, PerformanceEntry, PerformanceEntryTypeMask, ToEntryTypeEnum,
};
use interaction::dispatch::bindings::script_invocation::{ScriptNativeObject, Value};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::Rc,
};

/// PerformanceObserver::kDefaultDurationThreshold
/// (performance_observer.h:42).
pub const DEFAULT_DURATION_THRESHOLD: f64 = 104.0;

/// PerformanceObserver::PerformanceObserverType (performance_observer.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerformanceObserverType {
    Unknown,
    EntryTypesObserver,
    TypeObserver,
}

/// PerformanceObserver (performance_observer.h:30-99).
pub struct PerformanceObserver {
    /// `callback_` (V8PerformanceObserverCallback), traced.
    callback: Value,
    pub(super) performance_entries: RefCell<Vec<Rc<PerformanceEntry>>>,
    pub(super) filter_options: Cell<PerformanceEntryTypeMask>,
    pub(super) observer_type: Cell<PerformanceObserverType>,
    pub(super) is_registered: Cell<bool>,
    pub(super) duration_threshold: Cell<f64>,
    pub(super) requires_dropped_entries: Cell<bool>,
}

impl PerformanceObserver {
    /// PerformanceObserver::PerformanceObserver (performance_observer.cc:
    /// 203-216), created by PerformanceObserver::Create for the Window.
    pub fn new(callback: Value) -> Rc<Self> {
        Rc::new(Self {
            callback,
            performance_entries: RefCell::new(Vec::new()),
            filter_options: Cell::new(kInvalid),
            observer_type: Cell::new(PerformanceObserverType::Unknown),
            is_registered: Cell::new(false),
            duration_threshold: Cell::new(DEFAULT_DURATION_THRESHOLD),
            requires_dropped_entries: Cell::new(false),
        })
    }
    pub fn Callback(&self) -> &Value {
        &self.callback
    }
    pub fn FilterOptions(&self) -> PerformanceEntryTypeMask {
        self.filter_options.get()
    }
    pub fn RequiresDroppedEntries(&self) -> bool {
        self.requires_dropped_entries.get()
    }
    /// PerformanceObserver::CanObserve (performance_observer.cc:384-388).
    pub fn CanObserve(&self, entry: &PerformanceEntry) -> bool {
        if entry.EntryTypeEnum() != kEvent {
            return true;
        }
        entry.duration() >= self.duration_threshold.get()
    }
    /// PerformanceObserver::takeRecords (performance_observer.cc:370-374).
    pub fn TakeRecords(&self) -> Vec<Rc<PerformanceEntry>> {
        std::mem::take(&mut *self.performance_entries.borrow_mut())
    }
    /// PerformanceObserver::HasPendingActivity (performance_observer.cc:
    /// 390-392): a registered observer keeps its wrapper alive.
    pub fn HasPendingActivity(&self) -> bool {
        self.is_registered.get()
    }
}

impl ScriptNativeObject for PerformanceObserver {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "PerformanceObserver"
    }
    // PerformanceObserver::Trace (performance_observer.cc:410-416).
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        visit(self.callback.clone());
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        for entry in self.performance_entries.borrow().iter() {
            visit(entry.clone() as Rc<dyn ScriptNativeObject>);
        }
    }
}

/// One observer's callback invocation, built by
/// `PerformanceTimeline::DeliverObservationsTimerFired`
/// (PerformanceObserver::Deliver, performance_observer.cc:394-408): the
/// facade wraps `observer` and `entries`, and invokes the callback with
/// `(entries, observer, {droppedEntriesCount})` and `this` = the observer,
/// reporting an exception.
pub struct PerformanceObserverDelivery {
    pub observer: Rc<PerformanceObserver>,
    pub entries: Rc<PerformanceObserverEntryList>,
    /// PerformanceObserverCallbackOptions.droppedEntriesCount, set only on
    /// the first delivery after observe().
    pub dropped_entries_count: Option<u64>,
}

/// PerformanceObserverEntryList (performance_observer_entry_list.h).
pub struct PerformanceObserverEntryList {
    performance_entries: Vec<Rc<PerformanceEntry>>,
}

impl PerformanceObserverEntryList {
    pub fn new(performance_entries: Vec<Rc<PerformanceEntry>>) -> Rc<Self> {
        Rc::new(Self {
            performance_entries,
        })
    }
    fn Sorted(mut entries: Vec<Rc<PerformanceEntry>>) -> Vec<Rc<PerformanceEntry>> {
        entries.sort_by(PerformanceEntry::StartTimeCompareLessThan);
        entries
    }
    /// performance_observer_entry_list.cc:18-26.
    pub fn getEntries(&self) -> Vec<Rc<PerformanceEntry>> {
        Self::Sorted(self.performance_entries.clone())
    }
    /// performance_observer_entry_list.cc:28-45.
    pub fn getEntriesByType(&self, entry_type: &str) -> Vec<Rc<PerformanceEntry>> {
        let entry_type = ToEntryTypeEnum(entry_type);
        if entry_type == kInvalid {
            return Vec::new();
        }
        Self::Sorted(
            self.performance_entries
                .iter()
                .filter(|entry| entry.EntryTypeEnum() == entry_type)
                .cloned()
                .collect(),
        )
    }
    /// performance_observer_entry_list.cc:47-69 (`entry_type` None is the
    /// null AtomicString).
    pub fn getEntriesByName(&self, name: &str, entry_type: Option<&str>) -> Vec<Rc<PerformanceEntry>> {
        let entry_type = entry_type.map(ToEntryTypeEnum);
        if entry_type == Some(kInvalid) {
            return Vec::new();
        }
        Self::Sorted(
            self.performance_entries
                .iter()
                .filter(|entry| {
                    entry.name() == name
                        && entry_type.is_none_or(|entry_type| entry.EntryTypeEnum() == entry_type)
                })
                .cloned()
                .collect(),
        )
    }
}

impl ScriptNativeObject for PerformanceObserverEntryList {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "PerformanceObserverEntryList"
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        for entry in &self.performance_entries {
            visit(entry.clone() as Rc<dyn ScriptNativeObject>);
        }
    }
}
