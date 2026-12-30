//! Native FrameSelection's two-way binding to Document focus.
//! Built only by the selection engine for a Document with focus navigation.
use crate::engine::components::{ISelectionFocus, SelectionFocusContext};
use crate::focus_unit::PageDocumentEvents;
use interaction_editing::core::editing::{
    frame_selection::{RevealExtentOption, SelectionAlignment},
    frame_selection_view::{FrameHostRef, FrameSelectionView},
    local_frame_selection::{
        FrameSelectionEffect, FrameSelectionEffectEmitter, FrameSelectionHost,
    },
    set_selection_options::SetSelectionOptions,
};
use interaction_focus::core::{
    dom::{
        element::SelectionBehaviorOnFocus, element_focusability::ElementFocusLayout,
        focus_params::FocusParams,
    },
    page::{
        focus_controller::{FocusDispatchScope, FocusEventDispatch},
        focus_navigation_owner::PageFocusNavigationActions,
    },
};
use layout::values::DOMSelection;
use std::rc::Rc;

use crate::editing_unit::editing_owners::{self, PageEditingOwners};
use crate::editing_unit::frame_selection::PageFrameSelection;
use crate::frame_attachment::FrameAttachment;
use crate::frame_host::FrameHostBinding;
use crate::interaction_contract::{InteractionEffect, InteractionOutput};
use crate::ownership::InteractionDocument;

pub(crate) fn Bind(ctx: SelectionFocusContext<'_>) -> Rc<dyn ISelectionFocus> {
    let frame = ctx.attached.frame;
    let id = ctx.attached.id;
    let document = ctx.actions.DOMOwner();
    let local_frame = ctx.actions.Layout();
    let attachment = ctx.attached.services;
    // LocalFrame::View(), FrameCaret, DragCaret and the SelectionState
    // Paint reads, and the frame's scheduler.
    frame.units.editing.BindFrameOwners(
        FrameHostBinding {
            frame: id,
            host: attachment.host.clone(),
        },
        attachment.editing.clone(),
        attachment.scheduler.clone(),
    );
    // LocalFrame::Selection(): its Page / FrameCaret / scheduler leaves
    // and its LocalFrameView reads and resident hit test.
    let selection_host = FrameSelectionHost::new(
        id,
        attachment.host.clone(),
        attachment.chrome.clone(),
        attachment.scheduler.clone(),
        attachment.editing.clone(),
        ctx.attached
            .markup_host
            .expect("native selection needs the editing markup host")
            .clone(),
        frame.FrameSelectionEffects(attachment),
    );
    let frame_view = FrameSelectionView {
        host: FrameHostRef {
            frame: id,
            host: attachment.host.clone(),
        },
        view: crate::editing_unit::frame_selection_view::FrameViewSelection::new(
            FrameHostBinding {
                frame: id,
                host: attachment.host.clone(),
            },
            selection_host.clone(),
        ),
    };
    // FrameSelection::FocusedOrActiveStateChanged's leaves above editing
    // (FocusController, focus-state style, LayoutSelection, caps lock).
    let focus_effects = crate::editing_unit::frame_selection_focus::FrameSelectionFocus::new(
        document.clone(),
        frame.units.state.clone(),
        selection_host.clone(),
        Some(frame_view.host.clone()),
        local_frame.clone(),
        Rc::downgrade(&frame.units),
    );
    let selection = PageFrameSelection::new(
        document.clone(),
        frame.units.editing.selections.clone(),
        frame.units.Editor().clone(),
        selection_host,
        Some(frame_view),
        focus_effects,
    );
    frame.units.editing.BindFrameSelection(selection.clone());
    // FrameSelection::NotifyEventHandlerForSelectionChange's
    // frame_->GetEventHandler().GetSelectionController()
    // (frame_selection.cc:1180-1182).
    selection.BindSelectionController(
        frame
            .units
            .event_handling
            .source_input
            .SelectionController(),
    );

    SelectionFocusActions::new(
        frame.units.Editor().clone(),
        ctx.actions.clone(),
        selection,
        Rc::downgrade(&frame.units),
    )
}

impl crate::frame::Interaction<'_> {
    /// The FrameSelection outputs whose owners sit above core/editing:
    /// ChromeClient::SetCursor(PointerCursor()), the Window's selectionchange
    /// task (Document / TextControlElement::ScheduleSelectionchangeEvent,
    /// posted on the Window's user-interaction task runner, which the
    /// embedder's script side owns) and LocalFrameClient::
    /// DidChangeInitialScrollState.
    fn FrameSelectionEffects(&self, attachment: &FrameAttachment) -> FrameSelectionEffectEmitter {
        let units = Rc::downgrade(&self.units);
        let client = attachment.client.clone();
        Rc::new(move |effect: FrameSelectionEffect| match effect {
            FrameSelectionEffect::MarkInitialScrollWasScrolledByUser => {
                client.DidChangeInitialScrollState()
            }
            FrameSelectionEffect::ScheduleSelectionchange { target } => {
                if let Some(units) = units.upgrade() {
                    (units.emit)(InteractionOutput::Effect(
                        InteractionEffect::ScheduleSelectionchange { target },
                    ));
                }
            }
            FrameSelectionEffect::SetPointerCursor => {
                if let Some(units) = units.upgrade() {
                    units
                        .event_handling
                        .Page()
                        .hit_testing
                        .SetCursor(crate::cursor::Cursor::default());
                }
            }
            _ => {}
        })
    }
}

impl ISelectionFocus for SelectionFocusActions {
    fn DidAttachFocusedDocument(&self) {
        self.selection.DidAttachDocumentInFrame(true);
    }
    fn UpdateSelectionOnFocus(&self, element: u64, params: &FocusParams) {
        if editing_owners::IsTextControl(self.actions.DOMOwner(), element) {
            // TextControlElement supplies a subclass override. Its retained
            // editing owner remains isolated from Element's generic editable-
            // root and ordinary-element scroll algorithm below.
            if params.selection_behavior == SelectionBehaviorOnFocus::kNone {
                return;
            }
            // HTMLInputElement / HTMLTextAreaElement::UpdateSelectionOnFocus
            // (html_input_element.cc:358-387, html_text_area_element.cc:
            // 400-415): kReset selects a text field's whole value, otherwise
            // the cached range is restored through SetSelectionRange, whose
            // FrameSelection::SetSelection schedules selectionchange at the
            // control when the frame's selection moved.
            let old = self.selection.Current();
            self.editor.UpdateSelectionOnFocus(
                self.actions.DOMOwner(),
                element,
                params.selection_behavior == SelectionBehaviorOnFocus::kReset,
            );
            self.selection.DidPublishTextControlSelection(old);
            if !params.options.prevent_scroll {
                // HTMLInputElement::UpdateSelectionOnFocus (html_input_element.cc:
                // 371-381): a text field first scrolls its bounding box into
                // view (ScrollRectToVisible, the crbug.com/443061 workaround);
                // both it and HTMLTextAreaElement::UpdateSelectionOnFocus
                // (html_text_area_element.cc:411-414) then reveal the
                // selection.
                if !editing_owners::IsTextAreaElement(self.actions.DOMOwner(), element)
                    && self.actions.Layout().HasLayoutObject(element)
                {
                    self.actions
                        .Layout()
                        .ScrollBoundingBoxForFocusIntoView(element);
                }
                if self.actions.Layout().HasFrame() {
                    self.selection.RevealSelection(
                        SelectionAlignment::CenterIfNeeded,
                        RevealExtentOption::kDoNotRevealExtent,
                    );
                }
            }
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
    fn DidChangeFocus(&self) {
        self.selection.DidChangeFocus();
    }
    fn SetFrameIsFocused(&self, focused: bool) {
        self.selection.SetFrameIsFocused(focused);
    }
    fn PageActivationChanged(&self) {
        self.selection.PageActivationChanged();
    }
}

/// Element::UpdateSelectionOnFocus's FrameSelection and LayoutObject leaves
/// (element.cc:8696-8760) for one element.
struct ElementSelectionOnFocusView<'a> {
    client: &'a SelectionFocusActions,
    element: u64,
}

impl interaction_default::core::dom::element::ElementSelectionOnFocus
    for ElementSelectionOnFocusView<'_>
{
    type Selection = Option<DOMSelection>;
    fn IsRootEditableElement(&self) -> bool {
        interaction_focus::core::dom::element::IsRootEditableElement(
            self.client.actions.DOMOwner(),
            self.element,
        )
    }
    fn HasFrame(&self) -> bool {
        self.client.actions.Layout().HasFrame()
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
        self.client.actions.Layout().HasLayoutObject(self.element)
    }
    fn IsLayoutEmbeddedContent(&self) -> bool {
        self.client
            .actions
            .Layout()
            .IsLayoutEmbeddedContent(self.element)
    }
    fn ScrollBoundingBoxForFocusIntoView(&self) {
        self.client
            .actions
            .Layout()
            .ScrollBoundingBoxForFocusIntoView(self.element)
    }
}

/// FrameSelection::SetFocusedNodeIfNeeded (frame_selection.cc:1283-1313)
/// over the frame's focus navigation actions: the selection's focus
/// transaction owner, bound once per Document to its FrameSelection.
struct SelectionFocusActions {
    editor: Rc<PageEditingOwners>,
    actions: Rc<PageFocusNavigationActions>,
    selection: Rc<PageFrameSelection>,
    /// The frame's units, for the Page's frames (the Document's focus event
    /// owner).
    units: std::rc::Weak<crate::frame::FrameUnits>,
}

impl SelectionFocusActions {
    fn new(
        editor: Rc<PageEditingOwners>,
        actions: Rc<PageFocusNavigationActions>,
        selection: Rc<PageFrameSelection>,
        units: std::rc::Weak<crate::frame::FrameUnits>,
    ) -> Rc<Self> {
        let owner = Rc::new(Self {
            editor,
            actions,
            selection,
            units,
        });
        owner.selection.BindFocusActions(&owner);
        owner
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
            .map(|units| units.focus.PageFrames())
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
        self.actions
            .DocumentFocus()
            .ClearFocusedElementWithScope(&scope);
    }
}
