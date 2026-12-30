//! ◆ FocusUnit (`crates/interaction/README.md`, "Units"), steps C4a/C4b/D2:
//! the Page's focus view of its frame tree with its one FocusController
//! and each frame's Document focus owners.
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
//! selection focus notifications (◇ `ISelectionFocus`),
//! cross-Document focus event delivery ([`FocusDocumentEventTarget`]) and
//! the keyboard turn of FocusgroupController (the turn's
//! ◇ `FocusEventDispatch`).

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

mod input;

use crate::engine::components::{
    AttachedFrame, FocusContext, ISelectionFocus, SelectionFocusContext,
};
use crate::interaction_contract::{InteractionEffect, InteractionOutput};
use crate::ownership::InteractionDocument;
use crate::InteractionFrameId;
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
                FocusController, FocusDispatchScope, FocusEventDispatch, FocusFrameRef, FocusPage,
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

/// Settings::GetTabsToLinks / IsSpatialNavigationEnabled of this embedding
/// (the WebPreferences defaults the Page is created with).
const FOCUS_NAVIGATION_POLICY: FocusNavigationPolicy = FocusNavigationPolicy {
    tabs_to_links: true,
    spatial_navigation_enabled: false,
};

#[derive(Default)]
pub(crate) struct FocusUnit {
    /// The Page as focus code reads it: its frame tree, ChromeClient and
    /// FocusController (page.h focus_controller_), created when the Page's
    /// first frame attaches.
    page: RefCell<Option<Rc<FocusPage>>>,
}

impl FocusUnit {
    /// Page::GetFocusController, once the Page has a frame.
    pub(crate) fn Controller(&self) -> Option<Rc<FocusController>> {
        Some(self.page.borrow().as_ref()?.Controller())
    }

    /// LocalFrame::DidAttachDocument's focus half for `frame`
    /// (`InteractionEngine::Attach`): the frame joins its Page's focus view,
    /// its Document acquires focus navigation and an optional selection
    /// client. The Page's main frame becomes the focused
    /// frame when none is (WebViewImpl::DidAttachLocalMainFrame →
    /// FocusController::SetFocusedFrame). False while the frame's Document
    /// dispatch state is not bound yet.
    pub(crate) fn AttachFrame(&self, ctx: AttachedFrame<'_>) -> bool {
        let AttachedFrame {
            id: frame,
            frame: interaction,
            document,
            services: attachment,
            ..
        } = ctx;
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
        let Some(client) = interaction.BindFrameFocus(ctx, focus_frame.clone()) else {
            return false;
        };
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
            if let Some(selection) = client.Selection() {
                selection.DidAttachFocusedDocument();
            }
        }
        true
    }

    /// LocalFrame::Detach calls FocusController::FrameDetached.
    pub fn DetachFrame(&self, frame: InteractionFrameId) {
        let page = self.page.borrow().clone();
        if let Some(page) = page {
            page.FrameDetached(frame);
        }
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
        if let Some(scroll) = &units.components.scrolling {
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
        let units = self.units.upgrade();
        if let Some(actions) = units
            .as_ref()
            .and_then(|u| u.components.default_actions.as_ref())
        {
            actions.DidChangeFocusTo(self.frame, new_node_id);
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

impl<'a> crate::frame::Interaction<'a> {
    /// Install the Document's focus transaction before Window focus can
    /// reenter script. Keep the selection client for this exact Document.
    fn BindFrameFocus(
        &self,
        ctx: AttachedFrame<'_>,
        frame: FocusFrameRef,
    ) -> Option<Rc<FrameFocusClient>> {
        let attachment = ctx.services;
        let dispatch_state = self.units.event_dispatch.dispatch_state.borrow().clone()?;
        let targets = dispatch_state.Targets();
        let document = targets.DocumentOwner();
        let id = frame.Id();
        // The LocalFrame's Layout reads, lifecycle and frame leaves for this
        // Document, shared by every focus owner below.
        let leaves = Rc::new(FrameFocusLeaves {
            frame: id,
            units: Rc::downgrade(&self.units),
            scheduler: attachment.scheduler.clone(),
            document: document.clone(),
        });
        let local_frame = LocalFrameFocus::new(document.clone(), frame.clone(), leaves.clone());
        let client = Rc::new(FrameFocusClient {
            leaves,
            lifecycle: local_frame.clone(),
            selection: Default::default(),
        });
        // ◆ FocusUnit: the Document's one focus transaction owner, built
        // once for this Document; every focus entry lends it the turn's
        // focus event dispatcher.
        let document_focus = DocumentFocus::new(
            document.clone(),
            self.units.state.clone(),
            client.clone(),
            local_frame.clone(),
            local_frame.clone(),
        );
        let actions = PageFocusNavigationActions::new(
            document.clone(),
            self.units.state.clone(),
            local_frame.clone(),
            document_focus.clone(),
        );
        let selection = self.units.components.selection.as_ref().and_then(|engine| {
            engine.BindFocus(SelectionFocusContext {
                attached: ctx,
                actions: &actions,
            })
        });
        if let Some(selection) = &selection {
            // Navigation actions own DocumentFocus. The reverse edge must be weak.
            let _ = client.selection.set(Rc::downgrade(selection));
        }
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
        self.units.focus.Bind(document_focus, navigation, selection);
        Some(client)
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
    /// The Document's one focus owner (document.cc:5896-6157). The frame's
    /// `FrameEventDispatcher`, focus navigation and mouse focus share it.
    pub(crate) document_focus: RefCell<Option<Rc<DocumentFocus>>>,
    /// The Document's retained FocusController / ScopedFocusNavigation
    /// assembly (focus_controller.cc:2043-2274).
    focus_navigation: RefCell<Option<Rc<PageFocusNavigation>>>,
    /// The Page's attached frames (`InteractionEngine::AttachFrame`).
    page_frames: RefCell<PageFrames>,
    /// FrameSelection's focus owner (the FrameSelection keeps it weakly).
    selection_focus: RefCell<Option<Rc<dyn ISelectionFocus>>>,
    /// Document::clear_focused_element_timer_ (document.cc:995-998): the
    /// handle of the posted one-shot while it is active.
    pub(crate) clear_focused_element_timer:
        std::cell::Cell<Option<crate::frame_host::FrameTaskHandle>>,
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
        selection_focus: Option<Rc<dyn ISelectionFocus>>,
    ) {
        *self.selection_focus.borrow_mut() = selection_focus;
        *self.focus_navigation.borrow_mut() = Some(navigation);
        *self.document_focus.borrow_mut() = Some(document_focus);
    }
}

/// DocumentFocus owns this client. Never look up the replacement
/// Document's selection after a synchronous listener navigates.
struct FrameFocusClient {
    leaves: Rc<FrameFocusLeaves>,
    lifecycle: Rc<LocalFrameFocus>,
    selection: std::cell::OnceCell<Weak<dyn ISelectionFocus>>,
}

impl FrameFocusClient {
    fn Selection(&self) -> Option<Rc<dyn ISelectionFocus>> {
        self.selection.get()?.upgrade()
    }
}

impl DocumentFocusClient for FrameFocusClient {
    fn ResetSelectTypeAheadForBlur(&self, element: u64) {
        let Some(units) = self.leaves.units.upgrade() else {
            return;
        };
        if let Some(actions) = &units.components.default_actions {
            actions.ResetSelectTypeAheadForBlur(&self.leaves.Context(&units), element);
        }
    }
    fn FinishComposition(&self, element: u64) {
        let Some(units) = self.leaves.units.upgrade() else {
            return;
        };
        if let Some(editing) = &units.components.editing {
            editing.FinishComposition(&self.leaves.Context(&units), element);
        }
    }
    fn UpdateSelectionOnFocus(&self, element: u64, params: &FocusParams) {
        if let Some(selection) = self.Selection() {
            selection.UpdateSelectionOnFocus(element, params);
        } else if params.selection_behavior != SelectionBehaviorOnFocus::kNone
            && !params.options.prevent_scroll
            && self.lifecycle.HasLayoutObject(element)
            && !self.lifecycle.IsLayoutEmbeddedContent(element)
        {
            // Element::UpdateSelectionOnFocus still reveals the focused
            // element when this embedding has no selection or caret.
            self.lifecycle.ScrollBoundingBoxForFocusIntoView(element);
        }
    }
    fn SelectionDidChangeFocus(&self) {
        if let Some(selection) = self.Selection() {
            selection.DidChangeFocus();
        }
    }
    fn SetSelectionFrameIsFocused(&self, focused: bool) {
        if let Some(selection) = self.Selection() {
            selection.SetFrameIsFocused(focused);
        }
    }
    fn SelectionPageActivationChanged(&self) {
        if let Some(selection) = self.Selection() {
            selection.PageActivationChanged();
        }
    }
}
