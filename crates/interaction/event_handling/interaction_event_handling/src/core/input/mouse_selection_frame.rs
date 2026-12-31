//! The frame's SelectionController and MouseEventManager press, release
//! and drag defaults for one member call (selection_controller.cc:
//! 1142-1356, mouse_event_manager.cc:684-939) and the Page's
//! AutoscrollController over them (autoscroll_controller.cc).
//!
//! The SelectionController is the translated one, specialized on the
//! frame's selection positions (`interaction_editing`'s
//! `FrameMouseSelection`), over the frame's editing dispatch, the Document's
//! focus owner and the frame EventHandler's SelectionController state. Its
//! geometry belongs to the frame's retained FrameSelection. Its context menus are
//! the frame EventHandler's ShowNonLocatedContextMenu with the input's turn
//! and middle-click paste goes through the
//! frame's installed EditorCommand. MouseEventManager's
//! default interfaces ([`FrameMouseDefaults`]) and the selection autoscroll
//! frame run over the same selection. Core names no facade type.

use std::rc::Rc;

use interaction_autoscroll::{
    AutoscrollLayout, AutoscrollStopServices, SelectionAutoscrollFrame,
};
use interaction_editing::core::editing::frame_mouse_selection::{
    FrameMouseSelection, MouseSelectionError, MouseSelectionSettings, SelectionControllerServices,
};
use interaction_editing::core::editing::selection_controller::{
    MouseEventWithSelectionHit, SelectionContextMenu,
};
use interaction_event_dispatch::core::dom::events::{
    event::EventTargetRef, node_event_targets::DomEventTargets,
};
use interaction_event_dispatch::core::input::event_handling_util::WebInputEventResult;
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::{
    web_mouse_event::WebMouseEvent, web_pointer_properties::PointF,
};
use interaction_input::ui::base::mojom::menu_source_type::MenuSourceType;

use super::event_handler::{EventHandlerTurn, HitTestResult as Hit, LocalFrameEventDispatch};
use super::event_handler_managers::MouseDefaultEvent;
use super::mouse_event_manager::{MouseDragLayoutRef, MouseEventManagerState};
use crate::core::frame::local_frame_view::{LocalFramePage, LocalFrameView};

/// SelectionController's frame effects outside selection: Settings, the
/// frame EventHandler's context menus and the middle-click paste command.
struct FrameSelectionServices<'t, 'scope> {
    turn: &'t dyn EventHandlerTurn<'scope>,
    frame: &'t Rc<()>,
    dispatcher: &'t dyn LocalFrameEventDispatch<'scope>,
}
impl SelectionControllerServices for FrameSelectionServices<'_, '_> {
    // frame_->GetSettings() (selection_controller.cc:431,979,1260).
    fn Settings(&self) -> MouseSelectionSettings {
        self.dispatcher.GetPage().GetMouseSelectionSettings()
    }
    // Source: selection_controller.cc:1218-1224,1260-1263:
    // frame_->GetEventHandler().ShowNonLocatedContextMenu(nullptr, source).
    fn ShowContextMenu(&self, kind: SelectionContextMenu) -> Result<(), &'static str> {
        self.turn.Frame(self.frame).Handler().ShowNonLocatedContextMenu(
            self.turn,
            None,
            match kind {
                SelectionContextMenu::Touch => MenuSourceType::kTouch,
                SelectionContextMenu::AdjustSelectionReset => MenuSourceType::kAdjustSelectionReset,
            },
        );
        Ok(())
    }
    // selection_controller.cc:1282-1318. Editor::ExecuteCommand runs
    // after mouseup listeners and the focused-frame check.
    fn ExecutePasteGlobalSelection(&self) -> Result<bool, &'static str> {
        self.dispatcher.ExecutePasteGlobalSelection()
    }
}

/// Runs `run` on the frame's SelectionController owner for one member
/// call; its failures fail the input at its end.
pub fn WithMouseSelection<'scope, T>(
    turn: &dyn EventHandlerTurn<'scope>,
    frame: &Rc<()>,
    dispatcher: &dyn LocalFrameEventDispatch<'scope>,
    run: impl FnOnce(&Rc<FrameMouseSelection<'_>>) -> T,
) -> T {
    let state = turn
        .Frame(frame)
        .Handler()
        .GetSelectionController()
        .State()
        .clone();
    let services = FrameSelectionServices {
        turn,
        frame,
        dispatcher,
    };
    let selection = dispatcher.PointerSelection()
        .expect("bound selection transaction")
        .BindMouseSelection(state, &services);
    let value = run(&selection);
    match selection.TakeError() {
        None => {}
        Some(MouseSelectionError::SourceLeaf(leaf)) => dispatcher.MissingSourceLeaf(leaf),
        Some(MouseSelectionError::Geometry(error)) => {
            dispatcher.InputFailed(format!("SelectionController geometry: {error:?}"))
        }
    }
    value
}

/// Restores the focused text control's cached selection after a mouse
/// transaction published the selection's DOM endpoints (Rechrom keeps a
/// text control's selection as UTF-16 offsets on the control), so the
/// final mouse event reaches caret/selection Paint.
pub fn ActivateFocusedTextControlSelection(dispatcher: &dyn LocalFrameEventDispatch<'_>) {
    let focused = dispatcher.FocusedNodeId();
    dispatcher.Selection().ActivateFocusedTextControlSelection(focused);
}

/// AnnotationAgentImpl::IsOverAnnotation (annotation_agent_impl.cc) over
/// the frame's selection geometry.
pub fn AnnotationAtHit<'scope>(
    turn: &dyn EventHandlerTurn<'scope>,
    frame: &Rc<()>,
    dispatcher: &dyn LocalFrameEventDispatch<'scope>,
    result: &Hit,
) -> Option<interaction_editing::core::editing::selection_hit_test::MarkerAnnotationType> {
    WithMouseSelection(turn, frame, dispatcher, |selection| {
        selection.AnnotationAtHit(result)
    })
}

/// Both a drag target and a selection use the Page's autoscroll controller.
/// Only a selection scroll asks the mouse manager to extend a selection.
struct FrameAutoscroll<'a, 'scope> {
    turn: &'a dyn EventHandlerTurn<'scope>,
    frame: &'a Rc<()>,
    dispatcher: &'a dyn LocalFrameEventDispatch<'scope>,
    page: Rc<dyn LocalFramePage + 'a>,
    mouse: Rc<MouseEventManagerState>,
}

impl<'a, 'scope> FrameAutoscroll<'a, 'scope> {
    fn new(
        turn: &'a dyn EventHandlerTurn<'scope>,
        frame: &'a Rc<()>,
        dispatcher: &'a dyn LocalFrameEventDispatch<'scope>,
    ) -> Self {
        Self {
            turn, frame, dispatcher,
            page: dispatcher.GetPage(),
            mouse: turn.Frame(frame).Handler().MouseEventManager().State().clone(),
        }
    }
    fn AutoscrollHost(&self) -> Option<Rc<dyn AutoscrollStopServices + '_>> {
        self.page.GetAutoscrollHost()
    }
}

/// MouseEventManager's press, release and drag default interfaces
/// (mouse_event_manager.cc:684-939) over a bound SelectionController.
pub struct FrameMouseDefaults<'a, 'scope> {
    scroll: FrameAutoscroll<'a, 'scope>,
    document: Rc<DomEventTargets>,
    view: Option<Rc<dyn LocalFrameView + 'a>>,
    selection: &'a Rc<FrameMouseSelection<'a>>,
}

/// Runs `run` over the frame's mouse default interfaces for one member
/// call, then restores the focused text control's selection.
pub fn WithMouseDefaults<'scope, T>(
    turn: &dyn EventHandlerTurn<'scope>,
    frame: &Rc<()>,
    dispatcher: &dyn LocalFrameEventDispatch<'scope>,
    run: impl FnOnce(&FrameMouseDefaults<'_, 'scope>) -> T,
) -> T {
    let value = WithMouseSelection(turn, frame, dispatcher, |selection| {
        run(&FrameMouseDefaults {
            scroll: FrameAutoscroll::new(turn, frame, dispatcher),
            document: dispatcher.GetDocument(),
            view: dispatcher.View(),
            selection,
        })
    });
    ActivateFocusedTextControlSelection(dispatcher);
    value
}

impl FrameMouseDefaults<'_, '_> {
    /// LocalFrameView::UpdateAllLifecyclePhasesExceptPaint before the drag's
    /// hit tests (mouse_event_manager.cc:858-862, autoscroll_controller.cc).
    fn UpdateLifecycleExceptPaint(&self) {
        if let Some(view) = &self.view {
            view.UpdateAllLifecyclePhasesExceptPaint();
        }
    }
}

/// The node's LayoutObject as the AutoscrollController's LayoutBox.
pub struct FrameDragLayout(Rc<dyn AutoscrollLayout>);
impl FrameDragLayout {
    /// Same resident layout owner consumed by Chromium's selection
    /// autoscroll; it carries identity, never a copied layout input tree.
    pub fn AutoscrollLayout(&self) -> Rc<dyn AutoscrollLayout> {
        self.0.clone()
    }
}

// MouseEventManager's press, release and drag default leaves
// (mouse_event_manager.cc:684-939) over the frame's SelectionController.
impl FrameMouseDefaults<'_, '_> {
    pub fn InnerNode(&self, result: &Hit) -> Option<EventTargetRef> {
        self.document.LiveTarget(*result.InnerNode()?)
    }
    pub fn IsUserNodeDraggable(&self, result: &Hit) -> bool {
        self.selection.IsUserNodeDraggable(result)
    }
    pub fn HandleSelectionMousePress(&self, h: &MouseDefaultEvent<'_>) -> bool {
        self.selection.Controller().HandleMousePressEvent(
            &MouseEventWithSelectionHit {
                event: h.event,
                hit: h.result,
            },
            self.selection.as_ref(),
        )
    }
    pub fn MouseDownMayStartSelect(&self) -> bool {
        self.selection.positions.selection.MouseDownMayStartSelect()
    }
    pub fn HasUserScrollableLayoutBox(&self, n: &EventTargetRef) -> bool {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(n)
            .is_some_and(|id| self.selection.IsUserScrollable(id))
    }
    // mouse_event_manager.cc:1205-1230: frame_->GetPage()->
    // GetAutoscrollController().StopAutoscroll() during a selection
    // autoscroll.
    pub fn StopSelectionAutoscrollIfNeeded(&self) {
        let Some(autoscroll) = self.scroll.page.GetAutoscrollController() else { return };
        if autoscroll.SelectionAutoscrollInProgress() {
            autoscroll.StopAutoscroll(&self.scroll);
        }
    }
    pub fn HandleSelectionMouseRelease(&self, h: &MouseDefaultEvent<'_>, p: PointF) -> bool {
        self.selection.Controller().HandleMouseReleaseEvent(
            &MouseEventWithSelectionHit {
                event: h.event,
                hit: h.result,
            },
            (p.x() as f64, p.y() as f64),
            self.selection.as_ref(),
        )
    }
    pub fn FlatTreeParent(&self, n: &EventTargetRef) -> Option<EventTargetRef> {
        self.document.FlatTreeParent(n)
    }
    pub fn GetLayoutObject(&self, n: &EventTargetRef) -> Option<MouseDragLayoutRef> {
        let id = interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(n)?;
        let layout = self.view.as_ref()?.AutoscrollLayoutForNode(id)?;
        Some(Rc::new(FrameDragLayout(layout)))
    }
    pub fn IsMenuListSelect(&self, n: &EventTargetRef) -> bool {
        self.document
            .ReadNode(n, |d, i| d.Node(i).IsHTMLElement("select") && d.SelectUsesMenuList(i))
            .unwrap_or(false)
    }
    pub fn PrepareForMouseDrag(&self) {
        self.UpdateLifecycleExceptPaint();
    }
    pub fn HandleSelectionMouseDragged(
        &self,
        h: &MouseDefaultEvent<'_>,
        down: PointF,
        _last: PointF,
    ) -> WebInputEventResult {
        self.selection.Controller().HandleMouseDraggedEvent(
            &MouseEventWithSelectionHit {
                event: h.event,
                hit: h.result,
            },
            (down.x() as f64, down.y() as f64),
            self.selection.as_ref(),
        )
    }
    pub fn MiddleClickAutoscrollInProgress(&self) -> bool {
        self.scroll.page
            .GetAutoscrollController()
            .is_some_and(|engine| engine.MiddleClickAutoscrollInProgress())
    }
    pub fn SelectedHtmlForClipboardIsEmpty(&self) -> bool {
        match self.scroll.dispatcher.Selection().SelectedHtmlForClipboard() {
            Ok(html) => html.is_empty(),
            // Chromium's FrameSelection::SelectedHtmlForClipboard returns a
            // String, and this drag/autoscroll eligibility probe treats an
            // unavailable serialized style as an empty selection. A
            // transiently unstyled endpoint must not escape the synchronous
            // input transaction as a terminal Page error.
            Err(
                interaction_editing::core::editing::serializers::styled_markup_serializer::SerializationError::MissingStyle,
            ) => true,
            Err(error) => {
                self.scroll.dispatcher
                    .InputFailed(format!("FrameSelection::SelectedHtmlForClipboard: {error:?}"));
                true
            }
        }
    }
    pub fn HasAutoscrollController(&self) -> bool {
        self.scroll.AutoscrollHost().is_some()
    }
    pub fn PrepareForSelectionAutoscroll(&self, _: &MouseDragLayoutRef) {
        self.UpdateLifecycleExceptPaint();
    }
    // mouse_event_manager.cc:918-925: frame_->GetPage()->
    // GetAutoscrollController().StartAutoscrollForSelection(layout_object).
    pub fn StartAutoscrollForSelection(&self, layout: &MouseDragLayoutRef) {
        if let Some(engine) = self.scroll.page.GetAutoscrollController() {
            engine.StartAutoscrollForSelection(&self.scroll, layout.AutoscrollLayout());
        }
    }
}

impl AutoscrollStopServices for FrameAutoscroll<'_, '_> {
    // Node::StopAutoscroll of the autoscrolling node (HTMLSelectElement's
    // listbox autoscroll).
    fn StopNodeAutoscroll(&self, layout: &dyn AutoscrollLayout) {
        if let Some(id) = layout.NodeId() {
            self.dispatcher.StopNodeAutoscroll(id);
        }
    }
    fn NotifyAutoscrollForSelectionInMainFrame(&self, active: bool) {
        if let Some(host) = self.AutoscrollHost() {
            host.NotifyAutoscrollForSelectionInMainFrame(active);
        }
    }
    fn SystemAutoscrollEnd(&self) {
        if let Some(host) = self.AutoscrollHost() {
            host.SystemAutoscrollEnd();
        }
    }
    fn SetCursorOverridden(&self, value: bool) {
        if let Some(host) = self.AutoscrollHost() {
            host.SetCursorOverridden(value);
        }
    }
    fn UpdateCursor(&self) {
        if let Some(host) = self.AutoscrollHost() {
            host.UpdateCursor();
        }
    }
}

impl SelectionAutoscrollFrame for FrameAutoscroll<'_, '_> {
    // autoscroll_controller.cc Animate: the frame EventHandler's
    // LastKnownMousePositionInRootFrame / MousePressed.
    fn LastKnownMousePositionInRootFrame(&self, _: &dyn AutoscrollLayout) -> PointF {
        self.mouse.LastKnownMousePositionInRootFrame()
    }
    fn MousePressed(&self, _: &dyn AutoscrollLayout) -> bool {
        self.mouse.MousePressed()
    }
    // EventHandler::UpdateSelectionForMouseDrag (mouse_event_manager.cc
    // UpdateSelectionForMouseDrag: the SelectionController at the last
    // known mouse position).
    fn UpdateSelectionForMouseDrag(&self, _: &dyn AutoscrollLayout) {
        self.turn.Frame(self.frame).Handler().UpdateSelectionForMouseDrag(self.turn);
        if self.dispatcher.PointerSelection().is_some() {
            ActivateFocusedTextControlSelection(self.dispatcher);
        }
    }
    fn AssertScrollLifecyclePrepared(&self, _: &dyn AutoscrollLayout) {
        debug_assert!(self.dispatcher.HasFrame());
    }
    // autoscroll_controller.cc ScheduleMainThreadAnimation:
    // page_->GetChromeClient().ScheduleAnimation(frame_view).
    fn ScheduleMainThreadAnimation(&self, _: &dyn AutoscrollLayout) {
        self.page.ScheduleAnimation();
    }
}

impl super::event_handler::EventHandler {
    /// ListBoxSelectType::DefaultEventHandler (select_type.cc:1390-1409).
    /// Resolve the box after the lifecycle update, which can detach it.
    pub fn StartListBoxAutoscroll<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: u64) {
        let dispatcher = self.Dispatcher(turn);
        let Some(view) = dispatcher.View() else { return };
        if !view.UpdateAllLifecyclePhasesExceptPaint() {
            return;
        }
        let Some(layout) = view.AutoscrollLayoutForNode(node) else { return };
        let frame = FrameAutoscroll::new(turn, self.FrameIdentity(), &*dispatcher);
        if let Some(engine) = frame.page.GetAutoscrollController() {
            engine.StartAutoscrollForSelection(&frame, layout);
        }
    }

    /// select_type.cc:1431-1442. Stop through the current turn to deliver
    /// HTMLSelectElement::StopAutoscroll to the original pressed node.
    pub fn StopListBoxAutoscroll<'scope>(&self, turn: &dyn EventHandlerTurn<'scope>, node: u64) -> bool {
        let dispatcher = self.Dispatcher(turn);
        let Some(engine) = dispatcher.GetPage().GetAutoscrollController() else { return false };
        let Some(layout) = dispatcher.View().and_then(|view| view.AutoscrollLayoutForNode(node)) else {
            return false;
        };
        if !engine.AutoscrollInProgressFor(&*layout) {
            return false;
        }
        let frame = FrameAutoscroll::new(turn, self.FrameIdentity(), &*dispatcher);
        engine.StopAutoscroll(&frame);
        true
    }
}

/// page->GetAutoscrollController().UpdateDragAndDrop(target's LayoutObject,
/// event position, timestamp) (event_handler.cc:1395-1397).
pub fn UpdateDragAndDropAutoscroll<'scope>(
    turn: &dyn EventHandlerTurn<'scope>,
    frame: &Rc<()>,
    dispatcher: &dyn LocalFrameEventDispatch<'scope>,
    target: Option<&EventTargetRef>,
    event: &WebMouseEvent,
) {
    let scroll = FrameAutoscroll::new(turn, frame, dispatcher);
    let Some(engine) = scroll.page.GetAutoscrollController() else { return };
    let layout = target
        .and_then(|node| interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node))
        .and_then(|id| dispatcher.View()?.AutoscrollLayoutForNode(id));
    engine.UpdateDragAndDrop(&scroll, layout, event.PositionInRootFrame(), event.TimeStamp());
}

/// AutoscrollController::Animate (autoscroll_controller.cc) for the frame
/// of the autoscrolling LayoutObject, after its lifecycle is up to date.
pub fn AnimateAutoscroll<'scope>(
    turn: &dyn EventHandlerTurn<'scope>,
    frame: &Rc<()>,
    dispatcher: &dyn LocalFrameEventDispatch<'scope>,
    now: TimeTicks,
) {
    let Some(engine) = dispatcher.GetPage().GetAutoscrollController() else { return };
    if let Some(view) = dispatcher.View() {
        if !view.UpdateAllLifecyclePhasesExceptPaint() {
            return;
        }
    }
    let scroll = FrameAutoscroll::new(turn, frame, dispatcher);
    engine.Animate(&scroll, now);
}
