//! Native FrameSelection assembly for one Document. The frame lends its
//! selection controller and retains the result. Back edges to the frame,
//! the event handler and the focus client remain weak.

#![allow(non_snake_case)]

mod dom_selection;
mod element;
mod frame_selection_focus;
mod geometry;
mod selection_focus;
mod text_control_element;

pub use dom_selection::{DOMSelectionSnapshot, DomSelection};
pub use text_control_element::{
    ControlSelectionSource, TextControlElement, TextControlSelectionSnapshot,
};

pub use geometry::{ISelectionGeometry, SelectionHit};

use interaction_editing_core::core::editing::{
    frame_selection_view::FrameSelectionView,
    local_frame_selection::{EditingMarkupHost, FrameSelectionHost, PageFrameSelection},
    selection_controller::SelectionControllerState,
};
use interaction_focus::{
    core::page::{focus_navigation_owner::PageFocusNavigationActions},
    ISelectionFocus,
};
use interaction_hit_testing::FrameHostBinding;
use interaction_hit_testing::frame::{ChromeClient, FrameScheduler};
use layout::values::LayoutEditingState;
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

pub use interaction_editing_core::core::editing::local_frame_selection::ISelectionFrameClient;

pub struct SelectionBinding<'a> {
    pub traversal: Option<Rc<interaction_hit_testing::HitTestEngines>>,
    pub frame: FrameHostBinding,
    pub chrome: Rc<dyn ChromeClient>,
    pub scheduler: Rc<dyn FrameScheduler>,
    pub editing: Rc<LayoutEditingState>,
    pub markup: Rc<dyn EditingMarkupHost>,
    pub state: Rc<RefCell<dom::UserInteractionState>>,
    pub actions: &'a Rc<PageFocusNavigationActions>,
    pub controller: &'a Rc<SelectionControllerState>,
    pub client: Weak<dyn ISelectionFrameClient>,
}

pub struct SelectionEngine;

impl SelectionEngine {
    /// LocalFrame::Selection and FrameSelection::NotifyEventHandlerForSelectionChange
    /// (frame_selection.cc:1180-1182). Complete both directions of focus
    /// dispatch before publishing either owner.
    pub fn BindDocument(
        &self,
        binding: SelectionBinding<'_>,
    ) -> (Rc<PageFrameSelection>, Rc<dyn ISelectionFocus>) {
        let view = FrameSelectionView {
            traversal: binding.traversal,
            host: binding.frame,
        };
        let host = FrameSelectionHost::new(
            binding.actions.DOMOwner().clone(),
            view,
            binding.chrome,
            binding.scheduler,
            binding.editing,
            binding.markup,
            binding.client,
        );
        let focus_effects = frame_selection_focus::FrameSelectionFocus::new(
            binding.state,
            host.clone(),
            binding.actions.Layout().clone(),
        );
        let selection =
            PageFrameSelection::new(host, focus_effects, binding.controller);
        let focus = selection_focus::SelectionFocusActions::new(
            binding.actions.clone(),
            selection.clone(),
        );
        (selection, focus)
    }
}
