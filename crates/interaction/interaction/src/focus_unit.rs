//! Interaction lends the live frame and listener turn to FocusEngine.
//! FrameFocus keeps the current Document owners, Page event destinations
//! and the frame task handle. Focus constructs and replaces the owners.

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

mod input;

use crate::engine::components::{AttachedFrame, FocusContext, SelectionFocusContext};
use crate::interaction_contract::{InteractionEffect, InteractionOutput};
use crate::ownership::InteractionDocument;
use crate::InteractionFrameId;
use interaction_focus::{
    core::{
        dom::document_focus::DocumentFocus,
        frame::local_frame_focus::LocalFrameFocusClient,
        page::{
            focus_controller::{FocusDispatchScope, FocusEventDispatch},
            focus_navigation_owner::{
                FocusNavigationFrameEffect, PageFocusNavigation, PageFocusNavigationActions,
            },
        },
    },
    public::mojom::input::focus_type::FocusType,
    DocumentFocusOwners, FocusDocumentBinding, FocusFrameServices, IFocusAttachment,
    IFocusFrameClient, ISelectionFocus,
};
use interaction_hit_testing::frame::FrameScheduler;

impl IFocusAttachment for AttachedFrame<'_> {
    fn FrameId(&self) -> InteractionFrameId {
        self.id
    }

    fn PageServices(&self) -> FocusFrameServices {
        FocusFrameServices {
            host: self.services.host.clone(),
            chrome: self.services.chrome.clone(),
            scheduler: self.services.scheduler.clone(),
        }
    }

    fn BindDocument(&self) -> Option<FocusDocumentBinding<'_>> {
        let units = &self.frame.units;
        let dispatch = units.event_dispatch.dispatch_state.borrow().clone()?;
        let targets = dispatch.Targets();
        Some(FocusDocumentBinding {
            owners: &units.Focus()?.owners,
            state: units.state.clone(),
            client: Rc::new(FrameFocusLeaves {
                frame: self.id,
                units: Rc::downgrade(units),
                scheduler: self.services.scheduler.clone(),
                document: targets.DocumentOwner(),
            }),
            targets,
        })
    }

    fn BindSelection(
        &self,
        actions: &Rc<PageFocusNavigationActions>,
    ) -> Option<Rc<dyn ISelectionFocus>> {
        self.frame
            .units.SelectionEngine()?
            .BindFocus(SelectionFocusContext {
                attached: *self,
                actions,
            })
    }

    fn Dispatcher(&self) -> impl FocusEventDispatch + '_ {
        self.frame.Dispatcher(self.document, None)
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
    document: InteractionDocument,
}

impl FrameFocusLeaves {
    fn Context<'a>(&'a self, units: &'a crate::frame::FrameUnits) -> FocusContext<'a> {
        FocusContext {
            id: self.frame,
            document: &self.document,
            units,
        }
    }

    /// EventHandler::StopAutoscroll → Page::GetAutoscrollController, the
    /// same owner for every frame, releasing the autoscroll node.
    fn StopPageAutoscroll(&self, release: &dyn Fn(u64)) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(scroll) = units.ScrollingEngine() {
            scroll.StopAutoscroll(&self.Context(&units), release);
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
            // PageFocusNavigationActions already notified FrameSelection.
            // The embedder's WebLocalFrameClient::DidFocus has no receiver.
            FocusNavigationFrameEffect::SelectionFrameIsFocused(_)
            | FocusNavigationFrameEffect::DidFocus => {}
        }
    }
    fn StopAutoscroll(&self, scope: &FocusDispatchScope<'_>) {
        self.StopPageAutoscroll(&|node| {
            if let Some(events) = scope.focus_events {
                events.StopNodeAutoscroll(node);
            }
        });
    }
    fn HandleInterestForHoverOrFocus(&self, node: u64, focused: bool) {
        // FocusController reports changes to the owner of a remote frame.
        // As in the pointer path, only the installed default actions decide
        // whether an interest task should be posted.
        let Some(units) = self.units.upgrade() else { return };
        let frame = crate::frame::Interaction::ForFrameUnits(units);
        frame.Dispatcher(&self.document, None)
            .HandlePopupInput(crate::engine::components::PopupInput::FocusInterest { node, focused })
            .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    /// Document::SetFocusedElement's clear_focused_element_timer_.Stop()
    /// (document.cc:5900): the posted one-shot is cancelled.
    fn StopClearFocusedElementTimer(&self) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        let Some(handle) = units.Focus().and_then(|focus| focus.clear_focused_element_timer.take()) else {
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
        let units = self.units.upgrade();
        if let Some(units) = &units {
            if let Some(actions) = units.DefaultActionsEngine() {
                actions.ApplyValidation(
                    crate::engine::components::ValidationInput::Focus(self.frame, new_node_id),
                );
            }
        }
        self.scheduler.ScheduleVisualUpdate(self.frame);
        if let Some(units) = units {
            (units.emit)(InteractionOutput::Effect(
                InteractionEffect::FocusedElementChanged {
                    old: old_node_id,
                    new: new_node_id,
                    focus_type,
                },
            ));
        }
    }
}

impl IFocusFrameClient for FrameFocusLeaves {
    fn ResetSelectTypeAheadForBlur(&self, element: u64) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(actions) = units.DefaultActionsEngine() {
            actions.ResetSelectTypeAheadForBlur(&self.Context(&units), element);
        }
    }
    fn FinishComposition(&self, element: u64) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        if let Some(editing) = units.EditingEngine() {
            editing.FinishComposition(&self.Context(&units), element);
        }
    }
}

/// The Page's attached frame Interactions, as `InteractionEngine` keeps
/// them (Page::MainFrame and its FrameTree, page.h): a frame reaches another
/// frame's Document through them (FocusController dispatching focus or blur
/// into another frame's Document).
pub(crate) type PageFrames = std::rc::Weak<crate::engine::AttachedFrames>;

/// The Page's Document with this dom::Node identity, as a focus event
/// destination: the attached frame whose current Document it is.
pub(crate) fn PageDocumentEvents(
    frames: &PageFrames,
    identity: u128,
) -> Option<Rc<FocusDocumentEventTarget>> {
    let frames = frames.upgrade()?;
    let frames = Rc::clone(&frames.borrow());
    frames.iter().find_map(|(_, interaction)| {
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
    owners: DocumentFocusOwners,
    /// The Page's attached frames (`InteractionEngine::AttachFrame`).
    page_frames: RefCell<PageFrames>,
    /// Document::clear_focused_element_timer_ (document.cc:995-998): the
    /// handle of the posted one-shot while it is active.
    pub(crate) clear_focused_element_timer:
        std::cell::Cell<Option<crate::frame_host::FrameTaskHandle>>,
}

impl FrameFocus {
    /// The current Document's focus owner.
    pub(crate) fn DocumentFocus(&self) -> Option<Rc<DocumentFocus>> {
        self.owners.DocumentFocus()
    }

    pub(crate) fn MatchesDispatch(&self, bound: Option<&Rc<DocumentFocus>>) -> bool {
        self.owners.MatchesFocus(bound)
    }

    /// The current Document's focus navigation.
    pub(crate) fn Navigation(&self) -> Option<Rc<PageFocusNavigation>> {
        self.owners.Navigation()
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
        if !self.owners.IsBound() {
            return None;
        }
        let frames = self.page_frames.borrow().clone();
        PageDocumentEvents(&frames, document)
    }

    /// A new Document was bound: the previous Document's owners go.
    pub(crate) fn DidBindDocument(&self) {
        self.owners.Clear();
        // The previous Document's timer died with it (its task runner's
        // tasks are discarded with the Document).
        self.clear_focused_element_timer.set(None);
    }
}
