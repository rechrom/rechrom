//! ◆ FocusUnit (`crates/interaction/README.md`, "Units"), steps C4a/C4b/D2:
//! the Page's focus view of its frame tree with its one FocusController
//! (Blink keeps it on Page, not on a frame), the Page's
//! ValidationMessageClient, and each frame's Document focus owners.
//!
//! The Chromium classes live in `interaction_focus`: the Page and its Frames
//! (`FocusPage`, `FocusFrame`, over the embedder's FrameHost tree doors),
//! Document's focus transaction (`DocumentFocus`), the frame's retained
//! focus navigation (`PageFocusNavigation`), focusgroups and Element
//! focusability. Per frame, [`FrameFocus`] keeps the current Document's
//! owners, constructed once per Document by `Interaction::BindFrameFocus`
//! when the frame attaches that Document. A call lends them the turn's focus
//! event dispatcher; neither keeps one.
//!
//! The rest of this file is the unit's side of the edges `interaction_focus`
//! may not cross itself, because their owners sit above it: the Editor,
//! FrameSelection and control-state leaves of the Document transaction
//! ([`FrameFocusClient`], ◇ `DocumentFocusClient`), the frame's EventHandler,
//! AutoscrollController, ValidationMessageClient and ChromeClient
//! notifications ([`FrameFocusLeaves`], ◇ `LocalFrameFocusClient`),
//! FrameSelection's SetFocusedNodeIfNeeded ([`SelectionFocusActions`]),
//! cross-Document focus event delivery ([`FocusDocumentEventTarget`]) and
//! the keyboard turn of FocusgroupController (the turn's
//! ◇ `FocusEventDispatch`).

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use interaction_default::core::page::validation_message_client::ValidationMessageClient;
use interaction_editing::core::editing::{
    frame_selection::{RevealExtentOption, SelectionAlignment},
    frame_selection_view::{FrameHostRef, FrameSelectionView},
    local_frame_selection::{
        EditingMarkupSerializer, FrameSelectionEffect, FrameSelectionEffectEmitter,
        FrameSelectionHost,
    },
    set_selection_options::SetSelectionOptions,
};
use interaction_focus::{
    core::{
        dom::{
            document_focus::{DocumentFocus, DocumentFocusClient},
            element::SelectionBehaviorOnFocus,
            element_focusability::ElementFocusLayout,
            focus_params::FocusParams,
        },
        frame::local_frame_focus::{LocalFrameFocus, LocalFrameFocusClient},
        page::{
            focus_controller::{
                FocusController, FocusDispatchScope, FocusEventDispatch, FocusFrameRef,
                FocusPage,
            },
            focus_navigation_owner::{
                FocusNavigationFrameEffect, FocusNavigationPolicy, PageFocusNavigation,
                PageFocusNavigationActions, PageFocusNavigationSpecialOwners,
            },
        },
    },
    public::mojom::input::focus_type::FocusType,
};
use interaction_hit_testing::frame::FrameScheduler;
use layout::values::DOMSelection;

use crate::editing_unit::frame_selection::PageFrameSelection;
use crate::editing_unit::editing_owners::{self, PageEditingOwners};
use crate::frame_attachment::FrameAttachment;
use crate::frame_host::FrameHostBinding;
use crate::interaction_contract::{InteractionEffect, InteractionOutput};
use crate::ownership::InteractionDocument;
use crate::InteractionFrameId;

/// Settings::GetTabsToLinks / IsSpatialNavigationEnabled of this embedding
/// (the WebPreferences defaults the Page is created with).
const FOCUS_NAVIGATION_POLICY: FocusNavigationPolicy = FocusNavigationPolicy {
    tabs_to_links: true,
    spatial_navigation_enabled: false,
};

#[derive(Default)]
pub struct FocusUnit {
    /// The Page as focus code reads it: its frame tree, ChromeClient and
    /// FocusController (page.h focus_controller_), created when the Page's
    /// first frame attaches.
    page: RefCell<Option<Rc<FocusPage>>>,
    /// Page::GetValidationMessageClient (validation_message_client_impl.cc).
    validation: Rc<ValidationMessageClient>,
}

impl FocusUnit {
    /// Page::GetFocusController, once the Page has a frame.
    pub fn Controller(&self) -> Option<Rc<FocusController>> {
        Some(self.page.borrow().as_ref()?.Controller())
    }

    /// The Page's focus view of its frame tree, once the Page has a frame.
    pub fn Page(&self) -> Option<Rc<FocusPage>> {
        self.page.borrow().clone()
    }

    /// Page::GetValidationMessageClient.
    pub fn ValidationMessageClient(&self) -> &Rc<ValidationMessageClient> {
        &self.validation
    }

    /// LocalFrame::DidAttachDocument's focus half for `frame`
    /// (`InteractionEngine::Attach`): the frame joins its Page's focus view,
    /// its new Document's focus, FrameSelection and FrameCaret owners bind
    /// over the frame's doors, and its controls answer the Page's
    /// ValidationMessageClient. The Page's main frame becomes the focused
    /// frame when none is (WebViewImpl::DidAttachLocalMainFrame →
    /// FocusController::SetFocusedFrame). False while the frame's Document
    /// dispatch state is not bound yet.
    pub(crate) fn AttachFrame(
        &self,
        frame: InteractionFrameId,
        interaction: &crate::frame::Interaction<'static>,
        document: &InteractionDocument,
        attachment: &FrameAttachment,
        serializer: Rc<dyn EditingMarkupSerializer>,
    ) -> bool {
        let page = self
            .page
            .borrow_mut()
            .get_or_insert_with(|| {
                FocusPage::new(
                    attachment.host.clone(),
                    attachment.chrome.clone(),
                    attachment.scheduler.clone(),
                )
            })
            .clone();
        let Some(focus_frame) = page.Frame(frame) else {
            return false;
        };
        self.validation
            .AttachFrame(attachment.host.clone(), frame, interaction.FormControlState());
        if !interaction.BindFrameFocus(
            focus_frame.clone(),
            attachment,
            serializer,
            self.validation.clone(),
        ) {
            return false;
        }
        let controller = page.Controller();
        if frame == attachment.host.Root() && controller.FocusedFrameIncludingRemote().is_none() {
            // FocusController::SetFocusedFrame (focus_controller.cc:1784-1855)
            // dispatches Window focus synchronously if the widget was already
            // focused before its first navigation committed. Use the new
            // Document's dispatcher, as SetPageActive does for later changes.
            let dispatcher = interaction.Dispatcher(document, None);
            let scope = FocusDispatchScope {
                focus_events: Some(&dispatcher),
                ..Default::default()
            };
            controller.SetFocusedFrameWithScope(Some(focus_frame.clone()), false, &scope);
        }
        // The frame's FrameSelection keeps its focus across the Document
        // change (Blink's FrameSelection lives on the LocalFrame); the new
        // Document's FrameSelection and StyleEngine take it here.
        let frame_is_focused = controller.IsFocused()
            && controller
                .FocusedFrame()
                .is_some_and(|focused| Rc::ptr_eq(&focused, &focus_frame));
        if frame_is_focused {
            if let Some(selection) = interaction.units.editing.FrameSelection() {
                selection.DidAttachDocumentInFrame(true);
            }
        }
        true
    }

    /// LocalFrame::Detach: FocusController::FrameDetached and
    /// ValidationMessageClient::DocumentDetached for the frame.
    pub fn DetachFrame(&self, frame: InteractionFrameId) {
        let page = self.page.borrow().clone();
        if let Some(page) = page {
            page.FrameDetached(frame);
        }
        self.validation.FrameDetached(frame);
    }
}

/// The frame's LocalFrame owners above `interaction_focus` that its
/// Document's focus code notifies (◇ `LocalFrameFocusClient`): the
/// EventHandler / Page AutoscrollController, the Page's
/// ValidationMessageClient and ChromeClient, and the frame's visual update.
pub(crate) struct FrameFocusLeaves {
    frame: InteractionFrameId,
    units: Weak<crate::frame::FrameUnits>,
    scheduler: Rc<dyn FrameScheduler>,
    validation: Rc<ValidationMessageClient>,
}

impl FrameFocusLeaves {
    /// EventHandler::StopAutoscroll → Page::GetAutoscrollController, the
    /// same owner for every frame, releasing the autoscroll node.
    fn StopPageAutoscroll(&self, release: &dyn Fn(u64)) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        let page = units.event_handling.Page();
        let owner = page.autoscroll_services.borrow().clone();
        if let Some(owner) = owner {
            owner.StopAutoscrollWithNodeRelease(release);
        }
    }
}

impl LocalFrameFocusClient for FrameFocusLeaves {
    fn FrameEffect(&self, effect: FocusNavigationFrameEffect) {
        match effect {
            FocusNavigationFrameEffect::ShowVirtualKeyboardOnElementFocus => {
                if let Some(units) = self.units.upgrade() {
                    (units.emit)(InteractionOutput::Effect(
                        InteractionEffect::ShowVirtualKeyboardOnElementFocus,
                    ));
                }
            }
            FocusNavigationFrameEffect::StopAutoscroll => self.StopPageAutoscroll(&|_| {}),
            // FrameSelection::PageActivationChanged repaints the selection
            // and caret of the frame.
            FocusNavigationFrameEffect::SelectionPageActivationChanged => {
                self.scheduler.ScheduleVisualUpdate(self.frame)
            }
            // The FrameSelection and InputMethodController notifications ran
            // on the frame's owners (PageFocusNavigationActions); the
            // embedder's WebLocalFrameClient::DidFocus has no receiver.
            FocusNavigationFrameEffect::SelectionFrameIsFocused(_)
            | FocusNavigationFrameEffect::DidFocus
            | FocusNavigationFrameEffect::WillChangeInputMethodFocus => {}
        }
    }
    fn StopAutoscroll(&self, scope: &FocusDispatchScope<'_>) {
        self.StopPageAutoscroll(&|node| {
            if let Some(events) = scope.focus_events {
                events.StopNodeAutoscroll(node);
            }
        });
    }
    fn HandleInterestForHoverOrFocus(&self, _: u64, _: bool) {
        // InterestTargetController is not enabled by this embedding.
    }
    /// Document::SetFocusedElement's clear_focused_element_timer_.Stop()
    /// (document.cc:5900): the posted one-shot is cancelled.
    fn StopClearFocusedElementTimer(&self) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        let Some(handle) = units.focus.clear_focused_element_timer.take() else {
            return;
        };
        let clients = units.frame_clients.borrow().clone();
        if let Some(clients) = clients {
            clients.scheduler.CancelTask(self.frame, handle);
        }
    }
    /// Document::NotifyFocusedElementChanged's Page half: the
    /// ValidationMessageClient (DidChangeFocusTo), the frame's repaint and
    /// ChromeClient::FocusedElementChanged with the frame it happened in.
    fn FocusedElementChanged(
        &self,
        old_node_id: Option<u64>,
        new_node_id: Option<u64>,
        focus_type: FocusType,
    ) {
        self.validation.DidChangeFocusTo(self.frame, new_node_id);
        self.scheduler.ScheduleVisualUpdate(self.frame);
        if let Some(units) = self.units.upgrade() {
            (units.emit)(InteractionOutput::Effect(InteractionEffect::FocusedElementChanged {
                old: old_node_id,
                new: new_node_id,
                focus_type,
            }));
        }
    }
}

impl<'a> crate::frame::Interaction<'a> {
    /// Installs the retained FocusController/ScopedFocusNavigation owner and
    /// the FrameSelection of this frame's current Document
    /// (LocalFrame::DidAttachDocument: Selection().DidAttachDocument and the
    /// focus owners; focus_controller.cc:2043-2274). The frame and its Page
    /// are `frame`; the Layout reads and writes go over the Page's FrameHost,
    /// the ChromeClient answers the platform leaves, the FrameScheduler
    /// takes the visual updates and FrameCaret writes the frame's editing
    /// state, for the main frame and every iframe alike.
    pub(crate) fn BindFrameFocus(
        &self,
        frame: FocusFrameRef,
        attachment: &FrameAttachment,
        serializer: Rc<dyn EditingMarkupSerializer>,
        validation: Rc<ValidationMessageClient>,
    ) -> bool {
        let Some(dispatch_state) = self.units.event_dispatch.dispatch_state.borrow().as_ref().cloned() else {
            return false;
        };
        let targets = dispatch_state.Targets();
        let document = targets.DocumentOwner();
        let id = frame.Id();
        // LocalFrame::View(), FrameCaret, DragCaret and the SelectionState
        // Paint reads, and the frame's scheduler.
        self.units.editing.BindFrameOwners(
            FrameHostBinding {
                frame: id,
                host: attachment.host.clone(),
            },
            attachment.editing.clone(),
            attachment.scheduler.clone(),
        );
        // The LocalFrame's Layout reads, lifecycle and frame leaves for this
        // Document, shared by every focus owner below.
        let leaves: Rc<dyn LocalFrameFocusClient> = Rc::new(FrameFocusLeaves {
            frame: id,
            units: Rc::downgrade(&self.units),
            scheduler: attachment.scheduler.clone(),
            validation,
        });
        let local_frame = LocalFrameFocus::new(document.clone(), frame.clone(), leaves);
        // LocalFrame::Selection(): its Page / FrameCaret / scheduler leaves
        // and its LocalFrameView reads and resident hit test.
        let selection_host = FrameSelectionHost::new(
            id,
            attachment.host.clone(),
            attachment.chrome.clone(),
            attachment.scheduler.clone(),
            attachment.editing.clone(),
            serializer,
            self.FrameSelectionEffects(attachment),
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
            self.units.state.clone(),
            selection_host.clone(),
            Some(frame_view.host.clone()),
            local_frame.clone(),
            Rc::downgrade(&self.units),
        );
        let selection = PageFrameSelection::new(
            document.clone(),
            self.units.editing.selections.clone(),
            self.units.editing.editor.clone(),
            selection_host,
            Some(frame_view),
            focus_effects,
        );
        self.units.editing.BindFrameSelection(selection.clone());
        // FrameSelection::NotifyEventHandlerForSelectionChange's
        // frame_->GetEventHandler().GetSelectionController()
        // (frame_selection.cc:1180-1182).
        selection.BindSelectionController(&self.units.event_handling.source_input.selection);
        // The Editor / FrameSelection / control-state leaves of the
        // Document's focus transaction (◇ DocumentFocusClient).
        let client = FrameFocusClient::new(
            document.clone(),
            self.units.editing.editor.clone(),
            self.units.default_actions.default_action_state.clone(),
            selection.clone(),
            local_frame.clone(),
            local_frame.clone(),
        );
        // ◆ FocusUnit: the Document's one focus transaction owner, built
        // once for this Document; every focus entry lends it the turn's
        // focus event dispatcher.
        let document_focus = DocumentFocus::new(
            document.clone(),
            self.units.state.clone(),
            client,
            local_frame.clone(),
            local_frame.clone(),
        );
        let actions = PageFocusNavigationActions::new(
            document.clone(),
            self.units.state.clone(),
            local_frame.clone(),
            document_focus.clone(),
        );
        // FrameSelection::SetFocusedNodeIfNeeded's focus owner, bound to the
        // Document's FrameSelection (which keeps it weakly).
        let selection_focus =
            SelectionFocusActions::new(actions.clone(), selection, Rc::downgrade(&self.units));
        let special = PageFocusNavigationSpecialOwners::new(
            document.clone(),
            self.units.state.clone(),
            local_frame.clone(),
            FOCUS_NAVIGATION_POLICY,
            frame.clone(),
        );
        let navigation = Rc::new(PageFocusNavigation::new(
            document,
            self.units.state.clone(),
            targets,
            local_frame,
            special,
            actions,
            frame,
        ));
        self.units.focus.Bind(document_focus, navigation, selection_focus);
        true
    }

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
    /// Document::clear_focused_element_timer_ (document.cc:995-998): the
    /// handle of the posted one-shot while it is active.
    pub(crate) clear_focused_element_timer: std::cell::Cell<Option<crate::frame_host::FrameTaskHandle>>,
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
        // The previous Document's timer died with it (its task runner's
        // tasks are discarded with the Document).
        self.clear_focused_element_timer.set(None);
    }

    /// `BindFrameFocus`: the new Document's owners, built once.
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
        // HTMLSelectElement::DispatchBlurEvent → MenuListSelectType::DidBlur
        // (select_type.cc:968-973): a visible native popup hides.
        self.default_action_state
            .HideNativeSelectPopupForBlur(&self.document, element);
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
            // HTMLInputElement / HTMLTextAreaElement::UpdateSelectionOnFocus
            // (html_input_element.cc:358-387, html_text_area_element.cc:
            // 400-415): kReset selects a text field's whole value, otherwise
            // the cached range is restored through SetSelectionRange, whose
            // FrameSelection::SetSelection schedules selectionchange at the
            // control when the frame's selection moved.
            let old = self.selection.Current();
            self.editor.UpdateSelectionOnFocus(
                &self.document,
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
                if !editing_owners::IsTextAreaElement(&self.document, element)
                    && self.layout.HasLayoutObject(element)
                {
                    self.lifecycle.ScrollBoundingBoxForFocusIntoView(element);
                }
                if self.lifecycle.HasFrame() {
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

