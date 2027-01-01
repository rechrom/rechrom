//! Synchronous frame inputs. Commands that need a result borrow its slot
//! for this call. A scroll source cannot outlive the operation that uses it.
use crate::lifecycle::{LayoutDocument, PrePaintInputUpdate, ScrollLayoutResult};
use crate::mutation::LayoutMutation;
use crate::object::Scrollbar;
use crate::queries::pointer::{
    NativeMacScrollbarAnimationUpdate, NativeOverlayVisibilityUpdate, NativePointerResizeArea,
    NativeScrollbarInteraction,
};
use crate::queries::scroll::ScrollOffsetUpdate;
use crate::queries::SuppressScrollAnchorScope;
use crate::queries::{
    NativeAutoscrollLayout, NativeAutoscrollSource, NativeLogicalScrollArea, NativeUserScrollSource,
};
use crate::values::{
    NativeLayoutSnapPlan, NativeScrollBubble, NativeScrollFinishedPlan, NativeSnapAnimationState,
    NativeUserScrollAnimationState, NativeUserScrollGranularity, NativeUserScrollPlan,
    NativeUserSnapScrollKind, ScrollIntoViewOptions, ScrollIntoViewParams,
};
use crate::values::{PrintParams, Size, ViewportGeometry};
use crate::LayoutEngine;
use foundation::{CompositorElementId, LifecycleInvalidation};
use layout_base::engine::scroll::scroll_source::NativeScrollResult;
use layout_base::fragment_tree::PaintResources;
use layout_base::internal::layout_input::{Offset, PaintImage};
use layout_base::internal::layout_scrollable_area::NativeScrollbarActivity;
use layout_base::layout_engine::HTMLImageResourceUpdate;
use layout_base::layout_selection::SelectionStyleAndPaintInvalidation;
use layout_style::style::scroll_enums::mojom::blink::ScrollType;
use scroll_snap::scroll_source_type::ScrollSourceType;
use std::sync::Arc;

pub enum FrameUpdate<'a, 'input> {
    /// LocalFrameView::SetLayoutSizeInternal. A standalone root needs no Document.
    SetLayoutSize {
        available_size: Size,
        viewport: Option<ViewportGeometry>,
    },
    /// LocalFrame::StartPrinting / EndPrinting on the printed root.
    /// A child frame keeps its own viewport even in print media.
    SetPrintParams(Option<PrintParams>),
    /// The printed document finished a style pass. Its page rules may differ.
    PageStyleChanged,
    Input(&'a LayoutDocument, LayoutMutation<'input>),
    /// RunPrePaintLifecyclePhase consumes clean geometry only.
    PreparePaint,
    PaintInputs(&'a LayoutDocument, PrePaintInputUpdate),
    ScrollPaint {
        document: &'a LayoutDocument,
        offset_only: bool,
        refresh_cull_rect: bool,
        result: &'a mut ScrollLayoutResult,
    },
    TakeDetachedElements(&'a mut Vec<u64>),
    InvalidateSelection(&'a mut SelectionStyleAndPaintInvalidation),
    SelectionFocus {
        owner: usize,
        contains: bool,
        changed: &'a mut Option<u64>,
    },
    Image(
        u64,
        image_resource::ImageResourceContentUpdate,
        &'a mut Option<HTMLImageResourceUpdate>,
    ),
    ImageEnvironment(&'a [PaintImage]),
    PaintResources(&'a [Arc<PaintResources>], &'a PaintResources),
    Scrollbar(ScrollbarUpdate<'a>),
}

/// ScrollableArea::MouseEnteredScrollbar / MouseExitedScrollbar and
/// PaintLayerScrollableArea's platform scrollbar animation changes.
pub enum ScrollbarUpdate<'a> {
    Interaction {
        scrollbar: &'a Scrollbar,
        event: NativeScrollbarInteraction,
        is_popup: bool,
        result: &'a mut Option<(NativePointerResizeArea, NativeOverlayVisibilityUpdate)>,
    },
    Animation {
        scrollbar: &'a Scrollbar,
        thumb: f32,
        track: f32,
        width: i32,
        thumb_dirty: bool,
        track_dirty: bool,
        hidden: Option<bool>,
        result: &'a mut Option<NativeMacScrollbarAnimationUpdate>,
    },
}

/// A direct offset write reports the committed position even on a no-op.
/// Other scroll operations can move several areas in one call.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollResult {
    pub scroll_changed: bool,
    pub offset: Option<ScrollOffsetUpdate>,
}

/// ScrollableArea::SetScrollOffset and the frame's scroll transactions.
pub enum ScrollUpdate<'a> {
    Offset(u64, Offset, ScrollType),
    Compositor(CompositorElementId, Offset, ScrollSourceType),
    SetAutoscrollController(std::rc::Rc<dyn crate::queries::LayoutAutoscrollController>),
    OverlayVisibility(u64, bool, &'a mut bool),
    Marker(u64, u64, bool, &'a mut Option<NativeScrollResult>),
    OptionIntoView(u64, u64, &'a mut Option<NativeScrollResult>),
    TakeEvents(&'a mut Vec<u64>),
    TakeCompositorOffsets(&'a mut Vec<(CompositorElementId, Offset)>),
    SuppressAnchor(Option<u64>, &'a mut Option<SuppressScrollAnchorScope>),
    TakeActivities(&'a mut Vec<NativeScrollbarActivity>),
    FocusSnapAreas(&'a [u64]),
    IntoView(u64, ScrollIntoView, &'a mut Option<NativeScrollResult>),
    Auto(
        &'a NativeAutoscrollLayout,
        (f64, f64),
        &'a mut Option<NativeScrollResult>,
    ),
    User {
        area: &'a NativeLogicalScrollArea,
        granularity: NativeUserScrollGranularity,
        delta: gfx::Vector2dF,
        source: ScrollSourceType,
        animation: NativeUserScrollAnimationState,
        plan: &'a mut Option<NativeUserScrollPlan>,
    },
    Snap {
        area: &'a NativeLogicalScrollArea,
        kind: NativeUserSnapScrollKind,
        direction: foundation::PhysicalDirection,
        line_step: f32,
        animation: NativeSnapAnimationState,
        plan: &'a mut Option<(bool, NativeLayoutSnapPlan)>,
    },
    Finished(
        &'a NativeLogicalScrollArea,
        bool,
        &'a mut Option<NativeScrollFinishedPlan>,
    ),
    // Construction of the native sources requires exclusive access.
    // Lend only a shared source to the synchronous reader.
    ReadUser(
        &'a NativeLogicalScrollArea,
        &'a mut dyn FnMut(&NativeUserScrollSource<'_>),
    ),
    ReadAuto(
        &'a NativeAutoscrollLayout,
        &'a mut dyn FnMut(&NativeAutoscrollSource<'_>),
    ),
    ReadElement(u64, &'a mut Option<CompositorElementId>),
    ReadOrigin(u64, CompositorElementId, &'a mut Option<gfx::PointF>),
    ReadContainer(u64, &'a mut Option<bool>),
}

/// ScrollRectToVisible and related operations, applied to a resident node.
pub enum ScrollIntoView {
    Focus,
    IfNeeded,
    CenterIfNeeded,
    Anchor,
    Child(NativeScrollBubble),
    Options(ScrollIntoViewOptions),
    Marker { group: u64, include_self: bool },
    Rect(crate::result::LayoutRect, ScrollIntoViewParams),
}

impl LayoutEngine {
    /// Return scheduled phases for input changes. Commands with their own
    /// completion slots report effects through the supplied result.
    pub fn UpdateFrame(&mut self, update: FrameUpdate<'_, '_>) -> LifecycleInvalidation {
        use FrameUpdate::*;
        match update {
            SetLayoutSize { available_size, viewport } => {
                return layout_change(self.engine.SetLayoutSize(available_size, viewport))
            }
            SetPrintParams(params) => return layout_change(self.engine.SetPrintParams(params)),
            PageStyleChanged => return layout_change(self.engine.PageStyleChanged()),
            Scrollbar(input) => self.ApplyScrollbarUpdate(input),
            Input(document, mutation) => return self.ApplyFrameInput(document, mutation),
            PreparePaint => return paint_change(self.engine.PreparePaint()),
            PaintInputs(document, update) => {
                return paint_change(self.UpdatePaintInputs(document, update))
            }
            ScrollPaint {
                document,
                offset_only,
                refresh_cull_rect,
                result,
            } => {
                *result = self.UpdateScrollPaint(document, offset_only, refresh_cull_rect);
            }
            TakeDetachedElements(ids) => *ids = self.engine.TakeDetachedElements(),
            InvalidateSelection(result) => *result = self.InvalidateStyleAndPaintForSelection(),
            SelectionFocus {
                owner,
                contains,
                changed,
            } => {
                *changed = self.SetContainsSelectionFocusByIdentity(owner, contains);
            }
            Image(id, update, out) => *out = self.UpdateHTMLImageResource(id, update),
            ImageEnvironment(images) => {
                return paint_change(self.NotifyDocumentImageEnvironmentChanged(images) != 0)
            }
            PaintResources(previous, current) => {
                return paint_change(self.NotifyPaintResourcesChanged(previous, current) != 0)
            }
        }
        LifecycleInvalidation::NONE
    }

    fn ApplyScrollbarUpdate(&mut self, update: ScrollbarUpdate<'_>) {
        match update {
            ScrollbarUpdate::Interaction {
                scrollbar,
                event,
                is_popup,
                result,
            } => {
                *result = self.engine.PointerEngine().and_then(|(engine, pass)| {
                    engine.PointerScrollbarInteraction(pass, scrollbar, event, is_popup)
                });
            }
            ScrollbarUpdate::Animation {
                scrollbar,
                thumb,
                track,
                width,
                thumb_dirty,
                track_dirty,
                hidden,
                result,
            } => {
                *result = self.engine.PointerEngine().and_then(|(engine, pass)| {
                    engine.PublishPointerMacScrollbarAnimation(
                        pass,
                        scrollbar,
                        thumb,
                        track,
                        width,
                        thumb_dirty,
                        track_dirty,
                        hidden,
                    )
                });
            }
        }
    }

    /// ScrollableArea::SetScrollOffset (scrollable_area.cc). The resident
    /// area is updated synchronously. Paint properties wait for PrePaint.
    pub fn UpdateScroll(&mut self, update: ScrollUpdate<'_>) -> ScrollResult {
        use ScrollUpdate::*;
        use layout_base::layout_engine::ScrollMutation;
        let mut result = ScrollResult::default();
        match update {
            Offset(node, offset, kind) => result.offset = self.SetScrollOffset(node, offset, kind),
            Compositor(element, offset, kind) => {
                result.offset = self.DidCompositorScroll(element, offset, kind);
            }
            SetAutoscrollController(controller) => {
                if let Some((engine, pass)) = self.engine.ScrollEngineMut() {
                    engine.Apply(pass, ScrollMutation::SetAutoscrollController(controller));
                }
            }
            OverlayVisibility(node_id, hidden, changed) => {
                *changed = self.engine.ScrollEngineMut().is_some_and(|(engine, pass)| {
                    engine.Apply(pass, ScrollMutation::UpdateScrollbarsHiddenIfOverlay { node_id, hidden })
                });
            }
            Marker(group, marker, snap, out) => {
                *out = self.ScrollSelectedScrollMarkerIntoView(group, marker, snap);
                result.scroll_changed = out.as_ref().is_some_and(|scroll| scroll.did_scroll);
            }
            OptionIntoView(container, option, out) => {
                *out = Some(self.ScrollSelectOptionIntoView(container, option));
                result.scroll_changed = out.as_ref().is_some_and(|scroll| scroll.did_scroll);
            }
            TakeEvents(out) => *out = self.engine.TakeScrollEventTargets(),
            TakeCompositorOffsets(out) => *out = self.engine.TakeCompositorScrollOffsetUpdates(),
            SuppressAnchor(node, out) => {
                *out = Some(self.engine.SuppressScrollAnchoringForNode(node))
            }
            TakeActivities(out) => *out = self.TakeNativeScrollbarActivities(),
            FocusSnapAreas(nodes) => {
                for &node in nodes {
                    if let Some(mut source) = self.NativeScrollSource(node) {
                        source.UpdateFocusDataForSnapAreas();
                    }
                }
            }
            IntoView(node, request, out) => {
                *out = self
                    .NativeScrollSource(node)
                    .map(|mut source| match request {
                        ScrollIntoView::Focus => source.ScrollFocusIntoView(true),
                        ScrollIntoView::IfNeeded => source.ScrollIntoViewIfNeeded(false),
                        ScrollIntoView::CenterIfNeeded => source.ScrollIntoViewIfNeeded(true),
                        ScrollIntoView::Anchor => source.ScrollFragmentAnchorIntoView(),
                        ScrollIntoView::Child(bubble) => {
                            source.ScrollRectToVisibleFromChildFrame(bubble)
                        }
                        ScrollIntoView::Options(options) => {
                            source.ScrollIntoViewWithOptions(options)
                        }
                        ScrollIntoView::Rect(rect, params) => {
                            source.ScrollRectToVisible(rect, params)
                        }
                        ScrollIntoView::Marker {
                            group,
                            include_self,
                        } => source.ScrollMarkerTargetIntoView(group, include_self),
                    });
                result.scroll_changed = out.as_ref().is_some_and(|scroll| scroll.did_scroll);
            }
            User {
                area,
                granularity,
                delta,
                source,
                animation,
                plan,
            } => {
                *plan = self
                    .NativeUserScrollSource(area)
                    .map(|mut scroll| scroll.UserScroll(granularity, delta, source, animation));
            }
            Snap {
                area,
                kind,
                direction,
                line_step,
                animation,
                plan,
            } => {
                *plan = self.NativeUserScrollSource(area).map(|mut scroll| {
                    scroll.PlanSnapForUserScroll(kind, direction, line_step, animation)
                });
            }
            Finished(area, enqueue, plan) => {
                *plan = self
                    .NativeUserScrollSource(area)
                    .and_then(|mut scroll| scroll.OnScrollFinished(enqueue));
            }
            Auto(object, point, out) => {
                *out = self
                    .NativeAutoscrollSource(object, Default::default())
                    .map(|mut source| source.Autoscroll(point));
                result.scroll_changed = out.as_ref().is_some_and(|scroll| scroll.did_scroll);
            }
            ReadUser(area, read) => {
                if let Some(source) = self.NativeUserScrollSource(area) {
                    read(&source);
                }
            }
            ReadAuto(object, read) => {
                if let Some(source) = self.NativeAutoscrollSource(object, Default::default()) {
                    read(&source);
                }
            }
            ReadElement(node, out) => {
                *out = self
                    .NativeScrollSource(node)
                    .and_then(|mut source| source.ScrollElementIdentity());
            }
            ReadOrigin(node, element, out) => {
                *out = self.NativeScrollSource(node).and_then(|mut source| {
                    if source.ScrollElementIdentity()? != element {
                        return None;
                    }
                    source.ScrollOffsetToPosition(gfx::Vector2dF::default())
                });
            }
            ReadContainer(node, out) => {
                *out = self
                    .NativeScrollSource(node)
                    .map(|source| source.IsScrollContainerBox());
            }
        }
        if let Some(change) = result.offset {
            result.scroll_changed = change.before != change.offset;
        }
        result
    }
}

fn layout_change(changed: bool) -> LifecycleInvalidation {
    if changed {
        LifecycleInvalidation::LAYOUT
    } else {
        LifecycleInvalidation::NONE
    }
}

fn paint_change(changed: bool) -> LifecycleInvalidation {
    if changed {
        LifecycleInvalidation::PAINT
    } else {
        LifecycleInvalidation::NONE
    }
}
