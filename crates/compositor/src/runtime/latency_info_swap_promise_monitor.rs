//! Source-aligned compositor-thread LatencyInfo swap-promise monitor.
//!
//! The registry owns only the external latency value and stable monitor ids.
//! Notification returns the real pinned SwapPromise to the current Host call;
//! it never retains a Host, tree, Page, or callback into compositor state.

use super::{
    execution::{EngineTask, EngineTaskQueue},
    host_owners::SwapPromise,
    input::{LatencyInfo, LatencyInfoSwapPromiseMonitor},
};
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplLatencyMonitorId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplWeak;
use compositor_scheduler::TimeTicks;
use crate::cc::trees::swap_promise::DidNotSwapAction;
use crate::cc::trees::swap_promise::DidNotSwapReason;
use crate::cc::trees::swap_promise::SwapPromise as SwapPromiseContract;
use crate::CompositorTypes;
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

#[derive(Clone, Default)]
pub(crate) struct LatencyMonitorRegistry {
    state: Arc<Mutex<BTreeMap<HostImplLatencyMonitorId, Option<LatencyInfo>>>>,
}
impl LatencyMonitorRegistry {
    pub(crate) fn Create(
        &self,
        latency: Option<&mut LatencyInfo>,
        owner: HostImplWeak,
        commands: EngineTaskQueue,
    ) -> Box<dyn compositor_trees::cc::trees::layer_tree_host_impl::services::HostLatencyInfoSwapPromiseMonitor> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let raw = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        assert_ne!(raw, 0, "latency monitor identity exhausted");
        let id = HostImplLatencyMonitorId(raw);
        assert!(self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, latency.map(|value| value.clone()))
            .is_none());
        Box::new(LatencyMonitor {
            id,
            owner,
            commands,
        })
    }

    pub(crate) fn Notify(
        &self,
        id: HostImplLatencyMonitorId,
    ) -> Option<Box<SwapPromise>> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let latency = state
            .get_mut(&id)
            .unwrap_or_else(|| panic!("unknown live latency monitor {}", id.0))
            .as_mut()?;
        if !latency.AddRenderingScheduledImpl() {
            return None;
        }
        let promise = LatencyInfoSwapPromise {
            latency: Some(latency.CloneForSwapPromise()),
        };
        Some(Box::new(SwapPromise(Box::new(promise))))
    }

    pub(crate) fn Remove(&self, id: HostImplLatencyMonitorId) {
        assert!(self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id)
            .is_some());
    }
}

struct LatencyMonitor {
    id: HostImplLatencyMonitorId,
    owner: HostImplWeak,
    commands: EngineTaskQueue,
}
impl compositor_trees::cc::trees::layer_tree_host_impl::services::HostLatencyInfoSwapPromiseMonitor for LatencyMonitor {
    fn identity(&self) -> HostImplLatencyMonitorId {
        self.id
    }
}
impl LatencyInfoSwapPromiseMonitor for LatencyMonitor {}
impl Drop for LatencyMonitor {
    fn drop(&mut self) {
        self.commands.Push(EngineTask::RemoveLatencyMonitor {
            owner: self.owner.clone(),
            id: self.id,
        });
    }
}

struct LatencyInfoSwapPromise {
    latency: Option<LatencyInfo>,
}
impl SwapPromiseContract<super::metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>>
    for LatencyInfoSwapPromise
{
    fn DidActivate(&mut self) {}

    fn WillSwap(
        &mut self,
        metadata: &mut super::metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
    ) {
        metadata.latency_info.push(
            self.latency
                .take()
                .expect("LatencyInfo WillSwap is single-shot"),
        );
    }

    fn DidSwap(&mut self) {}

    fn DidNotSwap(&mut self, _reason: DidNotSwapReason, _timestamp: TimeTicks) -> DidNotSwapAction {
        if let Some(latency) = self.latency.as_mut() {
            latency.Terminate();
        }
        DidNotSwapAction::BREAK_PROMISE
    }

    fn OnCommit(&mut self) {
        if let Some(latency) = self.latency.as_ref() {
            latency.TraceMainCommit();
        }
    }

    fn GetTraceId(&self) -> i64 {
        self.latency.as_ref().map_or(0, LatencyInfo::TraceId)
    }
}
