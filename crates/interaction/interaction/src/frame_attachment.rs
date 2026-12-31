//! What `InteractionEngine::Attach` hands a frame: Blink's LocalFrame
//! constructor takes its FrameLoaderClient (LocalFrameClient), its Page (and
//! through it the ChromeClient), its FrameScheduler and its frame tree, and
//! creates EventHandler, FrameSelection, Editor and the rest from them
//! (local_frame.cc LocalFrame::LocalFrame). [`FrameAttachment`] carries those
//! services as the frame's four upward doors plus the shared editing state
//! Paint reads and the Window's listener invoker.
//!
//! Until every unit reads the new doors directly, an attached frame's
//! Interaction is also bound to the facade's older ChromeClient /
//! FrameScheduler through [`AttachedFrameClients`], which answers them from
//! the new doors and keeps the old typed task payloads in the frame's
//! `FrameTaskQueue` (the scheduler sees only handles).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/frame/local_frame.cc (constructor,
//! DidAttachDocument), core/frame/local_frame_client.h,
//! core/page/chrome_client.h, platform/scheduler/public/frame_scheduler.h.
#![allow(non_snake_case)]

use std::{io, rc::Rc, time::Duration};

use crate::frame_host::{FrameTask, FrameTaskHandle, FrameTaskType};
use crate::frame_tasks::FrameTaskQueue;
use crate::interaction_contract::InteractionOutput;
use interaction_default::core::frame::local_frame_client::LocalFrameClient;
use interaction_hit_testing::frame::{
    ChromeClient as FrameChromeClient, FrameHost, FrameHostBinding,
    FrameScheduler as FrameTaskScheduler, InteractionFrameId, InteractionTextSettings,
    ScrollbarGesture,
};
use interaction_input::base::time::time::TimeTicks;

/// The Page's one output sink: every frame's `InteractionOutput` leaves
/// through it with the frame that produced it, so the embedder applies DOM
/// and state mutations the same way for every frame.
pub type PageOutputSink = Rc<dyn Fn(InteractionFrameId, InteractionOutput)>;

/// The services one frame's Interaction is created with
/// (`InteractionEngine::Attach`).
#[derive(Clone)]
pub struct FrameAttachment {
    /// The frame tree's owner doors (LocalFrame / LocalFrameView / Page /
    /// FrameTree), shared by every frame of the Page.
    pub host: Rc<dyn FrameHost>,
    /// Page::GetChromeClient.
    pub chrome: Rc<dyn FrameChromeClient>,
    /// LocalFrame::Client (the frame's LocalFrameClient).
    pub client: Rc<dyn LocalFrameClient>,
    /// LocalFrame::GetFrameScheduler.
    pub scheduler: Rc<dyn FrameTaskScheduler>,
    /// The frame's FrameSelection / FrameCaret / DragCaret paint state
    /// Paint reads (only Interaction writes it).
    pub editing: Rc<layout::values::LayoutEditingState>,
    /// LocalFrame::GetEventHandlerRegistry (local_frame.cc: LocalFrame::
    /// LocalFrame creates event_handler_registry_ for a local root only, and
    /// every frame returns LocalFrameRoot()'s): the local root's registry,
    /// shared by all its frames and owned by the local root's frame owner,
    /// which EventTarget listener changes update and EventHandler reaches
    /// through its LocalFrame.
    pub event_handler_registry: Rc<crate::events::EventHandlerRegistryTargets>,
}

impl FrameAttachment {
    pub(crate) fn Binding(&self, frame: InteractionFrameId) -> FrameHostBinding {
        FrameHostBinding {
            frame,
            host: self.host.clone(),
        }
    }
}

/// The facade's older per-frame ChromeClient and FrameScheduler of a frame
/// attached through `InteractionEngine::Attach`, answered by the frame's new
/// doors. Typed task bodies stay in the frame's `FrameTaskQueue`; the
/// scheduler takes handle-only tasks and the embedder runs them back
/// through `InteractionMutation::RunTask`.
pub(crate) struct AttachedFrameClients {
    pub(crate) chrome: Rc<dyn FrameChromeClient>,
    pub(crate) scheduler: Rc<dyn FrameTaskScheduler>,
    pub(crate) tasks: Rc<FrameTaskQueue>,
}

impl crate::frame_host::ChromeClient for AttachedFrameClients {
    fn InteractionTextSettings(&self) -> Option<InteractionTextSettings> {
        FrameChromeClient::InteractionTextSettings(&*self.chrome)
    }
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]> {
        FrameChromeClient::MultipleOptionsSelectedText(&*self.chrome, count)
    }
    fn HasExistingAXObjectCache(&self) -> bool {
        FrameChromeClient::HasExistingAXObjectCache(&*self.chrome)
    }
    fn HasOpenedPopup(&self) -> bool {
        FrameChromeClient::HasOpenedPopup(&*self.chrome)
    }
    fn OpenPopupMenu(
        &self,
        frame: InteractionFrameId,
        request: interaction_hit_testing::frame::PopupMenuRequest,
    ) -> bool {
        FrameChromeClient::OpenPopupMenu(&*self.chrome, frame, request)
    }
    fn ClosePopupMenu(&self, frame: InteractionFrameId, document: u128, select: u64) {
        FrameChromeClient::ClosePopupMenu(&*self.chrome, frame, document, select)
    }
}

impl crate::frame_host::FrameScheduler for AttachedFrameClients {
    fn PostTask(
        &self,
        frame: InteractionFrameId,
        task_type: FrameTaskType,
        task: FrameTask,
        delay: Duration,
    ) -> io::Result<FrameTaskHandle> {
        self.tasks
            .Post(&*self.scheduler, frame, task_type, task, delay)
    }
    fn CancelTask(&self, frame: InteractionFrameId, handle: FrameTaskHandle) {
        self.tasks.Cancel(&*self.scheduler, frame, handle)
    }
    fn MonotonicTimeMicros(&self) -> i64 {
        FrameTaskScheduler::Now(&*self.scheduler).ToInternalValue()
    }
    fn ScheduleVisualUpdate(&self, frame: InteractionFrameId) {
        FrameTaskScheduler::ScheduleVisualUpdate(&*self.scheduler, frame)
    }
    fn PostInputToImpl(&self, request: ScrollbarGesture) -> io::Result<()> {
        FrameTaskScheduler::PostInputToImpl(&*self.scheduler, request)
    }
    fn AnimationTime(
        &self,
    ) -> Option<interaction_scrolling::core::frame::local_frame_scroll::TimeTicks> {
        FrameTaskScheduler::AnimationTime(&*self.scheduler)
    }
}

/// Event::timeStamp's clock (EventClock) of an attached frame: its
/// FrameScheduler's event clock.
pub(crate) struct SchedulerEventClock(pub(crate) Rc<dyn FrameTaskScheduler>);

impl interaction_event_dispatch::core::dom::events::event::EventClock for SchedulerEventClock {
    fn Now(&self) -> TimeTicks {
        FrameTaskScheduler::Now(&*self.0)
    }
}
