//! [`FrameHost`]: what a frame's Interaction asks its LocalFrame /
//! LocalFrameView owners and the Page's FrameTree for that a borrowed
//! [`FrameView`] cannot give: the frame tree (parent, children, owner
//! elements, a nested view of another frame), the one lifecycle door, the
//! view door, Layout's mutation door (so the Page schedules from the
//! returned invalidation), ScrollableArea::SetScrollOffset with its scroll
//! event, scroll-result routing, the scrollbar layer's paint invalidation,
//! the editing-style computation and LocalFrameView::PaintOutsideOfLifecycle
//! for drag images.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/page/frame_tree.h, core/frame/frame.h, core/html/
//! html_frame_owner_element.h, core/frame/local_frame_view.cc,
//! core/dom/document.cc (UpdateStyleAndLayout*), core/scroll/
//! scrollable_area.cc (SetScrollOffset, SetScrollbarNeedsPaintInvalidation),
//! core/paint/paint_layer_scrollable_area.cc (UpdateScrollOffset's
//! Document::EnqueueScrollEventForNode), core/editing/editing_style.cc,
//! core/editing/serializers/styled_markup_serializer.cc.
use std::{rc::Rc, sync::Arc};
use super::AssertNoFrameViewOpen;

use super::frame_view::{FrameView, FrameViewError};
use super::InteractionFrameId;
use crate::core::dom::node::InteractionDocument;

/// HTMLFrameOwnerElement::ContentFrame: the frame an owner element hosts.
pub use super::frame_tree::FrameRef;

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
    /// StyledMarkupSerializer's inline style of a serialized node or its
    /// wrapping ancestors (styled_markup_serializer.cc CreateInlineStyle /
    /// EditingStyle::CreateWrappingStyleForSerialization; style::
    /// editing_style::QuerySerializationEditingStyle, which needs the
    /// StyleEngine mutably).
    Serialization(cssom::editing_style::SerializationStyleOperation),
}

/// The answer to an [`EditingStyleQuery`], variant for variant.
pub enum EditingStyleAnswer {
    Apply(cssom::editing_style::ApplyStyleResult),
    Application(cssom::editing_style::EditingStyleApplication),
    Replacement(cssom::editing_style::ReplacementStyleResult),
    Style(cssom::CSSInlineStyle),
    Serialization(cssom::CSSInlineStyle),
}

/// What DragController asks LocalFrameView::PaintOutsideOfLifecycle to paint
/// (drag_controller.cc DragImageForImage / DragImageForLink /
/// DragImageForSelection, data_transfer.cc NodeImage), in the frame whose
/// drag source it is.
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
    pub rgba8: Arc<image_resource::PixelBuffer>,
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

/// ScrollableArea::SetScrollOffset for one scroller (scrollable_area.cc):
/// the offset a user scroll, a user ScrollAnimator tick or a
/// ProgrammaticScrollAnimator tick sets on the area of `node_id`.
// One value, emitted where Blink calls SetScrollOffset; the manager never
// reads or retains a second scroll-offset store.
#[derive(Clone, Copy, Debug)]
pub struct ScrollOffsetMutation {
    pub node_id: u64,
    pub offset: gfx::Vector2dF,
    /// ScrollableArea::SetScrollOffset's ScrollType: kUser from user scrolls
    /// and the user ScrollAnimator, kProgrammatic from the
    /// ProgrammaticScrollAnimator (programmatic_scroll_animator.cc, its
    /// ScrollOffsetChanged calls with mojom::blink::ScrollType::kProgrammatic).
    pub scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
}

/// The composited scrollbar layer values a Mac overlay-scrollbar animation
/// step published (ScrollbarAnimatorMac -> Scrollbar::SetNeedsPaintInvalidation
/// -> ScrollableArea::SetScrollbarNeedsPaintInvalidation, scrollable_area.cc),
/// computed by Layout on the frame's view.
#[derive(Clone, Copy, Debug)]
pub struct ScrollbarPaintInvalidation {
    /// The scrollbar's cc layer element.
    pub compositor_element_id: foundation::CompositorElementId,
    /// The scrollable area's node, repainted when visibility changed.
    pub target_node_id: u64,
    pub painted_opacity: f32,
    pub painted_thumb_width: i32,
    pub needs_repaint: bool,
    pub hidden_changed: bool,
}

/// One frame tree's owner doors as Interaction reaches them: Blink calls
/// these on Frame / FrameTree / LocalFrame / LocalFrameView / Document
/// directly; here the embedder owns them. Every door names its frame; none
/// that changes an owner may be entered while a [`FrameView`] is open
/// (`AssertNoFrameViewOpen`).
// Kept: embedder service (core/frame FrameTree and the LocalFrame,
// LocalFrameView and Page owners live in browser).
pub trait FrameHost {
    // --- The Page's FrameTree (frame_tree.h, frame.h,
    // html_frame_owner_element.h). ---

    /// Page::MainFrame (the local root).
    fn Root(&self) -> InteractionFrameId;
    /// Frame::Tree().Parent(); None for the main frame or a detached frame.
    fn Parent(&self, frame: InteractionFrameId) -> Option<InteractionFrameId>;
    /// Frame::Tree() children in tree order.
    fn Children(&self, frame: InteractionFrameId) -> Vec<InteractionFrameId>;
    /// Node::GetDocument().GetFrame() for a live node of this local tree.
    /// Node ids alone are scoped to a Document.
    fn FrameOfNode(&self, node: &dom::Node) -> Option<InteractionFrameId>;
    /// Frame::DeprecatedLocalOwner: the HTMLFrameOwnerElement of `frame` in
    /// its parent's Document (its node handle).
    fn OwnerElement(&self, frame: InteractionFrameId) -> Option<dom::Node>;
    /// HTMLFrameOwnerElement::ContentFrame of `owner` (a node of the
    /// Document of `parent`).
    fn ContentFrame(&self, parent: InteractionFrameId, owner: &dom::Node) -> FrameRef;
    /// The frame's current Document generation (bumped when its Document is
    /// replaced); None once the frame left the tree.
    fn Generation(&self, frame: InteractionFrameId) -> Option<u64>;
    /// Lends `frame`'s [`FrameView`] for one nested read (a child-frame
    /// descent, a conversion through the parent view). Shared borrows only;
    /// `Busy` when an owner is borrowed mutably up the stack.
    fn WithFrame(
        &self,
        frame: InteractionFrameId,
        read: &mut dyn FnMut(&FrameView<'_>),
    ) -> Result<(), FrameViewError>;

    // --- LocalFrame / LocalFrameView / Document owner doors. ---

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
    /// Element::GetLayoutObject (element.h) for one read: `frame`'s
    /// LayoutEngine (LocalFrameView's LayoutView) under its Document's lease,
    /// with the Document it lays out, without assembling the whole
    /// [`FrameView`] (Page, visual viewport and paint state). Sequential focus
    /// navigation asks this per candidate element, where Blink dereferences
    /// one pointer, so it must stay cheap. Shared borrows only; `Busy` when
    /// the Document or the LayoutEngine is borrowed mutably up the stack.
    fn WithLayout(
        &self,
        frame: InteractionFrameId,
        read: &mut dyn FnMut(&InteractionDocument, &dyn layout::lifecycle::ILayoutEngine),
    ) -> Result<(), FrameViewError>;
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
        write: &mut dyn FnMut(&mut dyn layout::lifecycle::ILayoutEngine),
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
    /// ScrollableArea::SetScrollOffset on `frame`'s resident
    /// PaintLayerScrollableArea, with PaintLayerScrollableArea::
    /// UpdateScrollOffset's Document::EnqueueScrollEventForNode on the
    /// frame's own Document (paint_layer_scrollable_area.cc). The local
    /// root's offset goes through the Page's retained-scroll queue; a child
    /// frame repaints and schedules its own view. A node outside the frame's
    /// Document is ignored (its area died with it).
    fn SetScrollOffset(&self, frame: InteractionFrameId, mutation: ScrollOffsetMutation);

    /// The local root widget's threaded scroll timeline, when the current
    /// scroll node has no main-thread repaint reasons.
    fn ScrollAnimationTimeline(&self, element: foundation::CompositorElementId) -> Option<i32>;
    fn ApplyScrollAnimation(
        &self,
        mutation: scroll_animation::compositor_mutation::ScrollAnimationMutation,
    );
    /// A native scroll result of `frame`'s Layout (ScrollRectToVisible,
    /// keyboard and autoscroll): its scroll events, programmatic scroll
    /// requests and the repaint, routed by the frame's scroll owner.
    fn DidScroll(&self, frame: InteractionFrameId, result: layout::values::NativeScrollResult);
    /// ScrollableArea::SetScrollbarNeedsPaintInvalidation for a scrollbar of
    /// `frame` (scrollable_area.cc): the composited scrollbar layer (cc
    /// PaintedScrollbarLayer, pushed through the Page's Layerize) takes the
    /// values, or the frame runs Blink's targeted scrollbar paint
    /// invalidation.
    fn SetScrollbarNeedsPaintInvalidation(
        &self,
        frame: InteractionFrameId,
        update: ScrollbarPaintInvalidation,
    );
    /// LocalFrameView::SetPaintArtifactCompositorNeedsUpdate for `frame`
    /// (local_frame_view.cc:4839-4843): the local root's
    /// PaintArtifactCompositor runs a full update at its next update.
    fn SetPaintArtifactCompositorNeedsUpdate(&self, frame: InteractionFrameId);
    /// FrameCaret::SetVisibleIfActive (frame_caret.cc:254-279): the caret's
    /// effect node takes the new opacity and the local root's
    /// PaintArtifactCompositor updates the composited value directly.
    /// `false` when that is not available and the caret must be repainted.
    fn SetCaretVisibleIfActive(&self, frame: InteractionFrameId, visible: bool) -> bool;
    /// The editing-style computation over `frame`'s Document and StyleEngine,
    /// after its style and layout are updated.
    fn ComputeEditingStyle(
        &self,
        frame: InteractionFrameId,
        query: EditingStyleQuery<'_>,
    ) -> Result<EditingStyleAnswer, cssom::editing_style::EditingStyleError>;
    /// LocalFrameView::PaintOutsideOfLifecycle for a drag image of `frame`.
    fn PaintDragImage(
        &self,
        frame: InteractionFrameId,
        request: DragImageRequest,
    ) -> std::io::Result<DragImageResult>;
}

/// One LocalFrame and the host that owns its frame tree. Each read
/// borrows the live view only for the call. Lifecycle and mutation calls
/// require all views to have been returned.
#[derive(Clone)]
pub struct FrameHostBinding {
    pub frame: InteractionFrameId,
    pub host: Rc<dyn FrameHost>,
}

impl FrameHostBinding {
    /// The frame's view for one read.
    pub fn ReadView<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Result<T, FrameViewError> {
        (*self.host).ReadFrameView(self.frame, read)
    }
    /// The frame's lifecycle door.
    pub fn UpdateLifecycle(&self, target: LifecycleTarget) -> Result<(), FrameViewError> {
        AssertNoFrameViewOpen("FrameHost::UpdateLifecycle");
        self.host.UpdateLifecycle(self.frame, target)
    }
    /// The editing-style computation over the frame's StyleEngine
    /// (editing_style.cc), after its style and layout are updated.
    pub fn ComputeEditingStyle(
        &self,
        query: EditingStyleQuery<'_>,
    ) -> Result<EditingStyleAnswer, cssom::editing_style::EditingStyleError> {
        AssertNoFrameViewOpen("FrameHost::ComputeEditingStyle");
        self.host.ComputeEditingStyle(self.frame, query)
    }
    /// Layout's mutation door for the frame (LayoutObject paint
    /// invalidations FrameSelection and the editing controls request).
    pub fn ApplyLayout(
        &self,
        mutation: layout::mutation::LayoutMutation<'_>,
    ) -> foundation::LifecycleInvalidation {
        AssertNoFrameViewOpen("FrameHost::ApplyLayout");
        self.host.ApplyLayout(self.frame, mutation)
    }
    /// The frame's LayoutView lent mutably for one change returning a value
    /// (scroll into view, LayoutSelection commit, scroll-anchor scope).
    pub fn MutateLayout<T>(
        &self,
        write: impl FnOnce(&mut dyn layout::lifecycle::ILayoutEngine) -> T,
    ) -> Option<T> {
        (*self.host).MutateLayout(self.frame, write)
    }
    /// A native scroll result of the frame's Layout, routed by its scroll
    /// owner (scroll events, programmatic scrolls, repaint).
    pub fn DidScroll(&self, result: layout::values::NativeScrollResult) {
        AssertNoFrameViewOpen("FrameHost::DidScroll");
        self.host.DidScroll(self.frame, result)
    }
    /// StyleEngine's mutation door for the frame.
    pub fn ApplyStyle(
        &self,
        mutation: style::mutation::StyleMutation<'_>,
    ) -> foundation::LifecycleInvalidation {
        AssertNoFrameViewOpen("FrameHost::ApplyStyle");
        self.host.ApplyStyle(self.frame, mutation)
    }
}

impl dyn FrameHost + '_ {
    /// [`FrameHost::WithFrame`] returning the closure's value.
    pub fn ReadFrame<T>(
        &self,
        frame: InteractionFrameId,
        read: impl FnOnce(&FrameView<'_>) -> T,
    ) -> Result<T, FrameViewError> {
        let mut read = Some(read);
        let mut value = None;
        self.WithFrame(frame, &mut |view| {
            if let Some(read) = read.take() {
                value = Some(read(view));
            }
        })?;
        value.ok_or(FrameViewError::Detached)
    }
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
    /// [`FrameHost::WithLayout`] returning the closure's value.
    pub fn ReadLayout<T>(
        &self,
        frame: InteractionFrameId,
        read: impl FnOnce(&InteractionDocument, &dyn layout::lifecycle::ILayoutEngine) -> T,
    ) -> Result<T, FrameViewError> {
        let mut read = Some(read);
        let mut value = None;
        self.WithLayout(frame, &mut |document, layout| {
            if let Some(read) = read.take() {
                value = Some(read(document, layout));
            }
        })?;
        value.ok_or(FrameViewError::Detached)
    }
    /// [`FrameHost::WithLayoutMut`] returning the closure's value; None when
    /// the frame is gone.
    pub fn MutateLayout<T>(
        &self,
        frame: InteractionFrameId,
        write: impl FnOnce(&mut dyn layout::lifecycle::ILayoutEngine) -> T,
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
