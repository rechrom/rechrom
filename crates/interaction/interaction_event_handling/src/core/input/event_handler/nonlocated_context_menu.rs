//! Chromium 6c1d401f event_handler.cc153-165,2226-2382. Placement and the
//! generated MouseEvent belong to EventHandler; native owners only supply
//! existing caret, outline, viewport, focus and screen-coordinate values.
use super::{EventHandler, EventHandlerTurn, LocalFrameEventDispatch};
use crate::core::frame::context_menu_coordinates::NativeContextMenuFrameCoordinates;
use foundation::gfx;
use interaction_editing::core::editing::editing_position_context::{
    CompositionTextQuery as Q, CompositionTextResult as V, MouseSelectionGeometryQuery as MQ,
    MouseSelectionGeometryResult as MV, NonLocatedGeometryQuery as NQ,
    NonLocatedGeometryResult as NV,
};
use std::{cell::Cell, rc::Rc};
use interaction_event_dispatch::{
    core::events::pointer_event_factory::PointerEventFactory,
    public::platform::web_input_event_result::WebInputEventResult,
};
use interaction_input::{
    base::time::time::TimeTicks,
    public::common::input::{
        web_input_event::Type, web_mouse_event::WebMouseEvent, web_pointer_properties::Button,
    },
    ui::base::mojom::menu_source_type::MenuSourceType,
};
/// FrameSelection's selection facts; EditingUnit reads them from Layout.
pub use interaction_editing::core::editing::editing_position_context::{
    NonLocatedCaret, NonLocatedSelectionFlags,
};
pub trait NonLocatedContextMenuSource<N: Clone = dom::Node> {
    fn HasDocument(&self) -> bool;
    fn FocusedElement(&self) -> Option<N>;
    fn SelectionFlags(&self) -> NonLocatedSelectionFlags;
    fn SelectionHasFocus(&self) -> bool;
    fn SelectionStartCaret(&self) -> Option<NonLocatedCaret>;
    fn SelectionEndCaret(&self) -> Option<NonLocatedCaret>;
    fn EnclosingAnchorAtSelectionStart(&self) -> Option<N>;
    fn ElementVisibleBoundsInLocalRoot(&self, element: &N) -> gfx::Rect;
    fn ElementOutlineRectsInWidget(&self, element: &N) -> Vec<gfx::Rect>;
    fn ConvertRectFromRootFrame(&self, rect: gfx::Rect) -> gfx::Rect;
    fn ConvertPointToRootFrame(&self, point: gfx::Point) -> gfx::Point;
    fn RootFrameToViewport(&self, rect: gfx::Rect) -> gfx::Rect;
    fn ViewportToRootFrame(&self, rect: gfx::Rect) -> gfx::Rect;
    fn VisualViewportSize(&self) -> gfx::Size;
    fn VisualViewportScrollOffset(&self) -> gfx::PointF;
    fn SetPointerCursor(&self);
    fn RootFramePointToScreenDIPs(&self, point: gfx::Point) -> gfx::Point;
    fn ShowContextMenuOnMouseUp(&self) -> bool;
    fn Now(&self) -> TimeTicks;
}
/// The source placement algorithm needs only these EventHandler leaves.
/// Native assembly can borrow its retained managers without recreating the
/// broad EventHandler frame interface or a parallel placement algorithm.
pub trait NonLocatedEventHandler<N: Clone> {
    fn HasView(&self) -> bool;
    fn IsOutermostMainFrame(&self) -> bool;
    fn UpdateStyleAndLayoutForContextMenu(&self);
    fn UpdateHoverActiveState(&self, focused: Option<N>);
    fn SendContextMenuEvent(
        &self,
        event: &WebMouseEvent,
        focused: Option<N>,
    ) -> WebInputEventResult;
}
fn MiddleSelectionCaret(caret: Option<NonLocatedCaret>) -> gfx::Point {
    let Some(caret) = caret else {
        return gfx::Point::default();
    };
    let rect = caret.absolute_rect;
    if caret.horizontal {
        gfx::Point::new(rect.x(), (rect.y() + rect.bottom()) / 2)
    } else {
        gfx::Point::new((rect.x() + rect.right()) / 2, rect.y())
    }
}
fn ContainsEvenAtEdge(rect: gfx::Rect, point: gfx::Point) -> bool {
    point.x() >= rect.x()
        && point.x() <= rect.right()
        && point.y() >= rect.y()
        && point.y() <= rect.bottom()
}
fn FocusedElementRect<N: Clone>(
    handler: &dyn NonLocatedEventHandler<N>,
    ctx: &dyn NonLocatedContextMenuSource<N>,
    element: &N,
) -> gfx::Rect {
    let mut visible = ctx.ElementVisibleBoundsInLocalRoot(element);
    if handler.IsOutermostMainFrame() {
        visible = ctx.RootFrameToViewport(visible);
        visible.Intersect(gfx::Rect::new(
            gfx::Point::default(),
            ctx.VisualViewportSize(),
        ));
    }
    let mut clipped = visible;
    let outlines = ctx.ElementOutlineRectsInWidget(element);
    if outlines.len() > 1 {
        clipped.Intersect(outlines[0]);
    }
    ctx.ViewportToRootFrame(clipped)
}
impl<'scope> EventHandler {
    // Source: event_handler.cc:2226-2382. The placement reads the frame's
    // FrameSelection, focused element, LocalFrameView and VisualViewport
    // through the frame's dispatcher for this input; a missing owner fails
    // the input (`LocalFrameEventDispatch::MissingSourceLeaf`).
    pub fn ShowNonLocatedContextMenu(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        override_target: Option<dom::Node>,
        source_type: MenuSourceType,
    ) -> WebInputEventResult {
        let source = FrameNonLocatedContextMenuSource {
            dispatcher: self.Dispatcher(turn),
            selection: Cell::new(None),
        };
        ShowNonLocatedContextMenu(
            &NonLocatedHandler { handler: self, turn },
            override_target,
            source_type,
            &source,
        )
    }
}

/// The frame's selection, focus and frame-view facts the non-located
/// placement reads (event_handler.cc:2226-2382: frame_->Selection(),
/// doc->FocusedElement(), view->ConvertFromRootFrame / ConvertToRootFrame,
/// the Page's VisualViewport and ChromeClient screen conversion, Settings),
/// over the frame's dispatcher for one call.
struct FrameNonLocatedContextMenuSource<'scope> {
    dispatcher: Rc<dyn LocalFrameEventDispatch<'scope> + 'scope>,
    /// FrameSelection's selection facts, read once per placement.
    selection: Cell<
        Option<(
            NonLocatedSelectionFlags,
            Option<NonLocatedCaret>,
            Option<NonLocatedCaret>,
            Option<u64>,
        )>,
    >,
}
impl FrameNonLocatedContextMenuSource<'_> {
    fn Native(&self, query: NQ) -> Option<NV> {
        match self
            .dispatcher
            .Selection()
            .CompositionText(Q::NonLocatedGeometry(query))
        {
            Some(V::NonLocatedGeometry(value)) => Some(value),
            _ => {
                self.dispatcher
                    .MissingSourceLeaf("EventHandler native context-menu geometry");
                None
            }
        }
    }
    fn Coordinates(&self) -> Option<NativeContextMenuFrameCoordinates> {
        let value = self.dispatcher.GetPage().ContextMenuCoordinates();
        if value.is_none() {
            self.dispatcher
                .MissingSourceLeaf("ChromeClient context-menu frame coordinates");
        }
        value
    }
    fn Node(&self, id: u64) -> Option<dom::Node> {
        let target = self.dispatcher.GetDocument().ResolveTarget(id)?;
        self.dispatcher.NodeForEventTarget(&target)
    }
    /// The DOM node id of `element`, a node of this frame's Document.
    fn NodeId(&self, element: &dom::Node) -> Option<u64> {
        self.dispatcher.EventTargetForNode(element)?;
        Some(element.Id())
    }
    fn FocusedNodeId(&self) -> Option<u64> {
        self.dispatcher
            .GetDocumentFocus()
            .InteractionState()
            .borrow()
            .focused_element
            .map(dom::Element::Id)
    }
    fn MenuSelection(
        &self,
    ) -> (
        NonLocatedSelectionFlags,
        Option<NonLocatedCaret>,
        Option<NonLocatedCaret>,
        Option<u64>,
    ) {
        if let Some(value) = self.selection.get() {
            return value;
        }
        let current = self.dispatcher.Selection().Current();
        let value = match self.Native(NQ::Selection(current)) {
            Some(NV::Selection {
                flags,
                start,
                end,
                anchor,
            }) => (flags, start, end, anchor),
            _ => (
                NonLocatedSelectionFlags {
                    is_range: false,
                    has_editable_root: false,
                    is_caret: false,
                },
                None,
                None,
                None,
            ),
        };
        self.selection.set(Some(value));
        value
    }
}
impl NonLocatedContextMenuSource for FrameNonLocatedContextMenuSource<'_> {
    fn HasDocument(&self) -> bool {
        self.dispatcher.Selection().IsAvailable()
    }
    fn FocusedElement(&self) -> Option<dom::Node> {
        self.Node(self.FocusedNodeId()?)
    }
    fn SelectionFlags(&self) -> NonLocatedSelectionFlags {
        self.MenuSelection().0
    }
    // frame_->Selection().SelectionHasFocus() (event_handler.cc:2247).
    fn SelectionHasFocus(&self) -> bool {
        let Some(settings) = self.dispatcher.GetPage().GetTextSettings() else {
            self.dispatcher.MissingSourceLeaf("Selection Settings");
            return false;
        };
        let frame = self.dispatcher.Selection();
        frame.PrepareEditing();
        matches!(
            frame.CompositionText(Q::MouseSelectionGeometry {
                query: MQ::SelectionFocus {
                    selection: frame.Current(),
                    focused: self.FocusedNodeId(),
                },
                ui_locale: settings.ui_locale,
            }),
            Some(V::MouseSelectionGeometry(MV::Boolean(true)))
        )
    }
    fn SelectionStartCaret(&self) -> Option<NonLocatedCaret> {
        self.MenuSelection().1
    }
    fn SelectionEndCaret(&self) -> Option<NonLocatedCaret> {
        self.MenuSelection().2
    }
    fn EnclosingAnchorAtSelectionStart(&self) -> Option<dom::Node> {
        self.Node(self.MenuSelection().3?)
    }
    fn ElementVisibleBoundsInLocalRoot(&self, element: &dom::Node) -> gfx::Rect {
        let Some(id) = self.NodeId(element) else {
            return Default::default();
        };
        match self.Native(NQ::ElementVisibleBounds(id)) {
            Some(NV::Rect(rect)) => rect,
            _ => Default::default(),
        }
    }
    // Element::OutlineRectsInWidget (element.cc): the frame view's
    // ConvertToRootFrame, then LocalFrameView::FrameToViewport.
    fn ElementOutlineRectsInWidget(&self, element: &dom::Node) -> Vec<gfx::Rect> {
        let Some(id) = self.NodeId(element) else {
            return vec![];
        };
        let Some(NV::Rects(rects)) = self.Native(NQ::ElementOutlineRectsInRootFrame(id)) else {
            return vec![];
        };
        let Some(coordinates) = self.Coordinates() else {
            return vec![];
        };
        let view = self.dispatcher.View();
        rects
            .into_iter()
            .filter_map(|rect| {
                match view.as_ref().and_then(|view| view.ConvertToRootFrame(rect)) {
                    Some(rect) => Some(coordinates.FrameRectToWidget(rect)),
                    None => {
                        self.dispatcher
                            .MissingSourceLeaf("FrameView outline ConvertToRootFrame");
                        None
                    }
                }
            })
            .collect()
    }
    fn ConvertRectFromRootFrame(&self, rect: gfx::Rect) -> gfx::Rect {
        self.dispatcher
            .View()
            .and_then(|view| view.ConvertRectFromRootFrame(rect))
            .unwrap_or_else(|| {
                self.dispatcher
                    .MissingSourceLeaf("FrameView ConvertFromRootFrame");
                Default::default()
            })
    }
    fn ConvertPointToRootFrame(&self, point: gfx::Point) -> gfx::Point {
        self.dispatcher
            .View()
            .and_then(|view| view.ConvertPointToRootFrame(point))
            .unwrap_or_else(|| {
                self.dispatcher.MissingSourceLeaf("FrameView ConvertToRootFrame");
                Default::default()
            })
    }
    fn RootFrameToViewport(&self, rect: gfx::Rect) -> gfx::Rect {
        self.Coordinates()
            .map_or_else(Default::default, |c| c.RootFrameToViewport(rect))
    }
    fn ViewportToRootFrame(&self, rect: gfx::Rect) -> gfx::Rect {
        self.Coordinates()
            .map_or_else(Default::default, |c| c.ViewportToRootFrame(rect))
    }
    fn VisualViewportSize(&self) -> gfx::Size {
        self.Coordinates()
            .map_or_else(Default::default, |c| c.VisualViewportSize())
    }
    fn VisualViewportScrollOffset(&self) -> gfx::PointF {
        self.Coordinates()
            .map_or_else(Default::default, |c| c.VisualViewportScrollOffset())
    }
    fn SetPointerCursor(&self) {
        self.dispatcher.Selection().SetPointerCursor();
    }
    fn RootFramePointToScreenDIPs(&self, point: gfx::Point) -> gfx::Point {
        self.Coordinates()
            .map_or_else(Default::default, |c| c.RootFramePointToScreenDIPs(point))
    }
    fn ShowContextMenuOnMouseUp(&self) -> bool {
        self.dispatcher
            .GetPage()
            .GetSettings()
            .is_some_and(|settings| settings.show_context_menu_on_mouse_up)
    }
    fn Now(&self) -> TimeTicks {
        self.dispatcher.Clock().Now()
    }
}
/// EventHandler with the current input, as the non-located placement's handler.
struct NonLocatedHandler<'a, 'scope> {
    handler: &'a EventHandler,
    turn: &'a dyn EventHandlerTurn<'scope>,
}
impl<'scope> NonLocatedEventHandler<dom::Node> for NonLocatedHandler<'_, 'scope> {
    fn HasView(&self) -> bool {
        self.handler.Frame(self.turn).HitTesting().HasView()
    }
    fn IsOutermostMainFrame(&self) -> bool {
        self.handler.Frame(self.turn).LocalFrameRoot(self.turn).IsOutermostMainFrame()
    }
    fn UpdateStyleAndLayoutForContextMenu(&self) {
        self.handler.Frame(self.turn).UpdateStyleAndLayoutForContextMenu();
    }
    fn UpdateHoverActiveState(&self, focused: Option<dom::Node>) {
        self.handler
            .UpdateDocumentHoverActiveState(self.turn, true, true, focused);
    }
    fn SendContextMenuEvent(
        &self,
        event: &WebMouseEvent,
        focused: Option<dom::Node>,
    ) -> WebInputEventResult {
        self.handler.SendContextMenuEvent(self.turn, event, focused)
    }
}
pub fn ShowNonLocatedContextMenu<N: Clone>(
    handler: &dyn NonLocatedEventHandler<N>,
    override_target: Option<N>,
    source_type: MenuSourceType,
    ctx: &dyn NonLocatedContextMenuSource<N>,
) -> WebInputEventResult {
    if !handler.HasView() || !ctx.HasDocument() {
        return WebInputEventResult::kNotHandled;
    }
    let mut focused = override_target.clone().or_else(|| ctx.FocusedElement());
    let should_show_at_selection = if override_target.is_none() {
        handler.UpdateStyleAndLayoutForContextMenu();
        let flags = ctx.SelectionFlags();
        (flags.is_range || flags.has_editable_root) && ctx.SelectionHasFocus()
    } else {
        false
    };
    let location = if should_show_at_selection {
        let flags = ctx.SelectionFlags();
        let start = MiddleSelectionCaret(ctx.SelectionStartCaret());
        let end = MiddleSelectionCaret(ctx.SelectionEndCaret());
        let (mut left, mut top, mut right, mut bottom) = (
            start.x().min(end.x()),
            start.y().min(end.y()),
            start.x().max(end.x()),
            start.y().max(end.y()),
        );
        if flags.is_caret {
            if let Some(anchor) = ctx.EnclosingAnchorAtSelectionStart() {
                focused = Some(anchor);
            }
        }
        if let Some(element) = focused.as_ref() {
            let clipped = ctx.ConvertRectFromRootFrame(FocusedElementRect(handler, ctx, element));
            left = left.max(clipped.x());
            top = top.max(clipped.y());
            right = right.min(clipped.right());
            bottom = bottom.min(clipped.bottom());
        }
        let rect = gfx::Rect::new(
            gfx::Point::new(left, top),
            gfx::Size::new(right - left, bottom - top),
        );
        let point = if ContainsEvenAtEdge(rect, start) {
            start
        } else if ContainsEvenAtEdge(rect, end) {
            end
        } else {
            rect.CenterPoint()
        };
        ctx.ConvertPointToRootFrame(point)
    } else if let Some(element) = focused.as_ref() {
        FocusedElementRect(handler, ctx, element).CenterPoint()
    } else {
        let offset = ctx.VisualViewportScrollOffset();
        gfx::Point::new((offset.x() + 1.0) as i32, (offset.y() + 1.0) as i32)
    };
    ctx.SetPointerCursor();
    let global = ctx.RootFramePointToScreenDIPs(location);
    // Source's transient result.InnerElement is exactly this focused
    // Element; Document fallback has no Element for hover/active state.
    handler.UpdateHoverActiveState(focused.clone());
    let kind = if ctx.ShowContextMenuOnMouseUp() {
        Type::kMouseUp
    } else {
        Type::kMouseDown
    };
    let mut event = WebMouseEvent::new(
        kind,
        gfx::PointF::new(location.x() as f32, location.y() as f32),
        gfx::PointF::new(global.x() as f32, global.y() as f32),
        Button::kNoButton,
        0,
        0,
        ctx.Now(),
        source_type,
        PointerEventFactory::kMouseId,
    );
    event.SetFrameScale(1.0);
    handler.SendContextMenuEvent(&event, focused)
}
