//! [`FrameHost`]: what a frame's Interaction asks its LocalFrame /
//! LocalFrameView owners for that a borrowed [`FrameView`] cannot give: the
//! one lifecycle door, the view door, Layout's mutation door (so the Page
//! schedules from the returned invalidation), scroll-result routing, the
//! editing-style computation and LocalFrameView::PaintOutsideOfLifecycle for
//! drag images.
use std::sync::Arc;

use super::frame_tree::FrameTreeView;
use super::frame_view::{FrameView, FrameViewError};
use super::InteractionFrameId;

/// The lifecycle target of [`FrameHost::UpdateLifecycle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleTarget {
    /// Document::UpdateStyleAndLayout for the frame's Document (its
    /// ancestors' first; document.cc).
    StyleAndLayout,
    /// Document::UpdateStyleAndLayoutForNode (document.cc): the frame's
    /// style and layout, only while `node` is connected to the active
    /// Document (a detached node flushes nothing).
    StyleAndLayoutForNode(u64),
    /// LocalFrameView::UpdateLifecycleToPrePaintClean of the local root:
    /// the read barrier LayoutView::HitTest takes before its resident layer
    /// query (layout_view.cc HitTest). `Lifecycle` when the local root has
    /// no layout to prepare.
    PrePaintClean,
    /// Node::UpdateStyleAndLayoutTree's forced ancestor style/tree phase
    /// (node.cc:2038-2044, document.cc:2933-2958) through the DisplayLock
    /// forced scope, for one node of the frame's Document.
    StyleAndLayoutTreeForNode(u64),
}

/// The editing-style computations (core/editing/editing_style.cc over the
/// frame's StyleEngine), each after Document::UpdateStyleAndLayout.
pub enum EditingStyleQuery<'q> {
    /// EditingStyle::Apply's computed-style comparison
    /// (style::editing_style::QueryApplyEditingStyle).
    Apply(cssom::editing_style::ApplyStyleOperation),
    /// The application of `declaration` against the original values
    /// (style::editing_style::QueryEditingStyleApplication).
    Application {
        declaration: cssom::CSSInlineStyle,
        originals: &'q [(
            style_values::CSSPropertyID,
            style_values::CSSValueID,
            foundation::QualifiedName,
        )],
    },
    /// The replacement-fragment style (ReplaceSelectionCommand), which needs
    /// the StyleEngine mutably (style::editing_style::
    /// QueryReplacementEditingStyle).
    Replacement(cssom::editing_style::ReplacementStyleOperation),
    /// The EditingStyle of a position or node (style::editing_style::
    /// QueryEditingStyle).
    Style(cssom::editing_style::EditingStyleOperation),
}

/// The answer to an [`EditingStyleQuery`], variant for variant.
pub enum EditingStyleAnswer {
    Apply(cssom::editing_style::ApplyStyleResult),
    Application(cssom::editing_style::EditingStyleApplication),
    Replacement(cssom::editing_style::ReplacementStyleResult),
    Style(cssom::CSSInlineStyle),
}

/// What DragController asks LocalFrameView::PaintOutsideOfLifecycle to paint
/// (drag_controller.cc DragImageForImage / DragImageForLink /
/// DragImageForSelection, data_transfer.cc NodeImage). Main frame only.
#[derive(Clone, Debug)]
pub enum DragImageRequest {
    /// DataTransfer::NodeImage of `node`.
    Node(u64),
    /// The selection's drag image and its overlay rect.
    SelectionOverlay,
    /// The image resource of `node` scaled to `size`.
    Resource { node: u64, size: (i32, i32) },
    /// The link label image for `url` / `label`.
    Link { url: String, label: Vec<u16> },
}

/// The pixels of a painted drag image (DragImage's bitmap).
#[derive(Clone, Debug)]
pub struct PaintedDragImage {
    pub width: u32,
    pub height: u32,
    pub row_bytes: usize,
    pub rgba8: Arc<Vec<u8>>,
}

/// The answer to a [`DragImageRequest`].
#[derive(Clone, Debug)]
pub enum DragImageResult {
    /// Node, resource and link images (None: nothing to paint).
    Image(Option<PaintedDragImage>),
    /// The selection drag image with its rect in the frame.
    Overlay {
        image: Option<PaintedDragImage>,
        rect: gfx::Rect,
    },
}

/// One frame tree's owner doors as Interaction reaches them: Blink calls
/// these on LocalFrame / LocalFrameView / Document directly; here the
/// embedder owns them. Every door names its frame; none may be entered while
/// a [`FrameView`] is open (`AssertNoFrameViewOpen`).
// Kept: embedder service (the LocalFrame, LocalFrameView and Page owners live
// in browser).
pub trait FrameHost: FrameTreeView {
    /// The one lifecycle door (see [`LifecycleTarget`]).
    fn UpdateLifecycle(
        &self,
        frame: InteractionFrameId,
        target: LifecycleTarget,
    ) -> Result<(), FrameViewError>;
    /// The one view door: `frame`'s [`FrameView`] for one read. The frame
    /// tree is reached through `view.tree`.
    fn WithFrameView(
        &self,
        frame: InteractionFrameId,
        read: &mut dyn FnMut(&FrameView<'_>),
    ) -> Result<(), FrameViewError> {
        self.WithFrame(frame, read)
    }
    /// Layout's mutation door for `frame` (scroll offsets, pointer and
    /// resizer state, form controls, scrollbar fades: PaintLayerScrollableArea
    /// ::SetScrollOffset and friends), routed so the Page schedules from the
    /// returned invalidation. Empty when the frame is gone or Layout
    /// rejected the mutation.
    fn ApplyLayout(
        &self,
        frame: InteractionFrameId,
        mutation: layout::mutation::LayoutMutation<'_>,
    ) -> foundation::LifecycleInvalidation;
    /// LocalFrameView's LayoutView lent mutably for one in-place change whose
    /// result Layout's mutation enum does not carry: a
    /// PaintLayerScrollableArea scroll into view (ScrollRectToVisible,
    /// ScrollFocusIntoView, a select option), the snap containers' focus
    /// data, the scroll-anchor suppression scope and the LayoutSelection
    /// commit (frame_selection.cc, element.cc, html_select_element.cc). The
    /// frame's Document is leased for the call (LayoutObject::GetNode); a
    /// scroll result goes back through [`FrameHost::DidScroll`]. False when
    /// the frame is gone.
    fn WithLayoutMut(
        &self,
        frame: InteractionFrameId,
        write: &mut dyn FnMut(&mut layout::LayoutEngine),
    ) -> bool;
    /// StyleEngine's mutation door for `frame` (StyleEngine::Apply: the page
    /// focus and activation state SelectorChecker reads,
    /// frame_selection.cc FocusedOrActiveStateChanged), routed so the Page
    /// schedules from the returned invalidation. Empty when the frame is
    /// gone.
    fn ApplyStyle(
        &self,
        frame: InteractionFrameId,
        mutation: style::mutation::StyleMutation<'_>,
    ) -> foundation::LifecycleInvalidation;
    /// A native scroll result of `frame`'s Layout (ScrollRectToVisible,
    /// keyboard and autoscroll): its scroll events, programmatic scroll
    /// requests and the repaint, routed by the frame's scroll owner.
    fn DidScroll(&self, frame: InteractionFrameId, result: layout::values::NativeScrollResult);
    /// The editing-style computation over `frame`'s Document and StyleEngine,
    /// after its style and layout are updated.
    fn ComputeEditingStyle(
        &self,
        frame: InteractionFrameId,
        query: EditingStyleQuery<'_>,
    ) -> Result<EditingStyleAnswer, cssom::editing_style::EditingStyleError>;
    /// LocalFrameView::PaintOutsideOfLifecycle for a drag image.
    fn PaintDragImage(
        &self,
        frame: InteractionFrameId,
        request: DragImageRequest,
    ) -> std::io::Result<DragImageResult>;
}

impl dyn FrameHost + '_ {
    /// [`FrameHost::WithFrameView`] returning the closure's value.
    pub fn ReadFrameView<T>(
        &self,
        frame: InteractionFrameId,
        read: impl FnOnce(&FrameView<'_>) -> T,
    ) -> Result<T, FrameViewError> {
        let mut read = Some(read);
        let mut value = None;
        self.WithFrameView(frame, &mut |view| {
            if let Some(read) = read.take() {
                value = Some(read(view));
            }
        })?;
        value.ok_or(FrameViewError::Detached)
    }
    /// [`FrameHost::WithLayoutMut`] returning the closure's value; None when
    /// the frame is gone.
    pub fn MutateLayout<T>(
        &self,
        frame: InteractionFrameId,
        write: impl FnOnce(&mut layout::LayoutEngine) -> T,
    ) -> Option<T> {
        super::AssertNoFrameViewOpen("FrameHost::WithLayoutMut");
        let mut write = Some(write);
        let mut value = None;
        self.WithLayoutMut(frame, &mut |layout| {
            if let Some(write) = write.take() {
                value = Some(write(layout));
            }
        });
        value
    }
}
