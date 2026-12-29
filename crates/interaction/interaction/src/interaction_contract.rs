//! Rechrom's Page/DOM boundary values, independent of translated dispatch.
//!
//! These are adapters, not Chromium source objects. DOM retains its canonical
//! interaction state and mutations; callbacks carry those same values without
//! introducing a second document, state model, or dispatch implementation.

#![allow(non_snake_case)]

use dom::dom_mutation::DOMMutation;
use std::rc::Rc;

pub use dom::InteractionStateMutation;
pub type InteractionState = dom::UserInteractionState;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InteractionResult {
    pub target_node_id: Option<u64>,
    pub default_prevented: bool,
    pub propagation_stopped: bool,
    /// Authoritative native input disposition, independent of DOM cancelation.
    pub input_result:
        Option<interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult>,
}

/// Immutable submission admission lease and original DOM identities. Browser
/// checks them when the scheduled task runs before it creates a new context.
pub use interaction_default::default_actions_unit::input_types::FormSubmissionScheduling;
/// Navigation decisions frozen before the synchronous formdata event. DOM
/// entry construction stays in Interaction; the browser receives only values.
#[derive(Clone, Debug)]
pub struct FormSubmissionParameters {
    pub scheduling: Option<FormSubmissionScheduling>,
    pub form: u64,
    pub submitter: Option<u64>,
    pub action: String,
    pub base_href: Option<String>,
    /// Load and activation at submission time, before the target task runs.
    pub replace_history_if_self: bool,
    pub target: String,
    pub method: interaction_default::core::html::forms::html_form_element::SubmitMethod,
    pub enctype: String,
}

#[derive(Clone, Debug)]
pub struct PreparedFormSubmission {
    pub token: crate::input_type::FormSubmissionToken,
    pub parameters: FormSubmissionParameters,
}

#[derive(Clone)]
pub enum InteractionEffect {
    /// WebFrameWidgetImpl::HandleGestureEvent (web_frame_widget_impl.cc:1317-1333).
    SetTapHighlight(Option<u64>),
    FadeTapHighlight,
    MouseClickActivation {
        target_node_id: u64,
    },
    SignalCloseWatchers,
    /// LayoutShiftTracker::NotifyInput released the pointerdown buffering
    /// (layout_shift_tracker.cc:752-758): the frame reports the layout shift
    /// score deltas its geometry half buffered while the pointer was down
    /// (ReportShift).
    ReportBufferedLayoutShift,
    NotifyHistoryUserActivation(interaction_input::base::time::time::TimeTicks),
    ConsumeHistoryUserActivation,
    CaptureMouseEventsToWidget(bool),
    SubmitForm {
        parameters: FormSubmissionParameters,
        entries: Rc<interaction_event_dispatch::core::fileapi::form_data::FormData>,
    },
    FormSubmissionError(crate::input_type::FormDataAdmission),
    /// FrameSelection's selectionchange task (Document::
    /// EnqueueSelectionchangeEvent / Element::ScheduleSelectionchangeEvent,
    /// frame_selection.cc): the frame's Document queues the event for
    /// `target`.
    ScheduleSelectionchange {
        target: u64,
    },
    /// Element::Focus → ChromeClient::ShowVirtualKeyboardOnElementFocus.
    ShowVirtualKeyboardOnElementFocus,
    /// ChromeClient::FocusedElementChanged (focus_controller.cc via
    /// Document::SetFocusedElement → ChromeClientImpl →
    /// WebLocalFrameClient::FocusedElementChanged).
    FocusedElementChanged {
        old: Option<u64>,
        new: Option<u64>,
        focus_type: interaction_focus::public::mojom::input::focus_type::FocusType,
    },
}

#[derive(Clone)]
pub enum InteractionOutput {
    DocumentMutation(DOMMutation),
    StateMutation(InteractionStateMutation),
    Effect(InteractionEffect),
}

/// Invocation is synchronous: DOM effects must finish before listener reentry.
pub type InteractionOutputEmitter = Rc<dyn Fn(InteractionOutput)>;

/// A retained owner, never a copied tree or a node address held across
/// callbacks; the live-node helpers belong to the DefaultActionsUnit.
pub use interaction_default::default_actions_unit::{
    Attribute, HasAttribute, InteractionDOMMutationEmitter, InteractionDocument, IsElement,
    ReadNode,
};

