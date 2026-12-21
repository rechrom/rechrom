//! OffscreenCanvasPlaceholder, Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! platform/graphics/offscreen_canvas_placeholder.cc (the placeholder
//! registry GetPlaceholderCanvasRegistry / RegisterPlaceholderCanvas /
//! UnregisterPlaceholderCanvas, SetOffscreenCanvasResource and
//! OffscreenCanvasFrame) and the posting half of
//! platform/graphics/canvas_resource_dispatcher.cc
//! (CanvasResourceDispatcher::PostImageToPlaceholder ->
//! UpdatePlaceholderImage on the placeholder's thread).
//!
//! A canvas element whose control was transferred to an OffscreenCanvas
//! (HTMLCanvasElement.transferControlToOffscreen) is a placeholder: it shows
//! the frames its OffscreenCanvas pushes, wherever that canvas lives. The
//! OffscreenCanvas may move to a dedicated worker (structured transfer
//! carries the placeholder id, Blink's placeholder_canvas_id_), so the
//! placeholder is a thread-safe frame slot. The pushed frame is the
//! context's immutable snapshot ([`Canvas2DImage`], pixels shared by `Arc`):
//! it moves to the placeholder's thread by reference, never by copy, and
//! the placeholder shows the newest frame at its next paint.
//!
//! The registry is process-wide, as Blink's (a static map keyed by the
//! placeholder canvas's DOMNodeId): ids are allocated here and unique in the
//! process, so Pages never share a placeholder.
#![allow(non_snake_case)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use crate::canvas_pattern::Canvas2DImage;
use crate::offscreen_canvas::OffscreenCanvasFrame;

/// The placeholders by id (GetPlaceholderCanvasRegistry).
static PLACEHOLDERS: Mutex<BTreeMap<u64, Weak<OffscreenCanvasPlaceholder>>> =
    Mutex::new(BTreeMap::new());

/// The next placeholder id (Blink uses the canvas element's DOMNodeId, which
/// is process-unique; Rechrom's DOM node ids are per Document).
static NEXT_PLACEHOLDER_ID: AtomicU64 = AtomicU64::new(1);

/// The placeholder's thread wake: the embedding's document-thread wake that
/// runs the placeholder's Window turn (UpdatePlaceholderImage is posted to
/// the placeholder's main-thread task runner).
pub type PlaceholderFrameNotifier = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct PlaceholderState {
    /// placeholder_frame_ with its resource id (the frame revision).
    frame: Option<OffscreenCanvasFrame>,
    /// The last frame revision handed out (monotonic across the canvases
    /// that push to this placeholder, so a paint resource changes identity
    /// with every frame).
    revision: u64,
    /// A frame arrived from another thread and the placeholder's thread has
    /// not taken it (the posted UpdatePlaceholderImage task).
    unseen: bool,
}

/// OffscreenCanvasPlaceholder: the frame slot of one placeholder canvas.
pub struct OffscreenCanvasPlaceholder {
    id: u64,
    state: Mutex<PlaceholderState>,
    notifier: Mutex<Option<PlaceholderFrameNotifier>>,
}

impl OffscreenCanvasPlaceholder {
    /// RegisterPlaceholderCanvas: a new placeholder with a new id.
    pub fn Register() -> Arc<Self> {
        let id = NEXT_PLACEHOLDER_ID.fetch_add(1, Ordering::Relaxed);
        let placeholder = Arc::new(Self {
            id,
            state: Mutex::new(PlaceholderState::default()),
            notifier: Mutex::new(None),
        });
        PLACEHOLDERS
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(id, Arc::downgrade(&placeholder));
        placeholder
    }

    /// GetPlaceholderCanvasRegistry().at(placeholder_canvas_id): the live
    /// placeholder `id`, from any thread.
    pub fn FromId(id: u64) -> Option<Arc<Self>> {
        if id == 0 {
            return None;
        }
        let registry = PLACEHOLDERS.lock().unwrap_or_else(|error| error.into_inner());
        let placeholder = registry.get(&id).and_then(Weak::upgrade);
        drop(registry);
        placeholder
    }

    /// The placeholder's id (OffscreenCanvas::PlaceholderCanvasId as it
    /// crosses in a structured transfer).
    pub fn Id(&self) -> u64 {
        self.id
    }

    /// The placeholder's thread wake for frames pushed from another thread.
    pub fn SetFrameNotifier(&self, notifier: Option<PlaceholderFrameNotifier>) {
        *self.notifier.lock().unwrap_or_else(|error| error.into_inner()) = notifier;
    }

    /// CanvasResourceDispatcher::PostImageToPlaceholder ->
    /// OffscreenCanvasPlaceholder::SetOffscreenCanvasResource: `image`
    /// becomes the placeholder's frame. A push from another thread
    /// (`cross_thread`) marks the frame unseen and wakes the placeholder's
    /// thread; a push on the placeholder's own thread happens while it
    /// paints and needs neither.
    pub fn SetOffscreenCanvasResource(&self, image: Canvas2DImage, cross_thread: bool) {
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.revision += 1;
            let revision = state.revision;
            state.frame = Some(OffscreenCanvasFrame { image, revision });
            if cross_thread {
                state.unseen = true;
            }
        }
        if cross_thread {
            let notifier = self
                .notifier
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            if let Some(notifier) = notifier {
                notifier();
            }
        }
    }

    /// OffscreenCanvasPlaceholder::OffscreenCanvasFrame: the newest frame.
    pub fn OffscreenCanvasFrame(&self) -> Option<OffscreenCanvasFrame> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .frame
            .clone()
    }

    /// Whether a frame from another thread waits for the placeholder's
    /// thread (its posted UpdatePlaceholderImage task).
    pub fn HasUnseenFrame(&self) -> bool {
        self.state.lock().unwrap_or_else(|error| error.into_inner()).unseen
    }

    /// The placeholder's thread takes the unseen frame (the posted task
    /// runs): whether one was waiting.
    pub fn TakeUnseenFrame(&self) -> bool {
        std::mem::take(&mut self.state.lock().unwrap_or_else(|error| error.into_inner()).unseen)
    }
}

impl Drop for OffscreenCanvasPlaceholder {
    /// UnregisterPlaceholderCanvas.
    fn drop(&mut self) {
        let mut registry = PLACEHOLDERS.lock().unwrap_or_else(|error| error.into_inner());
        if registry.get(&self.id).is_some_and(|weak| weak.strong_count() == 0) {
            registry.remove(&self.id);
        }
    }
}
