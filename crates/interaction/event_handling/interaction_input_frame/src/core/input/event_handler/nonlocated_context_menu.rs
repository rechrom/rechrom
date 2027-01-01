//! Chromium 6c1d401f event_handler.cc153-165,2226-2382. Placement and the
//! generated MouseEvent belong to EventHandler; native owners only supply
//! existing caret, outline, viewport, focus and screen-coordinate values.
use super::{EventHandler, EventHandlerTurn, LocalFrameEventDispatch};
use crate::core::frame::context_menu_coordinates::NativeContextMenuFrameCoordinates;
use interaction_editing::core::editing::editing_position_context::{
    IContextMenuQuery, NonLocatedSelection,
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
// The placement reads the frame's FrameNonLocatedContextMenuSource and the
// EventHandler leaves of NonLocatedHandler (below).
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
fn FocusedElementRect(
    handler: &NonLocatedHandler<'_, '_>,
    ctx: &FrameNonLocatedContextMenuSource<'_>,
    element: &dom::Node,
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
    selection: Cell<Option<NonLocatedSelection>>,
}
impl FrameNonLocatedContextMenuSource<'_> {
    fn Geometry<T>(
        &self,
        read: impl FnOnce(&dyn IContextMenuQuery) -> Option<T>,
    ) -> Option<T> {
        let frame = self.dispatcher.Selection();
        let result = frame
            .SelectionView()
            .WithEditingPositions(frame.DocumentOwner(), |ctx| read(ctx))
            .flatten();
        if result.is_none() {
            self.dispatcher
                .MissingSourceLeaf("EventHandler native context-menu geometry");
        }
        result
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
        self.dispatcher.FocusedNodeId()
    }
    fn MenuSelection(&self) -> NonLocatedSelection {
        if let Some(value) = self.selection.get() {
            return value;
        }
        let value = self.dispatcher.ContextMenuSelection().unwrap_or_else(|| {
            self.dispatcher
                .MissingSourceLeaf("EventHandler native context-menu geometry");
            NonLocatedSelection::default()
        });
        self.selection.set(Some(value));
        value
    }
}
// The placement's frame facts (event_handler.cc:2226-2382).
impl FrameNonLocatedContextMenuSource<'_> {
    fn HasDocument(&self) -> bool {
        self.dispatcher.Selection().IsAvailable()
    }
    fn FocusedElement(&self) -> Option<dom::Node> {
        self.Node(self.FocusedNodeId()?)
    }
    fn SelectionFlags(&self) -> NonLocatedSelectionFlags {
        self.MenuSelection().flags
    }
    // frame_->Selection().SelectionHasFocus() (event_handler.cc:2247).
    fn SelectionHasFocus(&self) -> bool {
        let Some(settings) = self.dispatcher.GetPage().GetTextSettings() else {
            self.dispatcher.MissingSourceLeaf("Selection Settings");
            return false;
        };
        let frame = self.dispatcher.Selection();
        frame.PrepareEditing();
        frame.QuerySelectionHasFocus(frame.Current(), self.FocusedNodeId(), &settings.ui_locale)
            .unwrap_or(false)
    }
    fn SelectionStartCaret(&self) -> Option<NonLocatedCaret> {
        self.MenuSelection().start
    }
    fn SelectionEndCaret(&self) -> Option<NonLocatedCaret> {
        self.MenuSelection().end
    }
    fn EnclosingAnchorAtSelectionStart(&self) -> Option<dom::Node> {
        self.Node(self.MenuSelection().anchor?)
    }
    fn ElementVisibleBoundsInLocalRoot(&self, element: &dom::Node) -> gfx::Rect {
        let Some(id) = self.NodeId(element) else {
            return Default::default();
        };
        self.Geometry(|ctx| ctx.ElementVisibleBoundsInLocalRoot(id))
            .unwrap_or_default()
    }
    // Element::OutlineRectsInWidget (element.cc): the frame view's
    // ConvertToRootFrame, then LocalFrameView::FrameToViewport.
    fn ElementOutlineRectsInWidget(&self, element: &dom::Node) -> Vec<gfx::Rect> {
        let Some(id) = self.NodeId(element) else {
            return vec![];
        };
        let Some(rects) = self.Geometry(|ctx| ctx.ElementOutlineRectsInRootFrame(id)) else {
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
// The placement's EventHandler leaves (event_handler.cc:2226-2382).
impl<'scope> NonLocatedHandler<'_, 'scope> {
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
fn ShowNonLocatedContextMenu(
    handler: &NonLocatedHandler<'_, '_>,
    override_target: Option<dom::Node>,
    source_type: MenuSourceType,
    ctx: &FrameNonLocatedContextMenuSource<'_>,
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
