// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! ◆ FocusUnit: the Page and the Frames FocusController walks.
//!
//! Source: core/page/page.h (MainFrame, GetFocusController, GetChromeClient),
//! core/frame/frame.h (Tree, Owner, IsAttached, IsDescendantOf, Top),
//! core/page/frame_tree.cc:283-305 (FrameTree::TraverseNext),
//! core/html/html_frame_owner_element.h (ContentFrame) and
//! core/page/focus_controller.cc:1784-2023 (the frame leaves it calls on a
//! LocalFrame: View, Selection().SetFrameIsFocused, DomWindow()->
//! DispatchEvent, GetEventHandler().StopAutoscroll, the embedder's DidFocus).
//!
//! Blink's Frame is a node of the Page's FrameTree; here a [`FocusFrame`] is
//! the identity of one LocalFrame of the Page's frame tree, which the
//! embedder owns and Interaction reaches through its `FrameHost` tree doors
//! (Root, Parent, Children, OwnerElement, ContentFrame, Generation). The
//! frame leaves FocusController calls run on the frame's current Document's
//! focus owner (`PageFocusNavigationOwner`), which registers itself with the
//! Page when the frame binds that Document. One `FocusFrame` exists per
//! frame for the Page's lifetime, so FocusController's identity comparisons
//! hold across Document replacement, as Blink's Frame outlives its Documents.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::{Rc, Weak},
};

use dom::Element;
use interaction_hit_testing::frame::{
    ChromeClient, FrameHost, FrameRef, FrameScheduler, InteractionFrameId,
};

use super::focus_controller::{
    FocusController, FocusDispatchScope, FocusDocumentRef, FocusEffect, FocusFrameRef,
    FocusPageRef,
};
use super::focus_navigation_owner::PageFocusNavigationOwner;
use crate::public::mojom::input::focus_type::FocusType;

/// Blink's Page as focus code reads it: its FrameTree (through the
/// embedder's FrameHost), its ChromeClient's focus traversal, its one
/// FocusController and the Frame identities of its LocalFrames.
pub struct FocusPage {
    self_: Weak<FocusPage>,
    /// The Page's FrameTree and owner doors.
    host: Rc<dyn FrameHost>,
    /// Page::GetChromeClient: CanTakeFocus / TakeFocus.
    chrome: Rc<dyn ChromeClient>,
    /// The visual-update request of FocusController's effects.
    scheduler: Rc<dyn FrameScheduler>,
    /// The identity FocusController checks a Frame's Page against.
    identity: Rc<()>,
    /// One Frame per LocalFrame of the Page, for the Page's lifetime.
    frames: RefCell<HashMap<InteractionFrameId, FocusFrameRef>>,
    /// Each frame's current Document focus owner (LocalFrame::GetDocument's
    /// focus leaves), registered when the frame binds the Document.
    owners: RefCell<HashMap<InteractionFrameId, Weak<PageFocusNavigationOwner>>>,
    /// Page::GetFocusController (page.h focus_controller_).
    controller: RefCell<Option<Rc<FocusController>>>,
}

impl FocusPage {
    /// Page::Page creates its FocusController with the Page; here the
    /// controller is created on its first use, once the Page has a frame.
    pub fn new(
        host: Rc<dyn FrameHost>,
        chrome: Rc<dyn ChromeClient>,
        scheduler: Rc<dyn FrameScheduler>,
    ) -> FocusPageRef {
        Rc::new_cyclic(|weak| Self {
            self_: weak.clone(),
            host,
            chrome,
            scheduler,
            identity: Rc::new(()),
            frames: RefCell::new(HashMap::new()),
            owners: RefCell::new(HashMap::new()),
            controller: RefCell::new(None),
        })
    }

    pub fn Identity(&self) -> Rc<()> {
        self.identity.clone()
    }

    pub fn Host(&self) -> &Rc<dyn FrameHost> {
        &self.host
    }

    /// Page::GetFocusController.
    pub fn Controller(&self) -> Rc<FocusController> {
        if let Some(controller) = self.controller.borrow().clone() {
            return controller;
        }
        // focus_controller.cc:2441-2442: the only effect FocusController
        // emits is the local root Document's custom-scrollbar invalidation
        // on an activation change, which repaints the local root's view.
        let page = self.self_.clone();
        let controller = Rc::new(FocusController::new(
            self.self_.clone(),
            Rc::new(move |effect: FocusEffect| match effect {
                FocusEffect::InvalidateAllCustomScrollbarsOnActiveChanged { .. } => {
                    if let Some(page) = page.upgrade() {
                        let root = page.host.Root();
                        page.scheduler.ScheduleVisualUpdate(root);
                    }
                }
            }),
        ));
        *self.controller.borrow_mut() = Some(controller.clone());
        controller
    }

    /// The controller, once created.
    pub fn ExistingController(&self) -> Option<Rc<FocusController>> {
        self.controller.borrow().clone()
    }

    /// Page::MainFrame (the local root).
    pub fn MainFrame(&self) -> Option<FocusFrameRef> {
        self.Frame(self.host.Root())
    }

    /// Page::IsMainFrameFencedFrameRoot: this Page is never a fenced frame's.
    pub fn IsMainFrameFencedFrameRoot(&self) -> bool {
        false
    }

    /// ChromeClient::CanTakeFocus.
    pub fn CanTakeFocus(&self, direction: FocusType) -> bool {
        self.chrome.CanTakeFocus(direction)
    }

    /// ChromeClient::TakeFocus.
    pub fn TakeFocus(&self, direction: FocusType) {
        self.chrome.TakeFocus(direction)
    }

    /// The Frame of the LocalFrame `frame` while it is in the Page's frame
    /// tree.
    pub fn Frame(&self, frame: InteractionFrameId) -> Option<FocusFrameRef> {
        if frame != self.host.Root() && self.host.Generation(frame).is_none() {
            return None;
        }
        let page = self.self_.clone();
        let frame = self
            .frames
            .borrow_mut()
            .entry(frame)
            .or_insert_with(|| Rc::new(FocusFrame { page, id: frame }))
            .clone();
        Some(frame)
    }

    /// The frame's current Document bound its focus owner
    /// (LocalFrame::DidAttachDocument).
    pub fn RegisterFrameOwner(&self, frame: InteractionFrameId, owner: &Rc<PageFocusNavigationOwner>) {
        self.owners
            .borrow_mut()
            .insert(frame, Rc::downgrade(owner));
    }

    /// The frame's current Document focus owner.
    pub fn FrameOwner(&self, frame: InteractionFrameId) -> Option<Rc<PageFocusNavigationOwner>> {
        self.owners.borrow().get(&frame)?.upgrade()
    }

    /// FocusController::FrameDetached (focus_controller.cc:1911-1914) from
    /// LocalFrame::Detach: the frame leaves the Page, with its identity.
    pub fn FrameDetached(&self, frame: InteractionFrameId) {
        let detached = self.frames.borrow_mut().remove(&frame);
        self.owners.borrow_mut().remove(&frame);
        let controller = self.ExistingController();
        if let (Some(controller), Some(detached)) = (controller, detached) {
            controller.FrameDetached(&detached);
        }
    }

    /// HTMLFrameOwnerElement::ContentFrame of the element `owner_node` of
    /// `parent`'s Document.
    pub fn ContentFrame(
        &self,
        parent: InteractionFrameId,
        owner_node: u64,
    ) -> Option<FocusFrameRef> {
        let node = {
            let owner = self.FrameOwner(parent)?;
            let dom = owner.DOMOwner().borrow();
            let document = dom.GetDocument();
            document.NodeHandle(document.FindNodeById(owner_node)?)
        };
        match self.host.ContentFrame(parent, &node) {
            FrameRef::Local(child) => self.Frame(child),
            FrameRef::Remote | FrameRef::None => None,
        }
    }
}

/// One LocalFrame of the Page as FocusController reaches it (Blink's Frame /
/// LocalFrame): its tree relations through the Page's FrameHost and its
/// leaves on the frame's current Document focus owner.
pub struct FocusFrame {
    page: Weak<FocusPage>,
    id: InteractionFrameId,
}

impl FocusFrame {
    /// The frame's identity in the Page's frame tree.
    pub fn Id(&self) -> InteractionFrameId {
        self.id
    }

    /// Frame::GetPage, while the Page lives.
    pub fn Page(&self) -> Option<FocusPageRef> {
        self.page.upgrade()
    }

    /// LocalFrame::GetDocument's focus owner.
    fn FocusOwner(&self) -> Option<Rc<PageFocusNavigationOwner>> {
        self.Page()?.FrameOwner(self.id)
    }

    /// Frame::GetPage's identity; None once the frame is detached.
    pub fn PageIdentity(&self) -> Option<Rc<()>> {
        if !self.IsAttached() {
            return None;
        }
        Some(self.Page()?.Identity())
    }
    pub fn IsLocalFrame(&self) -> bool {
        true
    }
    /// Frame::IsAttached: in the Page's frame tree with an attached Document.
    pub fn IsAttached(&self) -> bool {
        let Some(page) = self.Page() else {
            return false;
        };
        (self.id == page.host.Root() || page.host.Generation(self.id).is_some())
            && self.FocusOwner().is_some_and(|owner| owner.IsAttached())
    }
    /// Frame::IsOutermostMainFrame.
    pub fn IsOutermostMainFrame(&self) -> bool {
        self.Page().is_some_and(|page| page.host.Root() == self.id)
    }
    /// LocalFrame::View() is live.
    pub fn HasView(&self) -> bool {
        self.IsAttached() && self.FocusOwner().is_some_and(|owner| owner.HasView())
    }
    /// Frame::Owner: the HTMLFrameOwnerElement in the parent's Document.
    pub fn Owner(&self) -> Option<Element> {
        let page = self.Page()?;
        let parent = page.host.Parent(self.id)?;
        let node = page.host.OwnerElement(self.id)?;
        let owner = page.FrameOwner(parent)?;
        let dom = owner.DOMOwner().borrow();
        node.AsElement(dom.GetDocument())
    }
    /// LocalFrame::GetDocument's focus view.
    pub fn Document(&self) -> Option<FocusDocumentRef> {
        Some(self.FocusOwner()?.FocusDocument())
    }
    /// LocalFrameRoot().GetDocument().
    pub fn LocalFrameRootDocument(&self) -> FocusDocumentRef {
        self.Top().Document().expect("attached local root Document")
    }
    /// Frame::Tree().Parent().
    pub fn Parent(&self) -> Option<FocusFrameRef> {
        let page = self.Page()?;
        let parent = page.host.Parent(self.id)?;
        page.Frame(parent)
    }
    /// Frame::Tree().Top(): the Page's local root.
    pub fn Top(&self) -> FocusFrameRef {
        self.Page()
            .and_then(|page| page.MainFrame())
            .expect("live Page local root")
    }
    /// LocalFrame::LocalFrameRoot: the Page's one local root.
    pub fn LocalFrameRoot(&self) -> FocusFrameRef {
        self.Top()
    }
    pub fn AdvanceFocusFromRemote(&self, _: FocusType, _: &FocusFrameRef) {
        unreachable!("the Page's frame tree has no remote frame")
    }
    /// FrameTree::TraverseNext(nullptr) (frame_tree.cc:283-305): the first
    /// child, else the next sibling of this frame or its nearest ancestor
    /// that has one.
    pub fn TraverseNext(&self) -> Option<FocusFrameRef> {
        let page = self.Page()?;
        if let Some(child) = page.host.Children(self.id).first().copied() {
            return page.Frame(child);
        }
        let mut frame = self.id;
        loop {
            let parent = page.host.Parent(frame)?;
            let siblings = page.host.Children(parent);
            let offset = siblings.iter().position(|&sibling| sibling == frame)?;
            if let Some(&next) = siblings.get(offset + 1) {
                return page.Frame(next);
            }
            frame = parent;
        }
    }
    /// Frame::Tree().IsDescendantOf(ancestor), this frame included.
    pub fn IsDescendantOf(&self, frame: Option<&FocusFrameRef>) -> bool {
        let Some(ancestor) = frame else {
            return false;
        };
        let Some(page) = self.Page() else {
            return false;
        };
        let mut current = Some(self.id);
        while let Some(candidate) = current {
            if candidate == ancestor.id {
                return true;
            }
            current = page.host.Parent(candidate);
        }
        false
    }
    /// LocalFrame::Selection().SetFrameIsFocused.
    pub fn SetSelectionFrameIsFocused(&self, focused: bool) {
        if let Some(owner) = self.FocusOwner() {
            owner.SetSelectionFrameIsFocused(focused);
        }
    }
    /// LocalDOMWindow::DispatchEvent of `focus` / `blur`.
    pub fn DispatchWindowEvent(&self, event_type: &'static str, scope: &FocusDispatchScope<'_>) {
        if let Some(owner) = self.FocusOwner() {
            owner.DispatchWindowEvent(event_type, scope);
        }
    }
    /// LocalFrame::Client()->DidFocus (WebLocalFrameClient; no receiver in
    /// this embedding beyond the frame's own owners).
    pub fn DidFocus(&self) {
        if let Some(owner) = self.FocusOwner() {
            owner.DidFocus();
        }
    }
    /// GetEventHandler().StopAutoscroll.
    pub fn StopAutoscroll(&self) {
        self.StopAutoscrollWithScope(&FocusDispatchScope::default());
    }
    pub fn StopAutoscrollWithScope(&self, scope: &FocusDispatchScope<'_>) {
        if let Some(owner) = self.FocusOwner() {
            owner.StopAutoscroll(scope);
        }
    }
    /// GetInputMethodController().WillChangeFocus.
    pub fn WillChangeInputMethodFocus(&self, scope: &FocusDispatchScope<'_>) {
        if let Some(owner) = self.FocusOwner() {
            owner.WillChangeInputMethodFocus(scope);
        }
    }
    /// Selection().PageActivationChanged.
    pub fn SelectionPageActivationChanged(&self) {
        if let Some(owner) = self.FocusOwner() {
            owner.SelectionPageActivationChanged();
        }
    }
}
