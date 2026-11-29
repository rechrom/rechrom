//! Keyboard context-menu placement using EventHandler's original algorithm.
//! Source: event_handler.cc:2226-2382. The frame's selection services supply
//! the placement source; caret/viewport/outline queries retain their native
//! owners.
use super::*;
use crate::event_handling_unit::frame_interfaces::mouse_selection_services::PageMouseSelectionServicesOwner;
use crate::core::input::event_handler::EventHandler;
use interaction_input::ui::base::mojom::menu_source_type::MenuSourceType;

impl FrameManagerState {
    // Source: event_handler.cc:2226-2382 (EventHandler::ShowNonLocatedContextMenu
    // for WebFrameWidgetImpl::ShowContextMenu from the keyboard).
    pub fn ShowKeyboardContextMenu<'scope>(
        &self,
        handler: &EventHandler,
        turn: &dyn PageEventHandlerFrameRegistry<'scope>,
    ) -> Result<(), PointerInputError> {
        let c = self.Call(turn);
        PageMouseSelectionServicesOwner::new(
            &c.dispatcher,
            c.owners,
            c.geometry.clone(),
            c.controls.clone(),
        )
        .ShowNonLocatedContextMenu(handler, turn.Turn(), MenuSourceType::kKeyboard)
        .map_err(PointerInputError::SourceLeaf)
    }
}
