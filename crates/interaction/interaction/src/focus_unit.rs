//! ◆ FocusUnit (`crates/interaction/README.md`, "Units"), steps C4a/C4b/D2:
//! the Page's one FocusController (Blink keeps it on Page, not on a frame)
//! and each frame's Document focus owners. The root frame's focus navigation
//! creates the controller; every frame and the Page reach it here instead of
//! through a Page-side slot.
//!
//! The Chromium classes live in `interaction_focus`: Document's focus
//! transaction (`DocumentFocus`), the frame's retained focus navigation
//! (`PageFocusNavigation`), focusgroups and Element focusability. Per frame,
//! [`FrameFocus`] keeps the current Document's owners, constructed once per
//! Document by `Interaction::BindFocusNavigation`. A call lends them the
//! turn's focus event dispatcher; neither keeps one.
//!
//! The rest of this file is the unit's side of the edges `interaction_focus`
//! may not cross itself, because their owners sit above it: the Editor,
//! FrameSelection and control-state leaves of the Document transaction
//! ([`FrameFocusClient`], ◇ `DocumentFocusClient`), FrameSelection's
//! SetFocusedNodeIfNeeded ([`SelectionFocusActions`]), cross-Document focus
//! event delivery ([`FocusDocumentEventTarget`]) and the keyboard turn of
//! FocusgroupController (the turn's ◇ `FocusEventDispatch`).

use std::{cell::RefCell, rc::Rc};

use interaction_editing::core::editing::{
    frame_selection::{RevealExtentOption, SelectionAlignment},
    set_selection_options::SetSelectionOptions,
};
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_focus::{
    core::{
        dom::{
            document_focus::{DocumentFocus, DocumentFocusClient},
            element::SelectionBehaviorOnFocus,
            element_focusability::ElementFocusLayout,
            focus_params::FocusParams,
        },
        frame::local_frame_focus::LocalFrameFocus,
        page::{
            focus_controller::{FocusController, FocusDispatchScope, FocusEventDispatch},
            focus_navigation_owner::{
                PageFocusNavigation, PageFocusNavigationActions,
            },
        },
    },
    public::mojom::input::focus_type::FocusType,
};
use layout::values::DOMSelection;

use crate::event_dispatch_unit::dispatcher::EventDispatcher;
use crate::editing_unit::frame_selection::PageFrameSelection;
use crate::editing_unit::editing_owners::{self, PageEditingOwners};
use crate::ownership::InteractionDocument;

#[derive(Default)]
pub struct FocusUnit {
    controller: RefCell<Option<Rc<FocusController>>>,
}

impl FocusUnit {
    /// Page::Page constructs the FocusController; here the root document's
    /// focus navigation hands over the one it built.
    pub fn SetController(&self, controller: Option<Rc<FocusController>>) {
        *self.controller.borrow_mut() = controller;
    }

    pub fn Controller(&self) -> Option<Rc<FocusController>> {
        self.controller.borrow().clone()
    }
}

/// The Page's attached frame Interactions, as `InteractionEngine` keeps
/// them (Page::MainFrame and its FrameTree, page.h): a frame reaches another
/// frame's Document through them (FocusController dispatching focus or blur
/// into another frame's Document).
pub(crate) type PageFrames =
    std::rc::Weak<RefCell<Vec<(crate::InteractionFrameId, crate::page_interaction::Interaction<'static>)>>>;

/// The Page's Document with this dom::Node identity, as a focus event
/// destination: the attached frame whose current Document it is.
pub(crate) fn PageDocumentEvents(
    frames: &PageFrames,
    identity: u128,
) -> Option<Rc<FocusDocumentEventTarget>> {
    let frames = frames.upgrade()?;
    let frames: Vec<_> = frames
        .borrow()
        .iter()
        .map(|(_, interaction)| interaction.clone())
        .collect();
    frames.into_iter().find_map(|interaction| {
        let target = interaction.FocusDocumentEventTarget()?;
        let matches = target
            .document
            .try_borrow()
            .is_ok_and(|owner| owner.GetDocument().RootHandle().Identity() == identity);
        matches.then_some(target)
    })
}

/// A narrow retained destination for a call-scoped focus event: the
/// Page's Document a FocusController dispatches focus or blur into
/// (focus_controller.cc FocusDocumentView / DispatchFocusEvent). The listener
/// invoker is lent by the current script call, while the original
/// destination owns event paths, default actions and its Document identity.
pub struct FocusDocumentEventTarget {
    pub(crate) engine: crate::frame::Interaction<'static>,
    pub(crate) document: InteractionDocument,
}

impl FocusDocumentEventTarget {
    /// Borrow-free dispatcher over this original Document. Native selection
    /// focus creates it for the current synchronous call, never retaining an
    /// event-time Layout loan or a previous listener invocation.
    pub fn FocusEvents(&self) -> Rc<dyn FocusEventDispatch> {
        Rc::new(self.engine.Dispatcher(&self.document, None))
    }
    /// The destination Document creates and dispatches the Blink FocusEvent
    /// (its own targets resolve `target` and `related_target`), with the
    /// current script call's listener invoker when one is lent.
    pub(crate) fn DispatchElementFocusEvent(
        &self,
        target: u64,
        event_type: &'static str,
        related_target: Option<u64>,
        focus_type: FocusType,
        listeners: Option<crate::event::EventListenerDispatcher<'_>>,
    ) {
        let engine = self.engine.WithOptionalScopedListeners(listeners);
        let _emit_state = engine.ExitGuard();
        engine
            .Dispatcher(&self.document, None)
            .DispatchElementFocusEvent(target, event_type, related_target, focus_type);
    }
    pub(crate) fn DispatchWindowFocusEvent(
        &self,
        event_type: &'static str,
        listeners: Option<crate::event::EventListenerDispatcher<'_>>,
    ) {
        let engine = self.engine.WithOptionalScopedListeners(listeners);
        let _emit_state = engine.ExitGuard();
        engine
            .Dispatcher(&self.document, None)
            .DispatchWindowFocusEvent(event_type);
    }
}

/// The frame's part of the FocusUnit, for its current Document: the
/// Document's focus transaction owner and its focus navigation.
#[derive(Default)]
pub(crate) struct FrameFocus {
    /// The Document's one focus owner (document.cc:5896-6157). The frame's
    /// `FrameEventDispatcher`, focus navigation and mouse focus share it.
    pub(crate) document_focus: RefCell<Option<Rc<DocumentFocus>>>,
    /// The Document's retained FocusController / ScopedFocusNavigation
    /// assembly (focus_controller.cc:2043-2274).
    pub(crate) focus_navigation: RefCell<Option<Rc<PageFocusNavigation>>>,
    /// The Page's attached frames (`InteractionEngine::AttachFrame`).
    page_frames: RefCell<PageFrames>,
    /// FrameSelection's focus owner (the FrameSelection keeps it weakly).
    selection_focus: RefCell<Option<Rc<SelectionFocusActions>>>,
}

impl FrameFocus {
    /// The current Document's focus owner.
    pub(crate) fn DocumentFocus(&self) -> Option<Rc<DocumentFocus>> {
        self.document_focus.borrow().clone()
    }

    /// The current Document's focus navigation.
    pub(crate) fn Navigation(&self) -> Option<Rc<PageFocusNavigation>> {
        self.focus_navigation.borrow().clone()
    }

    /// `InteractionEngine::AttachFrame`: the Page's frames this frame's
    /// focus owners reach (LocalFrame::GetPage()->MainFrame()).
    pub(crate) fn BindPageFrames(&self, frames: PageFrames) {
        *self.page_frames.borrow_mut() = frames;
    }

    /// The Page's attached frames, once the frame is attached.
    pub(crate) fn PageFrames(&self) -> PageFrames {
        self.page_frames.borrow().clone()
    }

    /// The Page's Document with this identity, as a focus event destination,
    /// once the frame's Document focus owners are bound.
    pub(crate) fn DocumentEvents(&self, document: u128) -> Option<Rc<FocusDocumentEventTarget>> {
        self.focus_navigation.borrow().as_ref()?;
        let frames = self.page_frames.borrow().clone();
        PageDocumentEvents(&frames, document)
    }

    /// A new Document was bound: the previous Document's owners go.
    pub(crate) fn DidBindDocument(&self) {
        *self.document_focus.borrow_mut() = None;
        *self.focus_navigation.borrow_mut() = None;
        *self.selection_focus.borrow_mut() = None;
    }

    /// `BindFocusNavigation`: the new Document's owners, built once.
    pub(crate) fn Bind(
        &self,
        document_focus: Rc<DocumentFocus>,
        navigation: Rc<PageFocusNavigation>,
        selection_focus: Rc<SelectionFocusActions>,
    ) {
        *self.selection_focus.borrow_mut() = Some(selection_focus);
        *self.focus_navigation.borrow_mut() = Some(navigation);
        *self.document_focus.borrow_mut() = Some(document_focus);
    }
}

/// ◇ DocumentFocusClient for one Document: the Editor, FrameSelection and
/// control-state leaves of its focus transaction, owned by the EditingUnit
/// and DefaultActionsUnit.
pub(crate) struct FrameFocusClient {
    document: InteractionDocument,
    editor: Rc<PageEditingOwners>,
    default_action_state: Rc<crate::input_type::DefaultActionState>,
    selection: Rc<PageFrameSelection>,
    layout: Rc<dyn ElementFocusLayout>,
    lifecycle: Rc<LocalFrameFocus>,
}

impl FrameFocusClient {
    pub(crate) fn new(
        document: InteractionDocument,
        editor: Rc<PageEditingOwners>,
        default_action_state: Rc<crate::input_type::DefaultActionState>,
        selection: Rc<PageFrameSelection>,
        layout: Rc<dyn ElementFocusLayout>,
        lifecycle: Rc<LocalFrameFocus>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            editor,
            default_action_state,
            selection,
            layout,
            lifecycle,
        })
    }
}

impl DocumentFocusClient for FrameFocusClient {
    fn ResetSelectTypeAheadForBlur(&self, element: u64) {
        self.default_action_state.ResetSelectTypeAheadForBlur(element);
    }
    fn FinishComposition(&self, element: u64) {
        self.editor.FinishComposition(element);
    }
    fn UpdateSelectionOnFocus(&self, element: u64, params: &FocusParams) {
        if editing_owners::IsTextControl(&self.document, element) {
            // TextControlElement supplies a subclass override. Its retained
            // editing owner remains isolated from Element's generic editable-
            // root and ordinary-element scroll algorithm below.
            if params.selection_behavior == SelectionBehaviorOnFocus::kNone {
                return;
            }
            self.editor.Focus(&self.document, element);
            return;
        }
        interaction_default::core::dom::element::UpdateSelectionOnFocus(
            &ElementSelectionOnFocusView {
                client: self,
                element,
            },
            params.selection_behavior,
            &params.options,
        );
    }
    fn SelectionDidChangeFocus(&self) {
        self.selection.DidChangeFocus();
    }
    fn SetSelectionFrameIsFocused(&self, focused: bool) {
        self.selection.SetFrameIsFocused(focused);
    }
    fn SelectionPageActivationChanged(&self) {
        self.selection.PageActivationChanged();
    }
}

/// Element::UpdateSelectionOnFocus's FrameSelection and LayoutObject leaves
/// (element.cc:8696-8760) for one element.
struct ElementSelectionOnFocusView<'a> {
    client: &'a FrameFocusClient,
    element: u64,
}

impl interaction_default::core::dom::element::ElementSelectionOnFocus
    for ElementSelectionOnFocusView<'_>
{
    type Selection = Option<DOMSelection>;
    fn IsRootEditableElement(&self) -> bool {
        interaction_focus::core::dom::element::IsRootEditableElement(
            &self.client.document,
            self.element,
        )
    }
    fn HasFrame(&self) -> bool {
        self.client.lifecycle.HasFrame()
    }
    fn VisibleSelectionRootEditableElementIsThis(&self) -> bool {
        self.client.selection.VisibleSelectionRootEditableElement() == Some(self.element)
    }
    fn SelectionAtFirstPositionInOrBeforeNode(&self) -> Self::Selection {
        self.client
            .selection
            .SelectionAtFirstPositionInOrBeforeNode(self.element)
    }
    fn RemoveVisibleSelectionInDOMSelectionEnabled(&self) -> bool {
        self.client
            .selection
            .RemoveVisibleSelectionInDOMSelectionEnabled()
    }
    fn CreateVisibleSelection(&self, selection: Self::Selection) -> Self::Selection {
        self.client.selection.CreateVisibleSelection(selection)
    }
    fn SetSelection(&self, selection: Self::Selection, options: SetSelectionOptions) {
        self.client.selection.SetSelection(selection, options)
    }
    fn RevealSelection(&self) {
        self.client.selection.RevealSelection(
            SelectionAlignment::CenterIfNeeded,
            RevealExtentOption::kDoNotRevealExtent,
        )
    }
    fn HasLayoutObject(&self) -> bool {
        self.client.layout.HasLayoutObject(self.element)
    }
    fn IsLayoutEmbeddedContent(&self) -> bool {
        self.client.lifecycle.IsLayoutEmbeddedContent(self.element)
    }
    fn ScrollBoundingBoxForFocusIntoView(&self) {
        self.client
            .lifecycle
            .ScrollBoundingBoxForFocusIntoView(self.element)
    }
}

/// FrameSelection::SetFocusedNodeIfNeeded (frame_selection.cc:1283-1313)
/// over the frame's focus navigation actions: the selection's focus
/// transaction owner, bound once per Document to its FrameSelection.
pub struct SelectionFocusActions {
    actions: Rc<PageFocusNavigationActions>,
    selection: Rc<PageFrameSelection>,
    /// The frame's units, for the Page's frames (the Document's focus event
    /// owner).
    units: std::rc::Weak<crate::frame::FrameUnits>,
}

impl SelectionFocusActions {
    pub(crate) fn new(
        actions: Rc<PageFocusNavigationActions>,
        selection: Rc<PageFrameSelection>,
        units: std::rc::Weak<crate::frame::FrameUnits>,
    ) -> Rc<Self> {
        let owner = Rc::new(Self {
            actions,
            selection,
            units,
        });
        owner.selection.BindFocusActions(&owner);
        owner
    }

    /// Query the native visible selection and flat parent at each source call;
    /// release all owner borrows before the synchronous focus transaction.
    pub(crate) fn SetFocusedNodeForSelection(&self) {
        interaction_editing::core::editing::selection_focus::SetFocusedNodeIfNeeded(self);
    }

    fn SelectionFocusEvents(&self) -> Rc<dyn FocusEventDispatch> {
        let identity = self
            .actions
            .DOMOwner()
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        let frames = self
            .units
            .upgrade()
            .map(|units| units.focus.page_frames.borrow().clone())
            .unwrap_or_default();
        PageDocumentEvents(&frames, identity)
            .expect("native selection focus has its live Document event owner")
            .FocusEvents()
    }
}

impl interaction_editing::core::editing::selection_focus::FocusedNodeSelectionSource
    for SelectionFocusActions
{
    fn DocumentOwner(&self) -> &InteractionDocument {
        self.actions.DOMOwner()
    }
    fn VisibleSelectionIsNone(&self) -> bool {
        self.selection
            .CreateVisibleSelection(self.selection.Current())
            .is_none()
    }
    fn FrameIsFocused(&self) -> bool {
        self.selection.FrameIsFocused()
    }
    fn VisibleSelectionRootEditableElement(&self) -> Option<u64> {
        self.selection.VisibleSelectionRootEditableElement()
    }
    fn IsFocusable(&self, target: u64) -> bool {
        self.actions.IsFocusable(target)
    }
    fn IsFrameElement(&self, target: u64) -> bool {
        self.actions
            .Layout()
            .Facts(target)
            .is_some_and(|facts| facts.is_embedded_content)
    }
    fn SetFocusedElement(&self, target: u64) {
        let events = self.SelectionFocusEvents();
        let scope = FocusDispatchScope {
            focus_events: Some(events.as_ref()),
            ..Default::default()
        };
        let focus = self.actions.DocumentFocus();
        if let Some((controller, frame, element)) = focus.lifecycle.PageFocusTarget(target) {
            controller.SetFocusedElementWithScope(Some(element), Some(frame), &scope);
        } else {
            focus.SetFocusedElementWithScope(
                Some(target),
                &FocusParams {
                    selection_behavior: SelectionBehaviorOnFocus::kNone,
                    ..Default::default()
                },
                &scope,
            );
        }
    }
    fn ClearFocusedElement(&self) {
        let events = self.SelectionFocusEvents();
        let scope = FocusDispatchScope {
            focus_events: Some(events.as_ref()),
            ..Default::default()
        };
        self.actions.DocumentFocus().ClearFocusedElementWithScope(&scope);
    }
}

