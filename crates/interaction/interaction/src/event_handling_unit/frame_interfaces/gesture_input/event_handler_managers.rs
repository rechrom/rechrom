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
use super::super::*;
use crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameRegistry;
use crate::{
    hit_testing_unit::pointer_hit_test::PagePointerGeometry,
    event_handling_unit::source_input_managers::ResidentCursorOwners,
};
use crate::core::input::{
    event_handler::HitTestResult as Hit,
    event_handler_managers::{
        MouseDefaultFramePorts, MouseEventManagerFrame, SelectionControllerFrame,
    },
    mouse_event_manager::{
        MouseFocusHitTest,
        MouseFocusPorts,
    },
};
use interaction_editing::core::editing::selection_controller::{
    PreparedSelectionGeometry, SelectionControllerEntry,
};
use crate::native_interaction::InteractionError;

pub(crate) use crate::event_handling_unit::input_errors::{InputErrors, PointerInputError};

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
/// dispatcher and resident geometry.
pub(crate) struct FrameCallServices<'scope> {
    pub(crate) dispatcher: EventDispatcher<'scope, 'scope>,
    pub(crate) geometry: Rc<dyn PagePointerGeometry>,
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
        Self {
            dispatcher,
            geometry: pointer.geometry,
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
        InputCall {
            dispatcher: services.dispatcher,
            owners: &self.owners,
            geometry: services.geometry,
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
    /// The failure sink of the leaves the frame has no owner for
    /// (`LocalFrameEventDispatch::MissingSourceLeaf`).
    pub(crate) gesture_targeting: InputErrors,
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
            gesture_targeting: InputErrors::default(),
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
    geometry: Rc<dyn PagePointerGeometry>,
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
    fn Defaults(&self) -> gesture_mouse_defaults::PageGestureMouseDefaults<'_, 'scope, 'scope> {
        gesture_mouse_defaults::PageGestureMouseDefaults::new(
            &self.dispatcher,
            self.owners,
            self.geometry.clone(),
        )
    }
    fn WithSelection<T>(
        &self,
        rejected: T,
        run: impl FnOnce(&Rc<interaction_editing::core::editing::frame_mouse_selection::FrameMouseSelection<'_>>) -> T,
    ) -> T {
        self.Run(rejected, || {
            let services =
                mouse_selection_services::PageMouseSelectionServicesOwner::new(&self.dispatcher);
            let selection = mouse_selection_services::PageMouseSelection(
                &self.dispatcher,
                self.geometry.clone(),
                &services,
            );
            let value = run(&selection);
            if let Some(error) = selection.TakeError() {
                return Err(match error {
                    interaction_editing::core::editing::frame_mouse_selection::MouseSelectionError::SourceLeaf(leaf) => {
                        PointerInputError::SourceLeaf(leaf)
                    }
                    interaction_editing::core::editing::frame_mouse_selection::MouseSelectionError::Geometry(error) => {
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
    fn AnnotationAtHit(
        &self,
        result: &Hit,
    ) -> Option<interaction_editing::core::editing::selection_hit_test::MarkerAnnotationType> {
        use interaction_editing::core::editing::selection_controller::SelectionGeometry;
        self.WithSelection(None, |selection| {
            SelectionGeometry::AnnotationAtHit(selection.as_ref(), result)
        })
    }
}

impl MouseEventManagerFrame for InputCall<'_, '_> {
    fn WithFocusPorts(
        &self,
        result: &Hit,
        run: &mut dyn FnMut(&MouseFocusPorts<'_>, &dyn MouseFocusHitTest),
    ) {
        self.Run((), || {
            let navigation = self.dispatcher.units.focus.focus_navigation.borrow().clone().ok_or(
                PointerInputError::SourceLeaf("FocusController LocalFrame owner"),
            )?;
            let ports = crate::core::input::mouse_focus::FrameMouseFocus::new(
                self.dispatcher.targets.clone(),
                self.dispatcher.units.editing.editor.clone(),
                self.dispatcher.units.editing.selections.clone(),
                self.dispatcher.units.event_handling.mouse_frame_geometry.borrow().is_some(),
                self.dispatcher.focus_services.clone(),
                navigation,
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
            let hit = crate::core::input::mouse_focus::MouseFocusScrollbarHit {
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

