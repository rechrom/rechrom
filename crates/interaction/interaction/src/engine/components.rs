//! One immutable set of interaction engines per Page. Frames and nested
//! listener scopes retain the same instances. A component must release its
//! per-document resources on Detach and must not keep a strong frame handle.
use crate::frame::Interaction;
use crate::mutation::{FrameAttachment, InteractionDocument, InteractionFrameId};
use crate::output::{InteractionError, InteractionResult};
use std::rc::Rc;

mod actions;
mod dispatch;
mod editing;
mod focus;
mod hit_testing;
mod scrolling;

pub use interaction_gesture_detection::GestureDetectionEngine;
pub use interaction_input::platform::widget::input::gesture_detection::{
    GestureTouchInput, IGestureDetectionEngine,
};
pub use interaction_event_handling::{
    EventHandlingEngine, GestureInputEngine, IGestureInputEngine, GestureInput,
    autoscroll, AutoscrollEngine, IAutoscrollEngine,
    DragAndDropToolType, DragHandlingResult, DragSourceEngine, DragSourceEnd, DragSourceFrame,
    DragSourceInput, IDragSourceEngine,
    DragTargetEngine, DragTargetTurn, DragTargetInput, DragTargetPhase, IDragTargetEngine, IDragTargetFrame,
    HoverEngine, HoverInput, HoverRegistration, HoverRegistry, IHoverEngine, IHoverTimerFrame,
    IHoverView,
    FocusedPluginKeyboardState, IKeyboardInputClient, IKeyboardInputEngine, InputFrame,
    KeyboardInputEngine, WidgetKeyboardState,
    ElementRemoval, INodeRemovalListener, NodeRemoval, NodeRemovalRegistration, NodeRemovalRegistry,
    IMouseInputEngine, MouseInput, MouseInputEngine,
    PointerInput, IPointerInputEngine, PointerInputEngine, PointerPacket,
    IWheelInputEngine, WheelInput, WheelInputEngine,
    FrameScrollControls, IFrameScrollbars, IScrollControlsClient, IScrollControlsEngine,
    ScrollControlsEngine,
    Cursor, CursorEngine, CursorInput, CursorRefresh, CursorSelection, CursorType,
    CursorUpdateRegistration, CursorUpdateRegistry, ICursorEngine,
};
pub use interaction_editing::{
    CharacterInputContext, CharacterInputEngine, ICharacterInputEngine,
    EditorKeyboardContext, EditorKeyboardEngine, IEditorKeyboardEngine,
    IKeyBindingEngine, KeyBindingEngine,
    ITextEntryEngine, TextEntryContext, TextEntryEngine,
    ITextNewlineEngine, TextNewlineContext, TextNewlineEngine,
    ITextPasteEngine, TextPasteContext, TextPasteData, TextPasteEngine,
    CompositionMarkerContext, CompositionMarkerEffect, CompositionMarkerEngine,
    CompositionMarkerUpdate, ICompositionMarkerEngine,
    ITextInputInfoEngine, TextInputInfoContext, TextInputInfoEngine,
    CaretAppearance, CaretContext, CaretEngine, DragCaretEngine, FrameCaretChange,
    FrameCaretEngine, FrameCaretInput, ICaretEngine, ICaretFrame, IDragCaretEngine,
    IFrameCaretEngine, ISelectionPaintEngine, SelectionPaintChange, SelectionPaintEngine,
    DOMSelectionEngine, DOMSelectionQuery, IDOMSelectionEngine, ITextControlSelectionEngine,
    TextControlSelectionContext, TextControlSelectionEngine,
    FrameSelectionValue, ISelectionFocusEngine, SelectionFocusEffects, SelectionFocusEngine,
    SelectionFocusFrame, SelectionFocusKind, SelectionFocusTarget,
    ISelectionHandleEngine, SelectionEdit, SelectionHandleEngine, SelectionHandleUpdate,
    ILineNavigationEngine, LineNavigationEngine, PositionWithAffinity,
    IWordNavigationEngine, WordNavigation, WordNavigationEngine,
    ISentenceNavigationEngine, SentenceNavigation, SentenceNavigationEngine,
    IEditingBoundaryQuery, ILineNavigationQuery, ISelectionMovementQuery, ISentenceNavigationQuery, ITextNavigationQuery, IWordNavigationQuery,
    ISelectionModifierEngine, SelectionModifierEngine,
    SelectionMove, SelectionMovement, SelectionModifyAlteration, SelectionModifyDirection,
    SelectionModifyVerticalDirection, TextGranularity,
    ISelectionMutationEngine, SelectionEndpoints, SelectionMutation, SelectionMutationEngine,
    FrameMouseSelection, IPointerSelectionEngine, MouseEventWithSelectionHit, PointerHitResult,
    PointerSelectionEngine, SelectionContextMenuEvent, SelectionControllerState, WebInputEventResult,
    FrameFlatSelection, IPointerSelectionCommitEngine, PointerSelectionCommit,
    PointerSelectionCommitEngine, SetSelectionOptions,
    EventTargetRef, FrameSelectionPosition, IPointerSelectionRangeEngine,
    PointerSelectionExpansion, PointerSelectionExtension, PointerSelectionRangeEngine,
    ISelectionGeometryEngine, PageFrameSelection, SelectionContainment, SelectionContainmentResult,
    CaretBoundsQuery, NonLocatedCaret, NonLocatedSelection, NonLocatedSelectionFlags,
    SelectionGeometryEngine, SelectionPositionContext,
    SelectionHit,
};
pub use crate::event_handling_unit::keyboard_event_manager::KeyboardEditContext;
pub use interaction_default::{
    popup::{ICloseWatcherEngine, ICloseWatcherEvents, CloseWatcherEngine, CloseWatcherInput,
        DialogEngine, IDialogEngine, IDialogHost, DialogInput, DialogEvent,
        DetailsOpenChange, DetailsToggleEngine, IDetailsToggleEngine,
        IPopoverInvokerEngine, PopoverInvokerEngine, PopoverTarget,
        PopoverEngine, IPopoverEngine, IPopoverHost, PopoverInput, PopoverEvent,
        InterestEngine, IInterestEngine, IInterestHost, InterestInput, InterestAction, InterestChange,
        MenuTriangleEngine, IMenuTriangleEngine, IMenuTriangleHost, MenuTriangleInput, MenuTriangleEvent,
        IPopupEngine, IPopupFrame, IPopupServices, PopupContext, PopupEngine, PopupInput, PopoverTriggerAction},
    select::{
        ControlKeyEvent, ISelectControlEngine, ISelectControlFrame, SelectControlEngine,
        SelectControlEvent, SelectControlInput, SelectControlState,
        IMenuListSelectionEngine, IMenuListSelectionOwner, MenuListActiveOptionState,
        MenuListSelectionEngine, MenuListSelectionInput,
        IOptionSelectionEngine, IOptionSelectionOwner, OptionEvent, OptionScroll,
        OptionSelectionEngine, OptionSelectionInput,
        IListBoxAutoscroll, IListBoxSelectionEngine, IListBoxSelectionOwner, ListBoxKey, ListBoxSelectionEngine,
        ListBoxSelectionInput, ListBoxSelectionState, SelectMouseEvent, SkipDirection,
        ISelectPickerHost, ISelectPopupEngine, ISelectPopupHost, ISelectPopupOwner, SelectPopupEngine,
        SelectPopupEvent, SelectPopupInput,
    },
    activation::{
        ActivationEngine, ActivationInput, ActivationInputType, ActivationTarget,
        ClickHandlingState, IActivationEngine, IActivationFrame,
        CheckableActivationEngine, CheckableInput, CheckableKind, ICheckableActivationEngine, ICheckableFrame,
        ActivationKey, IKeyboardActivationEngine, IKeyboardActivationFrame, IRadioNavigationEngine,
        IRadioNavigationFrame, KeyboardActivationEngine, KeyboardActivationEvent, KeyboardActivationInput,
        KeyboardActivationResult, KeyboardActivationTarget, RadioArrow, RadioNavigationEngine, RadioNavigationInput,
        ILabelActivationEngine, ILabelActivationFrame, LabelActivationEngine, LabelActivationInput,
        LabelActivationState,
        ISummaryActivationEngine, ISummaryActivationFrame, SummaryAction, SummaryActivationEngine,
        SummaryActivationEvent, SummaryActivationInput, SummaryTarget,
    },
    FormData, FormDataEngine, FormDataError, FormDataInput, IFormDataEngine, IFormDataFrame,
    FormHistoryEngine, FormStateTaskRunner, IFormHistoryController, IFormHistoryEngine, IFormHistoryFrame,
    AnchorEngine, AnchorInput, IAnchorActions, IAnchorEngine,
    picker, ColorPickerEngine, FilePickerEngine, IColorPickerEngine, IColorPickerInput, IFilePickerEngine,
    IFilePickerInput, IFileSelection, IPickerActivation, IPickerEngine, PickerEngine, PickerReply, PickerTarget,
    IRangeInputEngine, RangeInput, RangeInputEngine, RangeKeyResult,
    IKeyboardDefaultEngine, IKeyboardDefaultFrame, KeyboardDefaultEngine, KeyboardDefaultInput,
    KeyboardScroll,
    ISpinButtonEngine, ISpinButtonFrame, ISpinButtonOwner, SpinButtonEngine, SpinButtonEvent,
    SpinButtonInput, SpinButtonMouse, SpinButtonState, SpinButtonTimer,
    ITemporalInputEngine, ITemporalInputFrame, ITemporalInputSession, TemporalFocus, TemporalInput,
    TemporalInputEngine, TemporalInputLocaleData, TemporalKey, TemporalNumberParser, TemporalTextSettings,
    FormResetEngine, FormResetInput, FormResetState, IFormResetEngine, IFormResetFrame,
    DefaultActionEngine, FormSubmissionEngine, FormValidationEngine,
    IFormSubmissionEngine, IFormValidationEngine, IValidationMessageEngine, ValidationMessageEngine,
    form_submission::{
        FormSubmissionInput, FormSubmissionParameters, FormSubmissionState, FormSubmissionTrigger,
        IFormSubmissionFrame, ImplicitControl, RequestSubmitError, ScheduledSubmission,
    },
    form_validation::{ControlValidation, ControlValidationInput, FormValidationInput, IFormValidationFrame, ValidationRequired, ValidationTarget},
};
pub use interaction_default::default_actions_unit::FrameDefaultActions;
pub use actions::{
    IDefaultActionEngine, NodeActionContext, PendingFormEntryList, ValidationInput,
};
pub use crate::event_dispatch_unit::IEventDispatchEngine;
pub use dispatch::{
    HandlerRegistration,
    AutoscrollBinding, CursorUpdateRequest, IEventHandlingEngine, WheelEventHandlingEngine,
};
pub use crate::core::input::event_handler_managers::{IPointerSelection, PointerSelectionBinding};
pub use crate::core::input::input_focus::IInputFocus;
pub use editing::{
    ControlSelectionContext, ControlSelectionSource, PointerSelectionContext, EditingEngine,
    IEditingEngine, ISelectionEngine, ISelectionFocus, LayoutSelectionVisitor, SelectionEngine,
    IInputMethodEngine, ImeInputResult, InputMethodContext, InputMethodEngine, InputMethodEvent,
    DeleteDirection, ITextInsertionEngine, ITypingDeletionEngine, ITypingEngine, ImeTypingSelection,
    InsertedText, TextInsertionContext, TextInsertionEngine, TextInsertionResult, TypingBreak,
    TypingContext, TypingDeletionContext, TypingDeletionEngine, TypingDeletionResult, TypingEngine,
    TypingText,
    IParagraphBreakEngine, ParagraphBreak, ParagraphBreakEngine, ParagraphBreakPosition,
    ParagraphBreakResult, ParagraphExit,
    IWhitespaceRebalanceEngine, WhitespaceEdit, WhitespaceRebalanceEngine, WhitespaceRebalanceMode,
    WhitespaceRebalanceResult,
    IMarkupExportEngine, MarkupExportEngine, MarkupNodeContext, MarkupRangeContext,
    MarkupRangeResult, MarkupRangeSource,
    IMarkupImportEngine, MarkupImportContext, MarkupImportEngine, MarkupImportResult, MarkupSource,
    IParagraphMoveEngine, MovedParagraph, ParagraphCloneContext, ParagraphMoveContext,
    ParagraphMoveEngine, ParagraphMoveResult, ParagraphTransferContext,
    ApplyStyleContext, ApplyStyleEngine, CaretStyleContext, CaretStyleResult, IApplyStyleEngine,
    StyleApplication, StyleApplicationResult,
    ISelectionDeletionEngine, SelectionDeletionContext, SelectionDeletionEngine,
    SelectionDeletionOptions, SelectionDeletionResult,
    FragmentInsertionContext, FragmentInsertionEngine, FragmentPreparationContext,
    INbspNormalizationEngine, ISmartReplaceEngine, NbspNormalizationEngine, SmartReplaceEngine,
    ReplacementRange, StructuralCommand,
    FragmentPreparationEngine, IFragmentInsertionEngine, IFragmentPreparationEngine,
    ISelectionReplacementEngine, ReplacementFragment, ReplacementText, SelectionReplacementEngine,
    ReplacementResult, ReplacementAborted,
    ControlInsertionContext, ControlInsertionEngine, ControlKind, IControlInsertionEngine,
    IDragEditEngine, DragEditContext, DragEditEngine, DragFragment, DropContent, DropInsertion,
    ITextInputEngine, TextInputContext, TextInputEngine, TextInputError,
    IFormatCommandEngine, FormatCommandContext, FormatCommandEngine,
    IMoveCommandEngine, MoveCommandContext, MoveCommandEngine,
    ISelectionCommandEngine,
    DeleteCommandContext, DeleteCommandEngine, IDeleteCommandEngine,
    IHistoryCommandEngine, HistoryCommandContext, HistoryCommandEngine,
    BlockElementFormatter, BlockFormattingContext, BlockFormattingEngine, BlockFormattingResult,
    IBlockFormattingEngine,
    HistoryDirection, HistoryReplayContext, HistoryReplayEngine, IHistoryReplayEngine,
    ITypingCommandEngine, TypingCommandContext, TypingCommandEngine, SelectionCommandContext, SelectionCommandEngine,
    IFragmentCommandEngine, FragmentCommandContext, FragmentCommandEngine,
    IListCommandEngine, ListCommandContext, ListCommandEngine,
    IStyleCommandEngine, StyleCommandContext, StyleCommandEngine,
    ClipboardCommand, ClipboardCommandContext, ClipboardCommandEngine, IClipboardCommandEngine,
    EditingCommandType, EditingTriState, EditorCommandContext, EditorCommandEngine,
    EditorCommandError, EditorCommandSource, IEditorCommandEngine,
    SelectionChange, SelectionChangeContext, SelectionFocusContext, SelectionGeometry,
};
pub use focus::{FocusContext, FocusEngine, IFocusEngine};
pub use interaction_hit_testing::{
    FragmentEntry, FragmentHitTest, FragmentHitTestEngine, HitTestEngines, HitTestTraversal,
    HitTestTraversalEngine, IFragmentHitTestEngine, IHitTestTraversalEngine,
    ITouchAdjustmentEngine, TouchAdjustmentEngine, TouchAdjustmentQuery,
};
pub use hit_testing::{HitTestingEngine, IHitTestingEngine};
pub use interaction_default::public::mojom::input::focus_type::FocusType;
pub use interaction_event_dispatch::dispatch::{EventDispatch, EventDispatchEngine, EventDispatchMode};
pub use interaction_event_dispatch::core::dom::events::{
    event_dispatch_result::DispatchEventResult, event_dispatcher::EventDispatchHandlingStateRef,
};
pub use interaction_focus::core::dom::focus_params::FocusParams;
pub use scrolling::{
    FrameScrollInput, IFrameScrollInput, IScrollingEngine, ScrollFrame, ScrollAnimationCompletion,
    ScrollingEngine,
};

/// The live document during LocalFrame::DidAttachDocument. Only the frame's
/// identity should survive detach. The attachment lends the embedding services.
#[derive(Clone, Copy)]
pub struct AttachedFrame<'a> {
    pub id: InteractionFrameId,
    pub frame: &'a Interaction<'static>,
    pub document: &'a InteractionDocument,
    pub services: &'a FrameAttachment,
    pub markup_host: Option<&'a Rc<dyn crate::embedder::editing::EditingMarkupHost>>,
}

/// Borrowed for one synchronous notification. The dispatcher retains the
/// listener scope, including any prepared geometry for this turn.
pub struct DispatchContext<'call, 'listener, 'frame>(
    pub(crate) &'call crate::event_dispatcher::EventDispatcher<'listener, 'frame>,
);

impl DispatchContext<'_, '_, '_> {
    pub fn Document(&self) -> &InteractionDocument {
        &self.0.document
    }
}

/// The DOM already holds a mutable borrow during these synchronous callbacks.
/// Read the supplied document directly. Do not run script or reborrow its owner.
pub struct ObservedDocument<'a> {
    pub document: &'a dom::Document,
    pub(crate) units: &'a crate::frame::FrameUnits,
    pub(crate) targets: &'a crate::event_dispatcher::DomEventTargets,
}

/// Commands borrow the original packet and the scoped listener turn.
pub type InputResult = Result<InteractionResult, InteractionError>;

/// Supply live implementations. Omit a capability by leaving its slot empty.
/// Default constructs the complete browser graph. A reduced build should
/// instantiate only its chosen engines.
pub struct InteractionComponents {
    /// Widget touch recognition runs before dispatch and is independent of
    /// the frame's gesture handler. The first widget binding takes ownership.
    pub gesture_detection: Option<Box<dyn IGestureDetectionEngine>>,
    pub handling: Option<Box<dyn IEventHandlingEngine>>,
    pub hit_testing: Option<Box<dyn IHitTestingEngine>>,
    pub scrolling: Option<Box<dyn IScrollingEngine>>,
    pub focus: Option<Box<dyn IFocusEngine>>,
    pub selection: Option<Box<dyn ISelectionEngine>>,
    pub editing: Option<Box<dyn IEditingEngine>>,
    /// The same service is registered with each Document's event engine.
    pub default_actions: Option<Rc<dyn IDefaultActionEngine>>,
}

impl Default for InteractionComponents {
    fn default() -> Self {
        Self {
            gesture_detection: Some(Box::new(GestureDetectionEngine::default())),
            handling: Some(Box::new(EventHandlingEngine::default())),
            hit_testing: Some(Box::new(HitTestingEngine::default())),
            scrolling: Some(Box::new(ScrollingEngine::default())),
            focus: Some(Box::new(FocusEngine::default())),
            selection: Some(Box::new(SelectionEngine::default())),
            editing: Some(Box::new(EditingEngine::default())),
            default_actions: Some(Rc::new(DefaultActionEngine::default())),
        }
    }
}

impl InteractionComponents {
    pub(crate) fn RegisterDefaultActions(&self, registry: &mut crate::embedder::DocumentDefaultActions) {
        if let Some(actions) = &self.default_actions {
            registry.RegisterInteractionActions(actions.clone());
        }
    }

    pub(crate) fn ApplyValidation(&self, input: ValidationInput<'_>) {
        if let Some(actions) = &self.default_actions {
            actions.ApplyValidation(input);
        }
    }

    pub(crate) fn Detach(&self, id: InteractionFrameId) {
        if let Some(engine) = &self.editing {
            engine.Detach(id);
        }
        if let Some(engine) = &self.selection {
            engine.Detach(id);
        }
        if let Some(engine) = &self.scrolling {
            engine.Detach(id);
        }
        if let Some(engine) = &self.default_actions {
            engine.Detach(id);
        }
        if let Some(engine) = &self.hit_testing {
            engine.Detach(id);
        }
    }
}
