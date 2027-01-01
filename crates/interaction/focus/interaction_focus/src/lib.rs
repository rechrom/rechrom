//! Focus assembly for one Page. The controller owns frame identity across
//! navigations. Each frame replaces its Document owners as a single unit.
//! The caller lends the current listener turn only for synchronous dispatch.

#![allow(non_snake_case)]

use std::{
    cell::{OnceCell, RefCell},
    rc::{Rc, Weak},
};

use crate::core::{
    dom::{
        document_focus::{DocumentFocus, DocumentFocusClient},
        element::SelectionBehaviorOnFocus,
        element_focusability::ElementFocusLayout,
        focus_params::FocusParams,
    },
    frame::local_frame_focus::{LocalFrameFocus, LocalFrameFocusClient},
    page::{
        focus_controller::{
            FocusDispatchScope, FocusDocumentRef, FocusEventDispatch, FocusFrameRef, FocusPage,
        },
        focus_navigation_owner::{
            FocusNavigationPolicy, PageFocusNavigation, PageFocusNavigationActions,
            PageFocusNavigationSpecialOwners,
        },
    },
};
use dom::UserInteractionState;
use interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets;
pub use interaction_focus_controller::{core, public};
use interaction_hit_testing::frame::{ChromeClient, FrameHost, FrameScheduler, InteractionFrameId};

/// Settings::GetTabsToLinks / IsSpatialNavigationEnabled of this embedding
/// (the WebPreferences defaults the Page is created with).
const FOCUS_NAVIGATION_POLICY: FocusNavigationPolicy = FocusNavigationPolicy {
    tabs_to_links: true,
    spatial_navigation_enabled: false,
};

// Kept: one selection client per Document, including across nested focus changes.
pub trait ISelectionFocus: 'static {
    fn DidAttachFocusedDocument(&self) {}
    fn UpdateSelectionOnFocus(&self, element: u64, params: &FocusParams);
    fn DidChangeFocus(&self) {}
    fn SetFrameIsFocused(&self, _focused: bool) {}
    fn PageActivationChanged(&self) {}
}

// Kept: the frame supplies the Editor and select-control leaves without
// making the Focus branch depend on either sibling engine.
pub trait IFocusFrameClient: LocalFrameFocusClient {
    fn ResetSelectTypeAheadForBlur(&self, element: u64);
    fn FinishComposition(&self, element: u64);
}

// Kept: Interaction lends the current attachment to Focus. The dispatcher
// must see the installed Document, and must never outlive this call.
pub trait IFocusAttachment {
    fn FrameId(&self) -> InteractionFrameId;
    fn PageServices(&self) -> FocusFrameServices;
    fn BindDocument(&self) -> Option<FocusDocumentBinding<'_>>;
    fn BindSelection(
        &self,
        actions: &Rc<PageFocusNavigationActions>,
    ) -> Option<Rc<dyn ISelectionFocus>>;
    fn Dispatcher(&self) -> impl FocusEventDispatch + '_;
}

/// Frame services retained by the Page on first attachment.
pub struct FocusFrameServices {
    pub host: Rc<dyn FrameHost>,
    pub chrome: Rc<dyn ChromeClient>,
    pub scheduler: Rc<dyn FrameScheduler>,
}

/// The event targets identify the exact Document that receives focus.
pub struct FocusDocumentBinding<'a> {
    pub owners: &'a DocumentFocusOwners,
    pub targets: Rc<DomEventTargets>,
    pub state: Rc<RefCell<UserInteractionState>>,
    pub client: Rc<dyn IFocusFrameClient>,
}

#[derive(Default)]
pub struct FocusEngine {
    page: OnceCell<Rc<FocusPage>>,
}

impl FocusEngine {
    pub fn PageIsActive(&self) -> bool {
        self.page
            .get()
            .is_some_and(|page| page.Controller().IsActive())
    }

    pub fn PageIsFocused(&self) -> bool {
        self.page
            .get()
            .is_some_and(|page| page.Controller().IsFocused())
    }

    pub fn FocusedFrameInWidget(
        &self,
        root: InteractionFrameId,
        main_frame_fallback: bool,
    ) -> Option<InteractionFrameId> {
        let Some(controller) = self.page.get().map(|page| page.Controller()) else {
            return main_frame_fallback.then_some(root);
        };
        let frame = if main_frame_fallback {
            controller.FocusedOrMainFrame()?
        } else {
            controller.FocusedFrame()?
        };
        if !frame.IsLocalFrame() || frame.LocalFrameRoot().Id() != root {
            return None;
        }
        if frame.Id() == root {
            return Some(root);
        }
        // Resolve the live owner again after a listener may have replaced the subframe.
        let child = frame
            .Page()?
            .ContentFrame(frame.Parent()?.Id(), frame.Owner()?.Id())?;
        Some(child.Id())
    }

    /// LocalFrame::DidAttachDocument. Resolve the frame before acquiring its
    /// Document and publish all owners before Window focus can run script.
    pub fn AttachFrame(&self, attachment: &impl IFocusAttachment) {
        let frame = attachment.FrameId();
        let page = self.page.get_or_init(|| {
            let services = attachment.PageServices();
            FocusPage::new(services.host, services.chrome, services.scheduler)
        });
        let Some(focus_frame) = page.Frame(frame) else {
            return;
        };
        let Some(binding) = attachment.BindDocument() else {
            return;
        };
        let owners = binding.owners;
        let attached = binding.Install(focus_frame.clone(), attachment);
        let controller = page.Controller();
        if frame == page.Host().Root() && controller.FocusedFrameIncludingRemote().is_none() {
            // FocusController::SetFocusedFrame (focus_controller.cc:1784-1855)
            // dispatches Window focus synchronously if the widget was already
            // focused before its first navigation committed. Use the new
            // Document's dispatcher, as SetPageActive does for later changes.
            let dispatcher = attachment.Dispatcher();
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
        // A replacement can have a fresh set of frame units. Check the
        // Page's live Document even if the old units are still on the stack.
        if frame_is_focused
            && focus_frame
                .Document()
                .is_some_and(|live| Rc::ptr_eq(&live, &attached))
        {
            owners.DidAttachFocusedDocument();
        }
    }

    /// LocalFrame::Detach calls FocusController::FrameDetached.
    pub fn DetachFrame(&self, frame: InteractionFrameId) {
        if let Some(page) = self.page.get() {
            page.FrameDetached(frame);
        }
    }
}

/// The transaction, navigation and optional selection belong to one Document.
/// Only the frame holds the selection strongly. Its back edge from the
/// transaction client is weak because selection retains navigation actions.
#[derive(Default)]
pub struct DocumentFocusOwners(RefCell<Option<BoundDocument>>);

struct BoundDocument {
    focus: Rc<DocumentFocus>,
    navigation: Rc<PageFocusNavigation>,
    selection: Option<Rc<dyn ISelectionFocus>>,
}

impl DocumentFocusOwners {
    /// Compare the dispatcher's pinned owner without extending the borrow
    /// across event delivery. An unbound frame also has a stable identity.
    pub fn MatchesFocus(&self, bound: Option<&Rc<DocumentFocus>>) -> bool {
        match (self.0.borrow().as_ref(), bound) {
            (Some(current), Some(owner)) => Rc::ptr_eq(&current.focus, owner),
            (None, None) => true,
            _ => false,
        }
    }

    pub fn DocumentFocus(&self) -> Option<Rc<DocumentFocus>> {
        Some(self.0.borrow().as_ref()?.focus.clone())
    }

    pub fn Navigation(&self) -> Option<Rc<PageFocusNavigation>> {
        Some(self.0.borrow().as_ref()?.navigation.clone())
    }

    pub fn IsBound(&self) -> bool {
        self.0.borrow().is_some()
    }

    pub fn Clear(&self) {
        self.0.take();
    }

    fn DidAttachFocusedDocument(&self) {
        // Release the loan before notifying selection, which can reenter.
        let selection = self
            .0
            .borrow()
            .as_ref()
            .and_then(|current| current.selection.clone());
        if let Some(selection) = selection {
            selection.DidAttachFocusedDocument();
        }
    }
}

impl FocusDocumentBinding<'_> {
    fn Install(self, frame: FocusFrameRef, attachment: &impl IFocusAttachment) -> FocusDocumentRef {
        let Self {
            owners,
            targets,
            state,
            client: leaves,
        } = self;
        let document = targets.DocumentOwner();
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
            state.clone(),
            client.clone(),
            local_frame.clone(),
            local_frame.clone(),
        );
        let actions = PageFocusNavigationActions::new(
            document.clone(),
            state.clone(),
            local_frame.clone(),
            document_focus.clone(),
        );
        let selection = attachment.BindSelection(&actions);
        if let Some(selection) = &selection {
            // Navigation actions own DocumentFocus. The reverse edge must be weak.
            let _ = client.selection.set(Rc::downgrade(selection));
        }
        let special = PageFocusNavigationSpecialOwners::new(
            document.clone(),
            state.clone(),
            local_frame.clone(),
            FOCUS_NAVIGATION_POLICY,
            frame.clone(),
        );
        let navigation = Rc::new(PageFocusNavigation::new(
            document,
            state,
            targets,
            local_frame,
            special,
            actions,
            frame,
        ));
        let attached = navigation.Document();
        owners.0.replace(Some(BoundDocument {
            focus: document_focus,
            navigation,
            selection,
        }));
        attached
    }
}

/// DocumentFocus owns this client. Never look up the replacement
/// Document's selection after a synchronous listener navigates.
struct FrameFocusClient {
    leaves: Rc<dyn IFocusFrameClient>,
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
        self.leaves.ResetSelectTypeAheadForBlur(element);
    }
    fn FinishComposition(&self, element: u64) {
        self.leaves.FinishComposition(element);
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
