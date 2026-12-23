//! OS drag session packets. The operation and feedback token remain shared
//! with the native offer until the host replies or cancels.
use interaction::{embedder::drag::SystemDragRequest, mutation::DragOperation};
use std::{sync::Arc, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Enter,
    Over,
    Drop,
    Leave,
}

#[derive(Clone)]
pub struct Start {
    pub document: (u64, u64),
    pub request: Arc<SystemDragRequest>,
    pub origin: (f64, f64),
    pub reply: Arc<dyn Fn(Completion) + Send + Sync>,
}
impl std::fmt::Debug for Start {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeDragStart")
            .field("document", &self.document)
            .field("pointer_id", &self.request.pointer_id)
            .finish_non_exhaustive()
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Failure {
    Unsupported,
    InvalidPayload,
    BusyOrUnavailable,
}
#[derive(Clone, Copy, Debug)]
pub enum Outcome {
    Ended(DragOperation),
    Cancelled,
    Failed(Failure),
}
#[derive(Clone, Debug)]
pub struct Completion {
    pub document: (u64, u64),
    pub pointer_id: i32,
    pub position: Option<(f32, f32)>,
    /// Wayland does not expose a global drop coordinate to its drag source.
    pub screen_position: Option<(f32, f32)>,
    pub completed_at: Instant,
    pub outcome: Outcome,
}
impl Start {
    pub fn fail(self, failure: Failure) {
        self.complete_unlocated(Outcome::Failed(failure));
    }
    pub fn complete(self, position: (f32, f32), screen_position: (f32, f32), outcome: Outcome) {
        self.complete_with_positions(Some(position), Some(screen_position), outcome);
    }
    pub fn complete_unlocated(self, outcome: Outcome) {
        self.complete_with_positions(None, None, outcome);
    }
    fn complete_with_positions(
        self,
        position: Option<(f32, f32)>,
        screen_position: Option<(f32, f32)>,
        outcome: Outcome,
    ) {
        (self.reply)(Completion {
            document: self.document,
            pointer_id: self.request.pointer_id,
            position: position.map(|position| {
                (
                    position.0 - self.origin.0 as f32,
                    position.1 - self.origin.1 as f32,
                )
            }),
            screen_position,
            completed_at: Instant::now(),
            outcome,
        });
    }
}
/// Host target packet after native platform conversion. The native feedback
/// owner is independent of Page lifetime and never contains a DOM callback.
#[derive(Clone)]
pub struct Target {
    pub phase: Phase,
    pub data: Option<Arc<interaction::embedder::drag::WebDragData>>,
    pub position: (f32, f32),
    pub screen_position: Option<(f32, f32)>,
    pub modifiers: i32,
    pub source_operations: u32,
    pub operation: Arc<std::sync::atomic::AtomicU32>,
    /// Monotonic host request identity. Every routed enter/update/leave/drop
    /// publishes its token before enqueueing the Page command; a late reply
    /// from an older surface may not overwrite feedback for the newer target.
    pub request_token: u64,
    pub feedback_generation: Arc<std::sync::atomic::AtomicU64>,
    pub observed_at: Instant,
}
impl Target {
    pub fn for_request(mut self) -> Self {
        static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let token = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.feedback_generation
            .store(token, std::sync::atomic::Ordering::Release);
        self.request_token = token;
        self
    }
}
