//! WindowOrWorkerGlobalScope timers: Blink DOMTimer and its per-Window
//! DOMTimerCoordinator (core/frame/dom_timer.cc, dom_window_timers.cc at
//! 6c1d401f). Moved from crates/script/webapi/webapi/src/window_bindings.rs; the
//! facade's Window bindings dispatch setTimeout/setInterval/clear* here and
//! select the due timer as one of its task sources.

use javascript::javascript_runtime::HostValue;
use std::collections::{BTreeSet, HashMap};
use std::time::Instant;
use webapi_bindings::arguments::milliseconds;

// Blink DOMTimer uses the same values. Timers installed by deeply nested
// timer callbacks must stop behaving like an unrestricted busy loop.
pub const MAX_TIMER_NESTING_LEVEL: u32 = 6;
pub const MINIMUM_NESTED_TIMER_INTERVAL_MS: f64 = 4.0;

#[derive(Clone)]
pub struct Timer {
    pub id: u64,
    pub callback: HostValue,
    pub arguments: Vec<HostValue>,
    pub due: Instant,
    pub interval_ms: f64,
    pub repeating: bool,
    pub nesting_level: u32,
    /// The timer task's EnqueueOrder, taken when it becomes due
    /// (TaskQueueImpl::MoveReadyDelayedTasksToWorkQueue); None until then.
    pub enqueue_order: Option<u64>,
}

/// The Window's installed timers, keyed by their script-visible id, with an
/// exact deadline/id index of the live entries.
#[derive(Default)]
pub struct WindowTimers {
    timers: HashMap<u64, Timer>,
    timer_deadlines: BTreeSet<(Instant, u64)>,
    timer_nesting_level: u32,
}

impl WindowTimers {
    pub fn new() -> Self {
        Self::default()
    }

    /// DOMTimer::DOMTimer for an id the Window already allocated. `callback`
    /// is a validated function or source string; `delay` is the second
    /// argument as passed.
    pub fn Install(
        &mut self,
        id: u64,
        callback: HostValue,
        arguments: Vec<HostValue>,
        delay: Option<&HostValue>,
        repeating: bool,
    ) {
        let delay = match delay {
            Some(HostValue::Number(n)) if n.is_finite() => n.clamp(0.0, 2147483647.0),
            _ => 0.0,
        };
        // Chromium's DOMTimer inherits the nesting level of the
        // currently firing timer and clamps levels above six to 4ms.
        // Keep setInterval's historical 1ms floor at low nesting.
        let nesting_level = self.timer_nesting_level.saturating_add(1);
        let delay = if nesting_level > MAX_TIMER_NESTING_LEVEL {
            delay.max(MINIMUM_NESTED_TIMER_INTERVAL_MS)
        } else {
            delay
        };
        let due = Instant::now() + milliseconds(delay);
        use browser_tracing::timeline as tl;
        tl::instant(tl::TIMELINE, "TimerInstall", &|| {
            tl::json!({"data":{"frame":tl::frame().id.to_string(), "timerId":id,
                "timeout":delay,"singleShot":!repeating}})
        });
        let replaced = self.timers.insert(
            id,
            Timer {
                id,
                callback,
                arguments,
                due,
                interval_ms: delay.max(1.0),
                repeating,
                nesting_level,
                enqueue_order: None,
            },
        );
        if let Some(timer) = replaced {
            self.timer_deadlines.remove(&(timer.due, id));
        }
        self.timer_deadlines.insert((due, id));
    }

    /// DOMTimer::RemoveByID.
    pub fn Remove(&mut self, id: u64) {
        use browser_tracing::timeline as tl;
        tl::instant(tl::TIMELINE, "TimerRemove", &|| {
            tl::json!({"data":{"frame":tl::frame().id.to_string(),"timerId":id}})
        });
        if let Some(timer) = self.timers.remove(&id) {
            self.timer_deadlines.remove(&(timer.due, id));
        }
    }

    pub fn Next(&self) -> Option<(u64, Instant)> {
        // HashMap iteration scans capacity, including slots left by cancelled
        // timers. Keep exact deadline/id ordering in a live-entry-only index.
        self.timer_deadlines.first().map(|&(due, id)| (id, due))
    }

    /// Take the earliest timer if it is due at `now`. A repeating timer is
    /// rescheduled (with DOMTimer's nesting clamp) before its callback runs,
    /// so the callback may cancel itself or install descendants.
    pub fn TakeDue(&mut self, now: Instant) -> Option<Timer> {
        let (id, due) = self.Next()?;
        if due > now {
            return None;
        }
        let mut timer = self.timers[&id].clone();
        self.timer_deadlines.remove(&(due, id));
        if timer.repeating {
            timer.nesting_level = timer.nesting_level.saturating_add(1);
            if timer.nesting_level == MAX_TIMER_NESTING_LEVEL + 1 {
                timer.interval_ms = timer.interval_ms.max(MINIMUM_NESTED_TIMER_INTERVAL_MS);
            }
            let next_due = Instant::now() + milliseconds(timer.interval_ms);
            let stored = self.timers.get_mut(&id).unwrap();
            stored.due = next_due;
            stored.interval_ms = timer.interval_ms;
            stored.nesting_level = timer.nesting_level;
            stored.enqueue_order = None;
            self.timer_deadlines.insert((next_due, id));
        } else {
            self.timers.remove(&id);
        }
        Some(timer)
    }

    /// The due timers without an EnqueueOrder yet, in due order: (due
    /// time, id). The task turn orders them with the other task sources'
    /// newly due tasks ([Self::SetEnqueueOrder]).
    pub fn DueUnordered(&self, now: Instant) -> Vec<(Instant, u64)> {
        self.timer_deadlines
            .iter()
            .take_while(|(due, _)| *due <= now)
            .filter(|(_, id)| self.timers.get(id).is_some_and(|timer| timer.enqueue_order.is_none()))
            .map(|&(due, id)| (due, id))
            .collect()
    }

    /// Give due timer `id` its EnqueueOrder.
    pub fn SetEnqueueOrder(&mut self, id: u64, order: u64) {
        if let Some(timer) = self.timers.get_mut(&id) {
            timer.enqueue_order.get_or_insert(order);
        }
    }

    /// The EnqueueOrder of the timer [`Self::TakeDue`] takes at `now`
    /// (the timer task queue's front task), if one is due.
    pub fn FrontOrder(&self, now: Instant) -> Option<u64> {
        let (id, due) = self.Next()?;
        if due > now {
            return None;
        }
        Some(self.timers.get(&id)?.enqueue_order.unwrap_or(u64::MAX))
    }

    /// Timer callbacks install descendants at the firing timer's inherited
    /// level; DOMTimer::Fired resets it after the microtask checkpoint.
    pub fn SetNestingLevel(&mut self, level: u32) {
        self.timer_nesting_level = level;
    }
    pub fn NestingLevel(&self) -> u32 {
        self.timer_nesting_level
    }

    pub fn IsEmpty(&self) -> bool {
        self.timers.is_empty()
    }
    pub fn Get(&self, id: u64) -> Option<&Timer> {
        self.timers.get(&id)
    }
    pub fn Len(&self) -> usize {
        self.timers.len()
    }
    pub fn DeadlineCount(&self) -> usize {
        self.timer_deadlines.len()
    }

    /// ExecutionContext destruction stops the timer task source.
    pub fn Clear(&mut self) {
        self.timers.clear();
        self.timer_deadlines.clear();
    }

    /// Test hook: move a live timer's deadline while keeping the index exact.
    #[doc(hidden)]
    pub fn SetDueForTesting(&mut self, id: u64, due: Instant) {
        let timer = self.timers.get_mut(&id).unwrap();
        self.timer_deadlines.remove(&(timer.due, id));
        timer.due = due;
        self.timer_deadlines.insert((due, id));
    }
}
