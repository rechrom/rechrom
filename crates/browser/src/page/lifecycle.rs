//! The Page's rendering lifecycle entry points, one place for the calls the
//! engines ask for. `LocalFrameView` is the frame view each bound Document's
//! `DocumentLifecycle` reaches for Document::UpdateStyleAndLayout* (Blink
//! LocalFrameView): the root document runs the Page's own Style and Layout,
//! a child document runs its frame's focus layout inside its parent's layout.

use super::*;
use super::local_frame::{LocalFrame, LocalFrameRuntime};
use std::rc::{Rc, Weak};

/// The Layout step: layout-tree attachment, layout to a stage, paint-data
/// publication and the scroll-only layout path the lifecycle runs.
pub(crate) mod layout;
/// The Style step: media values, font metrics, style environment and the
/// style bindings the lifecycle installs.
pub(crate) mod style;
/// The font route: FontPending completed through the platform provider.
pub(crate) mod fonts;

pub(super) enum LocalFrameView {
    Root(Weak<PageState>),
    Child(Weak<LocalFrame>, Weak<LocalFrameRuntime>),
}

impl LocalFrameView {
    /// LocalFrame::SetView for the Document `lifecycle` belongs to.
    pub(super) fn Install(
        view: Self,
        lifecycle: &dom::document_lifecycle::DocumentLifecycle,
    ) {
        lifecycle.SetUpdateHost(Rc::new(view));
    }

    fn Run(&self, root: impl FnOnce(&PageState)) {
        match self {
            Self::Root(page) => {
                if let Some(page) = page.upgrade() {
                    root(&page);
                }
            }
            // A child Document's style, layout tree and layout run as one
            // update inside its parent's layout (EnsureFocusLayout).
            Self::Child(frame, runtime) => {
                if let (Some(frame), Some(runtime)) = (frame.upgrade(), runtime.upgrade()) {
                    frame.EnsureFocusLayout(&runtime);
                }
            }
        }
    }
}

#[allow(non_snake_case)]
impl dom::document_lifecycle::DocumentUpdateHost for LocalFrameView {
    fn UpdateStyleAndLayoutTree(&self) {
        self.Run(|page| page.ResolveStyles());
    }
    fn UpdateStyleAndLayout(&self) {
        self.Run(|page| page.EnsureLayoutOutput());
    }
    fn UpdateStyleAndLayoutForNode(&self, node_id: u64) {
        self.Run(|page| {
            page.EnsureLayoutOutputForNode(node_id);
        });
    }
}

/// LocalFrameView::UpdateLifecycleToPrePaintClean for the root document: the
/// read barrier hit testing takes before its resident layer query. Commits a
/// pending LayoutSelection, publishes paint data and runs PrePaint over the
/// root and child frames; records no display list and publishes no frame.
/// `None` when the document has no layout to prepare.
#[allow(non_snake_case)]
pub(super) fn UpdateLifecycleToPrePaintClean(state: &Rc<PageState>) -> Option<()> {
    // LocalFrameView's pre-paint lifecycle commits FrameSelection's
    // pending LayoutSelection before context-menu queries read the native
    // per-LayoutText selection bits and endpoint offsets.
    let pending_selection = state
        .layout_editing
        .selections
        .layout_selection
        .borrow()
        .HasPendingSelection();
    if pending_selection {
        let selection = PageMouseFrameGeometry::CurrentSelection(&state);
        let document = state.document.borrow();
        interaction::embedder::editing::CommitLayoutSelectionForFocus(
            document.GetDocument(),
            &mut state.layout_engine.borrow_mut(),
            selection,
            false,
        );
    }
    let resident_hit_test_ready = {
        let layout = state.layout_engine.borrow();
        layout
            .GetLayoutResult()
            .and_then(|result| PaintFragmentCursor::TryFromHandle(result.Handle()))
            .is_some_and(|fragments| {
                // PrePaint clears the flags of every object it visits
                // (pre_paint_tree_walk.cc:1584-1585), so a descendant
                // hit-test bit left on the LayoutView means a resident
                // node below changed its layout or wheel-handler region
                // after the last walk. Run PrePaint first, as
                // UpdateLifecycleToPrePaintClean would.
                !fragments
                    .PaintData()
                    .paint
                    .LivePrePaintInvalidation()
                    .is_some_and(|bits| bits.descendant_hit_test_inputs())
                    && state
                        .paint_engine
                        .borrow()
                        .Query()
                        .ResidentHitTest(fragments)
                        .is_some()
            })
    };
    // LayoutView::HitTest updates the same LocalFrameView lifecycle to
    // PrePaintClean before its resident layer query. This records no
    // display list and publishes no CompositorFrame.
    if state.DocumentLifecycle().GetState()
        < dom::document_lifecycle::LifecycleState::PrePaintClean
        || state.local_frames.get().unwrap().NeedsLifecycle()
        || !resident_hit_test_ready
    {
        let mut layout = state.layout_engine.borrow_mut();
        if !crate::page::lifecycle::layout::PublishPaintDataWithEngine(
            &mut layout,
            &mut state.document.borrow_mut(),
            &state.interaction.borrow(),
        ) {
            return None;
        }
        drop(layout);
        let children = state
            .local_frames
            .get()
            .unwrap()
            .PreparePaint(&state.layout_engine.borrow())
            .ok()?;
        {
            let layout = state.layout_engine.borrow();
            // LayoutView::GetPhysicalFragment(0), borrowed for this PrePaint.
            let output = layout
                .GetLayoutResult()
                ?;
            let child_layouts = children
                .iter()
                .map(|child| child.runtime.layout.borrow())
                .collect::<Vec<_>>();
            let child_outputs =
                super::local_frame::LocalFrameDomain::ChildLayoutResults(&child_layouts);
            let child_documents =
                super::local_frame::LocalFrameDomain::ChildDocuments(&children);
            let views = super::local_frame::LocalFrameDomain::PaintInputs(
                &output,
                &layout,
                &children,
                &child_layouts,
                &child_outputs,
                &child_documents,
            );
            let dom = state.document.borrow();
            state.SyncVisualViewportPaintState();
            // The PrePaint below consumes the dirty bits Paint marks for
            // the new blocking wheel targets; nothing is scheduled.
            let _consumed_by_pre_paint = state.ApplyPaintMutation(
                paint::PaintMutation::BlockingWheelEventHandlersChanged(
                    super::local_frame_scroll::InteractionScrollOwner::Root(Rc::downgrade(
                        &state,
                    ))
                    .BlockingWheelTargets(),
                ),
            );
            // PublishPaintDataWithEngine drains the pending typed layout
            // mutations before proving that the resident geometry can be
            // retained. That drain is allowed to schedule layout and
            // rewind the Document from LayoutClean to StyleClean. Only
            // advance the retained-geometry lifecycle after every input
            // refresh has completed and the paint output exists.
            if state.DocumentLifecycle().GetState()
                == dom::document_lifecycle::LifecycleState::StyleClean
            {
                state
                    .DocumentLifecycle()
                    .AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
            }
            // LocalFrameView::UpdateAllLifecyclePhasesExceptPaint: a
            // kPrePaintClean read barrier; no Paint continues this walk.
            let lifecycle = PagePaintLifecycle(state.DocumentLifecycle());
            state.paint_engine.borrow_mut().Update(
                paint::PaintUpdateInput {
                    layout: &output,
                    dom: dom.GetDocument(),
                    frames: Some(views.as_slice()),
                    editing: Default::default(),
                    lifecycle: Some(&lifecycle),
                    document: None,
                },
                paint::Until::PrePaint,
            );
        }
        drop(children);
    }
    Some(())
}
