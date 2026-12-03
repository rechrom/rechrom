//! The frame's SelectionController and MouseEventManager press, release
//! and drag defaults for one member call (selection_controller.cc:
//! 1142-1356, mouse_event_manager.cc:684-939) and the Page's
//! AutoscrollController over them (autoscroll_controller.cc).
//!
//! The SelectionController is the translated one, specialized on the
//! frame's selection positions (`interaction_editing`'s
//! `FrameMouseSelection`), over the frame's editing dispatch, the Document's
//! focus owner and the frame EventHandler's SelectionController state. Its
//! LocalFrameView, Settings and hit test are [`FrameSelectionView`] over the
//! frame's [`LocalFrameView`] and [`LocalFramePage`]; its context menus are
//! the frame EventHandler's ShowNonLocatedContextMenu with the input's turn
//! and its middle-click paste is `interaction_editing`'s
//! ClipboardCommands::ExecutePasteGlobalSelection. MouseEventManager's
//! default interfaces ([`FrameMouseDefaults`]) and the selection autoscroll
//! frame run over the same selection. Core names no facade type.

use std::rc::Rc;

use interaction_default::core::page::autoscroll_controller::{
    AutoscrollController, AutoscrollLayout, AutoscrollStopServices, SelectionAutoscrollFrame,
};
use interaction_editing::core::editing::frame_mouse_selection::{
    FrameMouseSelection, MouseSelectionError, MouseSelectionSettings, SelectionControllerServices,
};
use interaction_editing::core::editing::frame_selection_positions::SelectionFrameView;
use interaction_editing::core::editing::selection_controller::{
    MouseEventWithSelectionHit, SelectionContextMenu, SelectionGeometry,
};
use interaction_event_dispatch::core::dom::events::{
    event::EventTargetRef, node_event_targets::DomEventTargets,
};
use interaction_event_dispatch::core::input::event_handling_util::WebInputEventResult;
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::{
    web_mouse_event::WebMouseEvent, web_pointer_properties::PointF,
};
use interaction_input::ui::base::mojom::menu_source_type::MenuSourceType;

use super::event_handler::{EventHandlerTurn, HitTestResult as Hit, LocalFrameEventDispatch};
use super::event_handler_managers::{MouseDefaultEvent, MouseDefaultFramePorts};
use super::mouse_event_manager::{
    MouseDragLayoutRef, MouseDraggedDefaultPort, MouseEventManagerState,
    MousePressDefaultPort, MouseReleaseDefaultPort,
};
use crate::core::frame::local_frame_view::{LocalFramePage, LocalFrameView};

/// The frame's LocalFrameView, Settings and resident hit test as its
/// SelectionController reads them (`interaction_editing`'s
/// `SelectionFrameView`): frame_->View(), frame_->GetSettings() and
/// LayoutView::HitTest.
pub struct FrameSelectionView<'d> {
    view: Option<Rc<dyn LocalFrameView + 'd>>,
    page: Rc<dyn LocalFramePage + 'd>,
}
impl<'d> FrameSelectionView<'d> {
    pub fn new(view: Option<Rc<dyn LocalFrameView + 'd>>, page: Rc<dyn LocalFramePage + 'd>) -> Self {
        Self { view, page }
    }
}
impl SelectionFrameView for FrameSelectionView<'_> {
    fn TextSettings(
        &self,
    ) -> Option<interaction_editing::core::editing::editing_behavior::InteractionTextSettings> {
        self.page.GetTextSettings()
    }
    fn HasView(&self) -> bool {
        self.view.is_some()
    }
    fn ConvertFromRootFrame(&self, p: (f64, f64)) -> Option<(f64, f64)> {
        let p = self
            .view
            .as_ref()?
            .ConvertFromRootFrame(PointF::new(p.0 as f32, p.1 as f32))?;
        Some((p.x() as f64, p.y() as f64))
    }
    fn HitTest(&self, location: HitTestLocation, request: u32) -> Result<Hit, String> {
        self.view
            .as_ref()
            .ok_or_else(|| "LocalFrame::View selection hit test".to_owned())?
            .HitTest(location, request)
            .ok_or_else(|| "LayoutView::HitTest selection".to_owned())
    }
}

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
    // Source: selection_controller.cc:1105-1120 HandlePasteGlobalSelection:
    // frame_->GetEditor().CreateCommand("PasteGlobalSelection").Execute()
    // (clipboard_commands.cc ExecutePasteGlobalSelection).
    fn ExecutePasteGlobalSelection(&self) -> Result<bool, &'static str> {
        interaction_editing::core::editing::commands::local_editor_commands::clipboard_commands::Execute(
            self.dispatcher.EditingDispatch(),
            interaction_editing::core::editing::commands::editor_command_table::ExecuteFunction::ClipboardCommands_ExecutePasteGlobalSelection,
        )
        .expect("clipboard command descriptor")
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
    let view: Rc<dyn SelectionFrameView + '_> =
        Rc::new(FrameSelectionView::new(dispatcher.View(), dispatcher.GetPage()));
    let selection = FrameMouseSelection::new(
        dispatcher.EditingDispatch(),
        dispatcher.GetDocumentFocus(),
        state,
        view,
        &services,
    );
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
    let focused = dispatcher
        .GetDocumentFocus()
        .InteractionState()
        .borrow()
        .focused_element
        .map(dom::Element::Id);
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
        SelectionGeometry::AnnotationAtHit(selection.as_ref(), result)
    })
}

/// MouseEventManager's press, release and drag default interfaces
/// (mouse_event_manager.cc:684-939) and the Page AutoscrollController's
/// selection frame and stop services, over the frame's SelectionController
/// for one member call.
pub struct FrameMouseDefaults<'a, 'scope> {
    dispatcher: &'a dyn LocalFrameEventDispatch<'scope>,
    document: Rc<DomEventTargets>,
    page: Rc<dyn LocalFramePage + 'a>,
    view: Option<Rc<dyn LocalFrameView + 'a>>,
    /// The frame EventHandler's MouseEventManager state.
    mouse: Rc<MouseEventManagerState>,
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
    let mouse = turn.Frame(frame).Handler().MouseEventManager().State().clone();
    let value = WithMouseSelection(turn, frame, dispatcher, |selection| {
        run(&FrameMouseDefaults {
            dispatcher,
            document: dispatcher.GetDocument(),
            page: dispatcher.GetPage(),
            view: dispatcher.View(),
            mouse,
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
    /// The embedding's AutoscrollController host (its ChromeClient effects).
    fn AutoscrollHost(&self) -> Option<Rc<dyn AutoscrollStopServices + '_>> {
        self.page.GetAutoscrollHost()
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

impl<'h> MouseDefaultFramePorts<'h> for FrameMouseDefaults<'_, '_> {
    fn InnerNode(&self, result: &Hit) -> Option<EventTargetRef> {
        self.document.LiveTarget(*result.InnerNode()?)
    }
    fn IsUserNodeDraggable(&self, result: &Hit) -> bool {
        self.selection.IsUserNodeDraggable(result)
    }
}

impl MousePressDefaultPort<MouseDefaultEvent<'_>> for FrameMouseDefaults<'_, '_> {
    fn ConvertFromRootFrame(&self, p: PointF) -> PointF {
        let p = self
            .selection
            .ConvertRootPointToContents((p.x() as f64, p.y() as f64));
        PointF::new(p.0 as f32, p.1 as f32)
    }
    // Document::SetSequentialFocusNavigationStartingPoint (document.cc).
    fn SetSequentialFocusNavigationStartingPoint(&self, n: Option<&EventTargetRef>) {
        let id = n.and_then(|n| interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(n));
        interaction_focus::core::dom::document_focus::SetSequentialFocusNavigationStartingPoint(
            self.dispatcher.GetDocumentFocus().DOMOwner(),
            id,
        )
    }
    fn HandleSelectionMousePress(&self, h: &MouseDefaultEvent<'_>) -> bool {
        self.selection.Controller().HandleMousePressEvent(
            &MouseEventWithSelectionHit {
                event: h.event,
                hit: h.result,
            },
            self.selection.as_ref(),
        )
    }
    fn MouseDownMayStartSelect(&self) -> bool {
        self.selection.positions.selection.MouseDownMayStartSelect()
    }
    fn HasUserScrollableLayoutBox(&self, n: &EventTargetRef) -> bool {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(n)
            .is_some_and(|id| self.dispatcher.GetDocumentFocus().layout.IsUserScrollable(id))
    }
}

impl MouseReleaseDefaultPort<MouseDefaultEvent<'_>> for FrameMouseDefaults<'_, '_> {
    // mouse_event_manager.cc:1205-1230: frame_->GetPage()->
    // GetAutoscrollController().StopAutoscroll() during a selection
    // autoscroll.
    fn StopSelectionAutoscrollIfNeeded(&self) {
        let autoscroll = self.page.GetAutoscrollController();
        if autoscroll.SelectionAutoscrollInProgress() {
            autoscroll.StopAutoscroll(self);
        }
    }
    fn HandleSelectionMouseRelease(&self, h: &MouseDefaultEvent<'_>, p: PointF) -> bool {
        self.selection.Controller().HandleMouseReleaseEvent(
            &MouseEventWithSelectionHit {
                event: h.event,
                hit: h.result,
            },
            (p.x() as f64, p.y() as f64),
            self.selection.as_ref(),
        )
    }
}

impl MouseDraggedDefaultPort<MouseDefaultEvent<'_>> for FrameMouseDefaults<'_, '_> {
    // Source Settings.json5:354-355; this Page has no overriding mutation.
    fn BarrelButtonForDragEnabled(&self) -> bool {
        false
    }
    fn FlatTreeParent(&self, n: &EventTargetRef) -> Option<EventTargetRef> {
        self.document.FlatTreeParent(n)
    }
    fn GetLayoutObject(&self, n: &EventTargetRef) -> Option<MouseDragLayoutRef> {
        let id = interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(n)?;
        let layout = self.view.as_ref()?.AutoscrollLayoutForNode(id)?;
        Some(Rc::new(FrameDragLayout(layout)))
    }
    fn IsMenuListSelect(&self, n: &EventTargetRef) -> bool {
        self.document
            .ReadNode(n, |d, i| d.Node(i).IsHTMLElement("select") && d.SelectUsesMenuList(i))
            .unwrap_or(false)
    }
    fn PrepareForMouseDrag(&self) {
        self.UpdateLifecycleExceptPaint();
    }
    fn HandleSelectionMouseDragged(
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
    fn MiddleClickAutoscrollInProgress(&self) -> bool {
        self.page
            .GetAutoscrollController()
            .MiddleClickAutoscrollInProgress()
    }
    fn SelectedHtmlForClipboardIsEmpty(&self) -> bool {
        match self.dispatcher.Selection().SelectedHtmlForClipboard() {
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
                self.dispatcher
                    .InputFailed(format!("FrameSelection::SelectedHtmlForClipboard: {error:?}"));
                true
            }
        }
    }
    fn HasAutoscrollController(&self) -> bool {
        self.AutoscrollHost().is_some()
    }
    fn PrepareForSelectionAutoscroll(&self, _: &MouseDragLayoutRef) {
        self.UpdateLifecycleExceptPaint();
    }
    // mouse_event_manager.cc:918-925: frame_->GetPage()->
    // GetAutoscrollController().StartAutoscrollForSelection(layout_object).
    fn StartAutoscrollForSelection(&self, layout: &MouseDragLayoutRef) {
        if self.AutoscrollHost().is_some() {
            AutoscrollController::WithState(self, &self.page.GetAutoscrollController())
                .StartAutoscrollForSelection(layout.AutoscrollLayout());
        }
    }
}

impl AutoscrollStopServices for FrameMouseDefaults<'_, '_> {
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

impl SelectionAutoscrollFrame for FrameMouseDefaults<'_, '_> {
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
        let point = self.mouse.LastKnownMousePositionInRootFrame();
        self.selection.Controller().UpdateSelectionForMouseDragInRootFrame(
            (point.x() as f64, point.y() as f64),
            self.dispatcher.GetDocumentFocus().lifecycle.HasFrame(),
            self.selection.as_ref(),
        );
    }
    fn AssertScrollLifecyclePrepared(&self, _: &dyn AutoscrollLayout) {
        debug_assert!(self.dispatcher.GetDocumentFocus().lifecycle.HasFrame());
    }
    // autoscroll_controller.cc ScheduleMainThreadAnimation:
    // page_->GetChromeClient().ScheduleAnimation(frame_view).
    fn ScheduleMainThreadAnimation(&self, _: &dyn AutoscrollLayout) {
        self.page.ScheduleAnimation();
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
    WithMouseDefaults(turn, frame, dispatcher, |defaults| {
        let layout = target
            .and_then(|node| interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node))
            .and_then(|id| defaults.view.as_ref()?.AutoscrollLayoutForNode(id));
        AutoscrollController::WithState(defaults, &defaults.page.GetAutoscrollController())
            .UpdateDragAndDrop(layout, event.PositionInRootFrame(), event.TimeStamp());
    })
}

/// AutoscrollController::Animate (autoscroll_controller.cc) for the frame
/// of the autoscrolling LayoutObject, after its lifecycle is up to date.
pub fn AnimateAutoscroll<'scope>(
    turn: &dyn EventHandlerTurn<'scope>,
    frame: &Rc<()>,
    dispatcher: &dyn LocalFrameEventDispatch<'scope>,
    now: TimeTicks,
) {
    if dispatcher.GetPage().GetAutoscrollHost().is_none() {
        return;
    }
    if let Some(view) = dispatcher.View() {
        if !view.UpdateAllLifecyclePhasesExceptPaint() {
            return;
        }
    }
    WithMouseDefaults(turn, frame, dispatcher, |defaults| {
        AutoscrollController::WithState(defaults, &defaults.page.GetAutoscrollController())
            .Animate(now);
    })
}
