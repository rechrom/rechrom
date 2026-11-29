//! The frame interfaces EventHandler's SelectionController, MouseEventManager
//! and GestureManager members run their translated managers over (core/
//! input/event_handler_managers.rs `SelectionControllerFrame`,
//! `MouseEventManagerFrame`, `GestureManagerFrame`). Chromium:
//! event_handler.cc:269-302; mouse_event_manager.cc:120-157,541-939;
//! selection_controller.cc:1430-1524; gesture_manager.cc:62-835.
//!
//! The frame's state is constructed once per frame with its
//! EventHandlingUnit entry and holds the frame's retained manager states. The
//! input's turn (`EventHandlerTurn::Dispatcher`, the binding's
//! `BoundFrameDispatch`) lends one [`InputCall`] per member call, which binds
//! the frame's dispatcher, resident geometry, scroll controls and
//! ScrollManager for that call only; no listener scope or Layout loan is
//! retained. Infallible source interfaces record their first failure, which
//! the turn drains through [`EventHandlerManagersFinish`] before returning an
//! input result.
mod context_menu;
mod gesture_targeting_binding;
mod mouse_view;
use super::super::*;
use super::{Context, PageGestureHitFrame, PointerBorrow, SelectionPorts};
use crate::event_handling_unit::event_handler_frame::{PageEventHandlerFrameRegistry, PageEventHandlerNodes};
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::{
    hit_testing_unit::pointer_hit_test::PagePointerGeometry,
    event_handling_unit::source_input_managers::ResidentCursorOwners,
};
use interaction_input::public::common::input::{
    web_mouse_event::WebMouseEvent, web_pointer_properties::PointF,
};
use crate::core::input::{
    event_handler::{HitTestResult as Hit, NodeRef},
    event_handler_managers::{
        GestureHitFrame, GestureManagerFrame, GestureManagerPorts, MouseDefaultFramePorts,
        MouseEventManagerFrame, SelectionControllerFrame,
    },
    mouse_event_manager::{
        MouseDragPort, MouseDragTransactionPorts, MouseFeatures, MouseFocusHitTest,
        MouseFocusPorts,
    },
    pointer_event_manager::PointerEventManager,
};
pub use gesture_targeting_binding::PageGestureTargetingOperations;
use interaction_editing::core::editing::selection_controller::{
    PreparedSelectionGeometry, SelectionControllerEntry,
};
use interaction_scrolling::core::input::scroll_manager::ScrollManager;
use crate::native_interaction::InteractionError;
use crate::core::input::mouse_event_manager::MouseFrameViewPort;
use mouse_view::{PageEventHandlerMouseFeatures, PageEventHandlerMouseView};

/// One member's input failure sink. The first failure of an input is kept
/// and later calls of the same input return their rejected value; the turn
/// drains it at the input's end, so the next input starts unfailed.
#[derive(Default)]
pub(crate) struct InputErrors {
    failed: Cell<bool>,
    error: RefCell<Option<PointerInputError>>,
}
impl InputErrors {
    pub(crate) fn Fault(&self, error: PointerInputError) {
        if !self.failed.replace(true) {
            *self.error.borrow_mut() = Some(error);
        }
    }
    pub(crate) fn Failed(&self) -> bool {
        self.failed.get()
    }
    pub(crate) fn Finish(&self) -> Result<(), PointerInputError> {
        self.failed.set(false);
        self.error.borrow_mut().take().map_or(Ok(()), Err)
    }
}

/// The frame's identity and retained manager states, shared by the frame
/// interfaces of its SelectionController, MouseEventManager and
/// GestureManager members (they share one failure sink, as their source
/// calls interleave).
pub(crate) struct FrameManagerState {
    pub(crate) identity: Rc<()>,
    pub(crate) owners: ResidentCursorOwners,
    pub(crate) errors: InputErrors,
}

/// The frame's services bound to one call of the input's turn: its
/// dispatcher, resident geometry, scroll controls and ScrollManager.
pub(crate) struct FrameCallServices<'scope> {
    pub(crate) dispatcher: EventDispatcher<'scope, 'scope>,
    pub(crate) nodes: Rc<PageEventHandlerNodes>,
    pub(crate) geometry: Rc<dyn PagePointerGeometry>,
    pub(crate) controls: Rc<PagePointerScrollControlOwners>,
    pub(crate) scroll: Rc<ScrollManager>,
}
impl<'scope> FrameCallServices<'scope> {
    /// The frame's services for this call. The turn bound the frame (and
    /// checked its geometry and scroll owners) before its EventHandler ran.
    pub(crate) fn Bind(turn: &dyn PageEventHandlerFrameRegistry<'scope>, identity: &Rc<()>) -> Self {
        let dispatcher = turn.InputDispatcher(identity);
        let pointer = dispatcher
            .units
            .event_handling
            .pointer_binding
            .borrow()
            .clone()
            .expect("the input's turn binds the frame's resident geometry");
        let scroll = dispatcher
            .units
            .scrolling
            .native_scroll
            .borrow()
            .clone()
            .expect("the input's turn binds the frame's ScrollManager")
            .ScrollManager();
        let nodes = PageEventHandlerNodes::new(dispatcher.KeyboardTargets(), pointer.geometry.clone());
        Self {
            dispatcher,
            nodes,
            geometry: pointer.geometry,
            controls: pointer.controls,
            scroll,
        }
    }
}

impl FrameManagerState {
    /// The frame's interfaces for one member call of the input's turn.
    pub(crate) fn Call<'a, 'scope>(&'a self, turn: &'a dyn PageEventHandlerFrameRegistry<'scope>) -> InputCall<'a, 'scope> {
        let services = FrameCallServices::Bind(turn, &self.identity);
        debug_assert!(Rc::ptr_eq(
            &self.owners.selection,
            &services.dispatcher.units.event_handling.source_input.selection
        ));
        let binding = turn;
        let view = PageEventHandlerMouseView {
            dispatcher: services.dispatcher.clone(),
            registry: binding,
            identity: &self.identity,
            modifiers: binding.Modifiers(),
            page_active: binding.PageActive(&self.identity),
            cursor_visible: binding.CursorVisible(&self.identity),
            errors: &self.errors,
        };
        InputCall {
            dispatcher: services.dispatcher,
            owners: &self.owners,
            nodes: services.nodes,
            geometry: services.geometry,
            controls: services.controls,
            scroll: services.scroll,
            view,
            features: PageEventHandlerMouseFeatures,
            errors: &self.errors,
        }
    }
}

/// The frame's facade owners of EventHandler's members, constructed once per
/// frame over the frame's retained manager states: the shared frame state of
/// the SelectionController, MouseEventManager and GestureManager interfaces,
/// the KeyboardEventManager interfaces' owner and the failure sinks.
pub(crate) struct PageEventHandlerOperations {
    pub(crate) frame: Rc<FrameManagerState>,
    pub(crate) keyboard_event_manager:
        crate::event_handling_unit::keyboard_event_manager::PageKeyboardEventManagerFrameOwner,
    /// The failure sink of the frame's pointer interfaces lent to the
    /// PointerEventManager member (`BoundFrameDispatch::PointerFrame`).
    pub(crate) pointer_errors: InputErrors,
    pub(crate) gesture_targeting: PageGestureTargetingOperations,
}

impl PageEventHandlerOperations {
    pub(crate) fn new(identity: Rc<()>, owners: &ResidentCursorOwners) -> Self {
        Self {
            frame: Rc::new(FrameManagerState {
                identity: identity.clone(),
                owners: owners.clone(),
                errors: InputErrors::default(),
            }),
            keyboard_event_manager:
                crate::event_handling_unit::keyboard_event_manager::PageKeyboardEventManagerFrameOwner::new(
                    identity,
                ),
            pointer_errors: InputErrors::default(),
            gesture_targeting: PageGestureTargetingOperations::default(),
        }
    }
}

/// Drains every member's failure of the input that just ended; all are
/// drained even after one has failed.
pub(crate) fn EventHandlerManagersFinish(
    operations: &PageEventHandlerOperations,
) -> Result<(), InteractionError> {
    let shared = operations.frame.errors.Finish();
    let pointer = operations.pointer_errors.Finish();
    let targeting = operations.gesture_targeting.Finish();
    let keyboard = operations.keyboard_event_manager.Finish();
    shared
        .and(pointer)
        .and(targeting)
        .map_err(|error| InteractionError::SourceInput(error.to_string()))?;
    keyboard.map_err(|error| InteractionError::SourceInput(error.into()))
}

/// The frame's interfaces for one member call bound to the input's turn.
pub(crate) struct InputCall<'a, 'scope> {
    dispatcher: EventDispatcher<'scope, 'scope>,
    owners: &'a ResidentCursorOwners,
    nodes: Rc<PageEventHandlerNodes>,
    geometry: Rc<dyn PagePointerGeometry>,
    controls: Rc<PagePointerScrollControlOwners>,
    scroll: Rc<ScrollManager>,
    view: PageEventHandlerMouseView<'a, 'scope>,
    features: PageEventHandlerMouseFeatures,
    errors: &'a InputErrors,
}

impl<'a, 'scope> InputCall<'a, 'scope> {
    fn Fault(&self, error: PointerInputError) {
        self.errors.Fault(error);
    }
    fn Run<T>(&self, rejected: T, run: impl FnOnce() -> Result<T, PointerInputError>) -> T {
        if self.errors.Failed() {
            return rejected;
        }
        match run() {
            Ok(value) => value,
            Err(error) => {
                self.Fault(error);
                rejected
            }
        }
    }
    fn WithPointer<T>(
        &self,
        rejected: T,
        run: impl FnOnce(
            &PointerEventManager<'_>,
            &super::super::pointer_input::PagePointerContext<'_, '_, '_>,
        ) -> Result<T, PointerInputError>,
    ) -> T {
        self.Run(rejected, || {
            let (value, _) = self.dispatcher.WithPointerManager(
                self.owners,
                self.geometry.clone(),
                self.controls.clone(),
                run,
            )?;
            Ok(value)
        })
    }
    fn Defaults(&self) -> gesture_mouse_defaults::PageGestureMouseDefaults<'_, 'scope, 'scope> {
        gesture_mouse_defaults::PageGestureMouseDefaults::new(
            &self.dispatcher,
            self.owners,
            self.geometry.clone(),
            self.controls.clone(),
        )
    }
    fn WithSelection<T>(
        &self,
        rejected: T,
        run: impl FnOnce(&Rc<mouse_selection::PageMouseSelection<'_, 'scope, 'scope>>) -> T,
    ) -> T {
        self.Run(rejected, || {
            let services = mouse_selection_services::PageMouseSelectionServicesOwner::new(
                &self.dispatcher,
                self.owners,
                self.geometry.clone(),
                self.controls.clone(),
            );
            let selection = mouse_selection::PageMouseSelection::new(
                &self.dispatcher,
                self.geometry.clone(),
                &services,
            );
            let value = run(&selection);
            if let Some(error) = selection.TakeError() {
                return Err(match error {
                    mouse_selection::MouseSelectionError::SourceLeaf(leaf) => {
                        PointerInputError::SourceLeaf(leaf)
                    }
                    mouse_selection::MouseSelectionError::Geometry(error) => {
                        PointerInputError::GestureSelection(format!("{error:?}"))
                    }
                });
            }
            Ok(value)
        })
    }
}

impl SelectionControllerFrame for InputCall<'_, '_> {
    fn WithController(
        &self,
        run: &mut dyn FnMut(&dyn SelectionControllerEntry<Hit>, &dyn PreparedSelectionGeometry),
    ) {
        self.WithSelection((), |selection| run(&selection.Controller(), selection.as_ref()));
    }
    fn ActivateFocusedTextControlSelection(&self) {
        if self.errors.Failed() {
            return;
        }
        self.dispatcher
            .FrameSelection()
            .ActivateFocusedTextControlSelection(self.dispatcher.units.state.borrow().focused_node_id);
    }
}

impl MouseEventManagerFrame for InputCall<'_, '_> {
    fn View(&self) -> &dyn MouseFrameViewPort {
        &self.view
    }
    fn Features(&self) -> &dyn MouseFeatures {
        &self.features
    }
    fn WithDragPorts(
        &self,
        run: &mut dyn FnMut(&MouseDragTransactionPorts<'_, dyn MouseDragPort + '_>),
    ) {
        self.WithPointer((), |_, pointer| {
            let drag = mouse_drag::PageMouseDrag { pointer };
            let ports = drag.Ports();
            run(&MouseDragTransactionPorts {
                nodes: ports.nodes,
                dispatch: ports.dispatch,
                view: ports.view,
                selection: ports.selection,
                drag: ports.drag as &dyn MouseDragPort,
                suppress_pointer_stream_after_drag: ports.suppress_pointer_stream_after_drag,
            });
            Ok(())
        });
    }
    fn DragEnded(&self) {
        self.owners.drag.DragEnded();
    }
    fn WithFocusPorts(
        &self,
        result: &Hit,
        run: &mut dyn FnMut(&MouseFocusPorts<'_>, &dyn MouseFocusHitTest),
    ) {
        self.Run((), || {
            if self.dispatcher.units.focus.focus_navigation.borrow().is_none() {
                return Err(PointerInputError::SourceLeaf(
                    "FocusController LocalFrame owner",
                ));
            }
            let ports = crate::event_handling_unit::mouse_focus::PageMouseFocus::new(
                self.dispatcher.document.clone(),
                self.dispatcher.targets.clone(),
                self.dispatcher.units.state.clone(),
                self.dispatcher.units.editing.editor.clone(),
                self.dispatcher.units.editing.selections.clone(),
                self.dispatcher.units.event_handling.mouse_frame_geometry.borrow().clone(),
                self.dispatcher.focus_services.clone(),
                Rc::new(|| {
                    if let Err(error) = self.dispatcher.FocusNativeDocumentView() {
                        self.Fault(error);
                    }
                }),
                Rc::new(self.dispatcher.clone()),
            );
            let frame_view_scrollbar = match result.GetScrollbar() {
                None => false,
                Some(scrollbar) => {
                    let owner = scrollbar.NativeScrollbarOwner().ok_or(
                        PointerInputError::SourceLeaf("HitTestResult native scrollbar owner"),
                    )?;
                    // The result roots this exact native owner for the query.
                    let native = unsafe { owner.Get().as_ref() }
                        .ok_or(PointerInputError::DetachedTarget)?;
                    native
                        .InputScrollState()
                        .ok_or(PointerInputError::SourceLeaf("Scrollbar::GetLayoutBox"))?
                        .is_layout_view
                }
            };
            let hit = crate::event_handling_unit::mouse_focus::PageMouseFocusHit {
                over_scrollbar: result.GetScrollbar().is_some(),
                frame_view_scrollbar,
            };
            run(&ports.Ports(), &hit);
            Ok(())
        });
    }
    fn WithDefaultPorts<'h>(&self, run: &mut dyn FnMut(&dyn MouseDefaultFramePorts<'h>)) {
        self.Run((), || self.Defaults().WithPorts(run));
    }
}

impl GestureManagerFrame for InputCall<'_, '_> {
    fn WithManagerPorts(&self, run: &mut dyn FnMut(GestureManagerPorts<'_>)) {
        self.WithPointer((), |pointer, ctx| {
            let context = Rc::new(Context {
                pointer: ctx,
                errors: Default::default(),
            });
            let selection = Rc::new(gesture_selection::PageGestureSelection::new(
                &self.dispatcher,
                self.geometry.clone(),
            ));
            let hit: Rc<dyn GestureHitFrame> = Rc::new(PageGestureHitFrame {
                document: self.dispatcher.document.clone(),
                targets: self.dispatcher.targets.clone(),
                controls: self.controls.clone(),
                error: context.errors.clone(),
            });
            run(GestureManagerPorts {
                frame: context.clone(),
                scroll: self.scroll.clone(),
                mouse: context.clone(),
                pointer: Rc::new(PointerBorrow(pointer)),
                selection: Rc::new(SelectionPorts {
                    selection: selection.clone(),
                    errors: context.errors.clone(),
                    pointer_error: &ctx.error,
                    defaults: self.Defaults(),
                }),
                hit,
            });
            if let Some(error) = selection.TakeError() {
                return Err(PointerInputError::GestureSelection(format!("{error:?}")));
            }
            if let Some(error) = context.errors.borrow_mut().take() {
                return Err(error);
            }
            Ok(())
        });
    }
}
