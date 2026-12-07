//! Native LocalFrame focus assembly. Chromium: focus_controller.cc:1784-1914,
//! 2381-2429; local_frame_view.cc:4220-4254; document.cc:6257-6351. The FrameTree
//! owns stable frame identities; each current Document supplies its own original
//! Style/Layout/FrameSelection owners through one `LocalFrameFocusServices`
//! (root or child). No root-document node id crosses a child.
use super::local_frame::{LocalFrame, LocalFrameDomain, LocalFrameRuntime};
use super::*;
use interaction::embedder::focus::{
    LocalFrameFocusHost, FocusNavigationFrameEffect, FocusNavigationFrameTree,
};
use interaction::embedder::focus::{FocusDocumentEventTarget, FrameFocusEmbedder};
use interaction::embedder::focus::{
    FocusController, FocusDispatchScope, FocusDocumentRef, FocusFrame, FocusFrameRef,
};
use interaction::embedder::focus::FocusType;

/// An identity view of the native Frame, retained across Document replacement.
/// Relations are always resolved from the original FrameTree links.
pub(super) struct NativeFocusFrame {
    domain: Weak<LocalFrameDomain>,
    token: u64,
}
impl NativeFocusFrame {
    fn Domain(&self) -> Option<Rc<LocalFrameDomain>> {
        self.domain.upgrade()
    }
    fn Events(&self) -> Option<FocusFrameRef> {
        self.Domain()?
            .FocusInteraction(self.token)?
            .FocusLocalFrameEvents()
    }
    fn ParentToken(&self) -> Option<u64> {
        self.Domain()?.Frame(self.token).map(|frame| frame.parent)
    }
}
impl FocusFrame for NativeFocusFrame {
    fn PageIdentity(&self) -> Option<Rc<()>> {
        self.IsAttached()
            .then(|| self.Domain().unwrap().focus_identity.clone())
    }
    fn IsLocalFrame(&self) -> bool {
        true
    }
    fn IsAttached(&self) -> bool {
        self.Domain().is_some_and(|domain| {
            if self.token == domain.root {
                domain
                    .page
                    .upgrade()
                    .is_some_and(|page| page.main.document.borrow().GetDocument().IsActive())
            } else {
                domain.Frame(self.token).is_some_and(|frame| {
                    frame.state.Lifecycle().GetState()
                        == dom::frame_lifecycle::FrameLifecycleState::Attached
                })
            }
        })
    }
    fn IsOutermostMainFrame(&self) -> bool {
        self.Domain()
            .is_some_and(|domain| self.token == domain.root)
    }
    fn HasView(&self) -> bool {
        self.IsAttached() && self.Events().is_some_and(|frame| frame.HasView())
    }
    fn Owner(&self) -> Option<dom::Element> {
        let domain = self.Domain()?;
        let frame = domain.Frame(self.token)?;
        domain
            .FocusInteraction(frame.parent)?
            .FocusElementOwner(frame.state.Owner()?.Id())
    }
    fn Document(&self) -> Option<FocusDocumentRef> {
        self.Events()?.Document()
    }
    fn LocalFrameRootDocument(&self) -> FocusDocumentRef {
        self.Top().Document().expect("attached local root Document")
    }
    fn Parent(&self) -> Option<FocusFrameRef> {
        self.Domain()?.FocusFrame(self.ParentToken()?)
    }
    fn Top(&self) -> FocusFrameRef {
        let domain = self.Domain().expect("live native FrameTree");
        domain.FocusFrame(domain.root).expect("native local root")
    }
    fn LocalFrameRoot(&self) -> FocusFrameRef {
        self.Top()
    }
    fn AdvanceFocusFromRemote(&self, _: FocusType, _: &FocusFrameRef) {
        unreachable!("native LocalFrame tree has no remote frame")
    }
    fn TraverseNext(&self) -> Option<FocusFrameRef> {
        let domain = self.Domain()?;
        if let Some(child) = domain.Children(self.token).first() {
            return domain.FocusFrame(child.state.Identity());
        }
        let mut token = self.token;
        loop {
            let frame = domain.Frame(token)?;
            let siblings = domain.Children(frame.parent);
            let offset = siblings
                .iter()
                .position(|child| child.state.Identity() == token)?;
            if let Some(next) = siblings.get(offset + 1) {
                return domain.FocusFrame(next.state.Identity());
            }
            token = frame.parent;
        }
    }
    fn IsDescendantOf(&self, frame: Option<&FocusFrameRef>) -> bool {
        let Some(frame) = frame else {
            return false;
        };
        let Some(domain) = self.Domain() else {
            return false;
        };
        let mut current = domain.FocusFrame(self.token);
        while let Some(candidate) = current {
            if Rc::ptr_eq(frame, &candidate) {
                return true;
            }
            current = candidate.Parent();
        }
        false
    }
    fn SetSelectionFrameIsFocused(&self, focused: bool) {
        if let Some(events) = self.Events() {
            events.SetSelectionFrameIsFocused(focused);
        }
    }
    fn DispatchWindowEvent(&self, event_type: &'static str, scope: &FocusDispatchScope<'_>) {
        if let Some(events) = self.Events() {
            events.DispatchWindowEvent(event_type, scope);
        }
    }
    fn DidFocus(&self) {
        if let Some(events) = self.Events() {
            events.DidFocus();
        }
    }
    fn StopAutoscroll(&self) {
        if let Some(events) = self.Events() {
            events.StopAutoscroll();
        }
    }
    fn StopAutoscrollWithScope(&self, scope: &FocusDispatchScope<'_>) {
        if let Some(events) = self.Events() {
            events.StopAutoscrollWithScope(scope);
        }
    }
    fn WillChangeInputMethodFocus(&self) {
        if let Some(events) = self.Events() {
            events.WillChangeInputMethodFocus();
        }
    }
    fn SelectionPageActivationChanged(&self) {
        if let Some(events) = self.Events() {
            events.SelectionPageActivationChanged();
        }
    }
}

pub(super) struct NativeFocusFrameTree {
    domain: Weak<LocalFrameDomain>,
    token: u64,
}
impl NativeFocusFrameTree {
    /// The FrameTree seen from the frame `token` (the root or a child).
    fn ForFrame(domain: &Rc<LocalFrameDomain>, token: u64) -> Rc<Self> {
        Rc::new(Self {
            domain: Rc::downgrade(domain),
            token,
        })
    }
}
impl FocusNavigationFrameTree for NativeFocusFrameTree {
    fn PageIdentity(&self) -> Rc<()> {
        self.domain
            .upgrade()
            .expect("native FrameTree")
            .focus_identity
            .clone()
    }
    fn Frame(&self) -> Option<FocusFrameRef> {
        self.domain.upgrade()?.FocusFrame(self.token)
    }
    fn Root(&self) -> Option<FocusFrameRef> {
        let domain = self.domain.upgrade()?;
        domain.FocusFrame(domain.root)
    }
    fn Parent(&self) -> Option<FocusFrameRef> {
        self.Frame()?.Parent()
    }
    fn Owner(&self) -> Option<dom::Element> {
        self.Frame()?.Owner()
    }
    fn TraverseNext(&self) -> Option<FocusFrameRef> {
        self.Frame()?.TraverseNext()
    }
    fn ContentFrame(&self, owner_node: u64) -> Option<FocusFrameRef> {
        let domain = self.domain.upgrade()?;
        let document = domain.Document(self.token)?;
        let document = document.borrow();
        let document = document.GetDocument();
        let node = document.FindNodeById(owner_node)?;
        let child = document.ContentFrame(node)?;
        domain.FocusFrame(child.State().Identity())
    }
    fn Controller(&self) -> Option<Rc<FocusController>> {
        self.domain.upgrade()?.FocusControllerOwner()
    }
}
impl NativeFocusFrameTree {
    /// The Page's Document with this identity as a focus event destination
    /// (FrameFocusEmbedder::DocumentEvents).
    fn DocumentEvents(&self, identity: u128) -> Option<Rc<FocusDocumentEventTarget>> {
        let domain = self.domain.upgrade()?;
        let tokens = std::iter::once(domain.root)
            .chain(domain.frames.borrow().keys().copied().collect::<Vec<_>>());
        for token in tokens {
            let Some(document) = domain.Document(token) else {
                continue;
            };
            if document.borrow().GetDocument().RootHandle().Identity() == identity {
                return domain.FocusInteraction(token)?.FocusDocumentEventTarget();
            }
        }
        None
    }
}
impl LocalFrameDomain {
    pub(super) fn FocusInteraction(&self, token: u64) -> Option<interaction::Interaction<'static>> {
        if token == self.root {
            return self.page.upgrade()?.RootInteraction();
        }
        let frame = self.Frame(token)?;
        let runtime = frame.runtime.borrow().clone()?;
        Some(runtime.frame_interaction.get()?.engine.clone())
    }
    pub(super) fn FocusFrame(self: &Rc<Self>, token: u64) -> Option<FocusFrameRef> {
        if token != self.root && self.Frame(token).is_none() {
            return None;
        }
        let frame = self
            .focus_frames
            .borrow_mut()
            .entry(token)
            .or_insert_with(|| {
                Rc::new(NativeFocusFrame {
                    domain: Rc::downgrade(self),
                    token,
                })
            })
            .clone();
        Some(frame)
    }
    pub(super) fn RootPointToFrame(
        &self,
        token: u64,
        point: gfx::Point,
    ) -> Option<gfx::Point> {
        let point = self.RootPointToFrameFloat(
            token,
            gfx::PointF::new(point.x() as f32, point.y() as f32),
        )?;
        Some(gfx::Point::new(
            point.x().round() as i32,
            point.y().round() as i32,
        ))
    }
    pub(super) fn EnsureFocusLayout(&self, token: u64) -> io::Result<()> {
        let page = self
            .page
            .upgrade()
            .ok_or_else(|| io::Error::other("detached local root"))?;
        if token == self.root {
            page.EnsureLayoutOutput();
            return Ok(());
        }
        let frame = self
            .Frame(token)
            .ok_or_else(|| io::Error::other("detached LocalFrame"))?;
        self.EnsureFocusLayout(frame.parent)?;
        let runtime = frame
            .runtime
            .borrow()
            .clone()
            .ok_or_else(|| io::Error::other("detached child Document"))?;
        let size = self
            .WithParentLayout(&frame, |layout| {
                layout
                    .Query().Output()
                    .and_then(|output| output.Node(frame.state.Owner()?.Id()))
                    .and_then(|node| node.EmbeddedChildFrameSize())
            })
            .ok_or_else(|| io::Error::other("child frame owner has no LayoutObject"))?;
        if let Some(interaction) = self.FocusInteraction(token) {
            interaction::forms::RefreshControlValidity(
                &runtime.doc.document.Handle(),
                &interaction.FormControlState(),
            )
            .map_err(|error| {
                io::Error::other(format!(
                    "child constraint-validation service required: {error:?}"
                ))
            })?;
        }
        runtime.UpdateFocusLayout(size, &page)
    }
}

/// One LocalFrame as a binding service holds it: the main frame (whose
/// Document lives in the PageState) or a child frame's runtime. Every
/// binding service of the frame (focus, FrameSelection) resolves its live
/// owners through this one handle, so each reaches its own frame's
/// `FrameDocument` the same way.
#[derive(Clone)]
pub(super) struct LocalFrameBinding {
    page: Weak<PageState>,
    child: Option<(Weak<LocalFrame>, Weak<LocalFrameRuntime>)>,
}
/// The live owners of a `LocalFrameBinding`.
pub(super) struct LocalFrameOwners {
    pub(super) page: Rc<PageState>,
    pub(super) child: Option<(Rc<LocalFrame>, Rc<LocalFrameRuntime>)>,
}
impl LocalFrameBinding {
    pub(super) fn Root(page: Weak<PageState>) -> Self {
        Self { page, child: None }
    }
    pub(super) fn Child(frame: &Rc<LocalFrame>, runtime: &Rc<LocalFrameRuntime>) -> Self {
        Self {
            page: frame
                .domain
                .upgrade()
                .map_or_else(Weak::new, |domain| domain.page.Downgrade()),
            child: Some((Rc::downgrade(frame), Rc::downgrade(runtime))),
        }
    }
    /// The live owners; a child whose Document was replaced has none.
    pub(super) fn Owners(&self) -> Option<LocalFrameOwners> {
        let child = match &self.child {
            Some((frame, runtime)) => {
                let frame = frame.upgrade()?;
                let runtime = runtime.upgrade()?;
                if !frame.IsCurrentRuntime(&runtime) {
                    return None;
                }
                Some((frame, runtime))
            }
            None => None,
        };
        let page = match &child {
            Some((frame, _)) => frame.domain.upgrade()?.page.upgrade()?,
            None => self.page.upgrade()?,
        };
        Some(LocalFrameOwners { page, child })
    }
    /// The native FrameTree and this frame's identity in it.
    pub(super) fn Domain(&self) -> Option<(Rc<LocalFrameDomain>, u64)> {
        match &self.child {
            Some((frame, _)) => {
                let frame = frame.upgrade()?;
                Some((frame.domain.upgrade()?, frame.state.Identity()))
            }
            None => {
                let domain = self.page.upgrade()?.local_frames.get()?.clone();
                let root = domain.root;
                Some((domain, root))
            }
        }
    }
}
impl LocalFrameOwners {
    /// The frame's Document and per-document engines.
    pub(super) fn Doc(&self) -> &Rc<FrameDocument> {
        self.child
            .as_ref()
            .map_or(&self.page.main, |(_, runtime)| &runtime.doc)
    }
    /// The frame's identity in the native FrameTree.
    pub(super) fn Token(&self) -> u64 {
        self.child
            .as_ref()
            .map_or(self.page.local_frames.get().unwrap().root, |(frame, _)| {
                frame.state.Identity()
            })
    }
    /// The frame needs a lifecycle update. The main frame's LocalFrameView
    /// is the Page's (PageState::ScheduleFrame); a child frame's schedules
    /// through the frame tree.
    pub(super) fn MarkDirty(&self) {
        match &self.child {
            Some((frame, _)) => frame.MarkNavigationDirty(),
            None => self.page.ScheduleFrame(),
        }
    }
    /// Document::UpdateStyleAndLayout for this frame. The main frame runs the
    /// Page lifecycle; a child runs its own LocalFrameView under its parents'.
    pub(super) fn EnsureLayoutOutput(&self) {
        match &self.child {
            Some((frame, runtime)) => frame.EnsureFocusLayout(runtime),
            None => self.page.EnsureLayoutOutput(),
        }
    }
    /// The scroll result of a ScrollRectToVisible over this frame's Layout.
    pub(super) fn ApplyNativeScrollResult(&self, result: layout::values::NativeScrollResult) {
        match &self.child {
            Some((frame, runtime)) => frame.ApplyNativeScrollResult(runtime, result),
            None => self.page.ApplyNativeScrollResult(result),
        }
    }
}

/// One LocalFrame's focus host (`LocalFrameFocusHost`, `FrameFocusEmbedder`)
/// over the frame's own owners. Interaction reads Layout, updates snap areas
/// and runs the Document focus leaves itself; this assembly only lends the
/// frame's LayoutEngine, enters its lifecycle barrier and routes the Page /
/// embedder effects.
pub(super) struct LocalFrameFocusServices {
    frame: LocalFrameBinding,
}
impl LocalFrameFocusServices {
    pub(super) fn Root(page: Weak<PageState>) -> Rc<Self> {
        Rc::new(Self {
            frame: LocalFrameBinding::Root(page),
        })
    }
    pub(super) fn Child(frame: &Rc<LocalFrame>, runtime: &Rc<LocalFrameRuntime>) -> Rc<Self> {
        Rc::new(Self {
            frame: LocalFrameBinding::Child(frame, runtime),
        })
    }
}
impl LocalFrameFocusHost for LocalFrameFocusServices {
    fn WithLayout(&self, read: &mut dyn FnMut(&layout::LayoutEngine)) -> bool {
        let Some(owners) = self.frame.Owners() else {
            return false;
        };
        let doc = owners.Doc();
        // Focus navigation reads each LayoutObject's node on the document's
        // sequence (LayoutObject::GetNode).
        let _document_lease = super::LeaseLayoutDocument(&doc.document);
        let layout = doc.layout.borrow();
        read(&*layout);
        true
    }
    fn WithLayoutMut(&self, write: &mut dyn FnMut(&mut layout::LayoutEngine)) -> bool {
        let Some(owners) = self.frame.Owners() else {
            return false;
        };
        let mut layout = owners.Doc().layout.borrow_mut();
        write(&mut *layout);
        true
    }
    fn HasView(&self) -> bool {
        self.frame.Owners().is_some_and(|owners| {
            let doc = owners.Doc();
            let active = doc.document.borrow().GetDocument().IsActive();
            // Kept: the main frame alone also waits for its first layout
            // output; a child frame's view exists once its Document is
            // active.
            active
                && (owners.child.is_some() || doc.layout.borrow().Query().Output().is_some())
        })
    }
    fn IsPageFocused(&self) -> bool {
        self.frame
            .Owners()
            .is_some_and(|owners| owners.page.page_focused.get())
    }
    fn FrameTree(&self) -> Option<Rc<dyn FocusNavigationFrameTree>> {
        let (domain, token) = self.frame.Domain()?;
        Some(NativeFocusFrameTree::ForFrame(&domain, token))
    }
    fn PageFocusTarget(
        &self,
        node: u64,
    ) -> Option<(Rc<FocusController>, FocusFrameRef, dom::Element)> {
        self.frame.Owners()?;
        let (domain, token) = self.frame.Domain()?;
        let controller = domain.FocusControllerOwner()?;
        Some((
            controller,
            domain.FocusFrame(token)?,
            domain.FocusInteraction(token)?.FocusElementOwner(node)?,
        ))
    }
    fn CanTakeFocus(&self, _: FocusType) -> bool {
        // Browser chrome does not participate in this Page's focus traversal.
        false
    }
    fn TakeFocus(&self, _: FocusType) {
        debug_assert!(false, "TakeFocus requires CanTakeFocus");
    }
    fn FrameEffect(&self, effect: FocusNavigationFrameEffect) {
        let Some(owners) = self.frame.Owners() else {
            return;
        };
        match effect {
            FocusNavigationFrameEffect::SelectionFrameIsFocused(_)
            | FocusNavigationFrameEffect::DidFocus
            | FocusNavigationFrameEffect::WillChangeInputMethodFocus => {
                // These source notifications have no separate embedder owner;
                // DOM focus state is canonical and its own changes schedule
                // the frame (FocusedElementChanged, SetCaretEnabled).
            }
            FocusNavigationFrameEffect::StopAutoscroll => {
                // EventHandler::StopAutoscroll (event_handler.cc) stops the
                // Page's AutoscrollController. Kept main-frame only: the
                // native autoscroll producer runs over the main frame's
                // Document.
                if owners.child.is_none() {
                    if let Some(owner) = owners.page.mouse_autoscroll.borrow().upgrade() {
                        use interaction::embedder::scroll::ScrollAutoscrollController;
                        owner.StopAutoscroll();
                    }
                }
            }
            FocusNavigationFrameEffect::SelectionPageActivationChanged => owners.MarkDirty(),
        }
    }
    fn StopAutoscroll(&self, scope: &FocusDispatchScope<'_>) {
        let Some(owners) = self.frame.Owners() else {
            return;
        };
        if owners.child.is_some() {
            // A child frame has no native autoscroll producer.
            return;
        }
        let owner = owners.page.mouse_autoscroll.borrow().upgrade();
        if let Some(owner) = owner {
            owner.StopAutoscrollWithNodeRelease(&|node| {
                if let Some(events) = scope.focus_events {
                    events.StopNodeAutoscroll(node);
                }
            });
        }
    }
    fn HandleInterestForHoverOrFocus(&self, _: u64, _: bool) {
        // InterestTargetController is not enabled by this embedding.
    }
    fn ApplyNativeScrollResult(&self, result: layout::values::NativeScrollResult) {
        if let Some(owners) = self.frame.Owners() {
            owners.ApplyNativeScrollResult(result);
        }
    }
    fn FocusedElementChanged(&self, old: Option<u64>, new: Option<u64>, focus_type: FocusType) {
        let Some(owners) = self.frame.Owners() else {
            return;
        };
        owners.page.ValidationMessageFocusChanged(new);
        owners.MarkDirty();
        // ChromeClient::FocusedElementChanged (Document::SetFocusedElement).
        // Kept main-frame only: the PageClient reads the node ids against the
        // main frame's Document.
        if owners.child.is_none() {
            owners
                .page
                .client
                .borrow_mut()
                .DidChangeFocusedElement(old, new, focus_type);
        }
    }
}
impl FrameFocusEmbedder for LocalFrameFocusServices {
    fn FrameSelectionHost(
        &self,
    ) -> Rc<dyn interaction::embedder::editing::PageFrameSelectionHost> {
        super::frame_selection_host::ResidentFrameSelectionHost::For(self.frame.clone())
    }
    fn DocumentEvents(&self, identity: u128) -> Option<Rc<FocusDocumentEventTarget>> {
        let (domain, token) = self.frame.Domain()?;
        NativeFocusFrameTree::ForFrame(&domain, token).DocumentEvents(identity)
    }
}
impl LocalFrame {
    pub(super) fn IsCurrentRuntime(&self, runtime: &Rc<LocalFrameRuntime>) -> bool {
        self.state.Lifecycle().GetState() == dom::frame_lifecycle::FrameLifecycleState::Attached
            && self
                .runtime
                .borrow()
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(current, runtime))
    }
    pub(super) fn EnsureFocusLayout(&self, runtime: &Rc<LocalFrameRuntime>) {
        if !self.IsCurrentRuntime(runtime) {
            return;
        }
        let Some(domain) = self.domain.upgrade() else {
            return;
        };
        if let Err(error) = domain.EnsureFocusLayout(self.state.Identity()) {
            if let Some(page) = domain.page.upgrade() {
                page.client.borrow_mut().DidFail(&error.to_string());
            }
        }
    }
    pub(super) fn ApplyNativeScrollResult(
        &self,
        runtime: &Rc<LocalFrameRuntime>,
        result: layout::values::NativeScrollResult,
    ) {
        if !self.IsCurrentRuntime(runtime) {
            return;
        }
        // `result.offsets` already moved the child's resident
        // PaintLayerScrollableAreas, the offsets' only owners; each moved
        // scroller's event is enqueued on the child's own Document
        // (EnqueueScrollEventIfNeeded -> Document::EnqueueScrollEventForNode),
        // as the main frame's PageState::ApplyNativeScrollResult does.
        for update in &result.offsets {
            runtime.doc.document.EnqueueScrollEventForScroller(update.node_id);
        }
        for request in result.programmatic_requests {
            self.SetProgrammaticScrollOffset(
                runtime,
                request.node_id,
                Offset {
                    x: request.offset.x() as f64,
                    y: request.offset.y() as f64,
                },
                if request.behavior
                    == layout_style::style::scroll_enums::mojom::blink::ScrollBehavior::kSmooth
                {
                    ViewportScrollBehavior::Smooth
                } else {
                    ViewportScrollBehavior::Instant
                },
                request.source_type,
            );
        }
        if result.did_scroll {
            runtime.doc.document.borrow_mut().InvalidatePaint();
            self.MarkNavigationDirty();
        }
    }
    pub(super) fn DetachFocus(&self) {
        let Some(domain) = self.domain.upgrade() else {
            return;
        };
        let controller = domain.FocusControllerOwner();
        if let (Some(controller), Some(frame)) =
            (controller, domain.FocusFrame(self.state.Identity()))
        {
            controller.FrameDetached(&frame);
        }
    }
    pub(super) fn SelectOwnerInParentIfFullySelected(&self, runtime: &Rc<LocalFrameRuntime>) {
        if !self.IsCurrentRuntime(runtime) {
            return;
        }
        let Some(domain) = self.domain.upgrade() else {
            return;
        };
        interaction::embedder::editing::SelectFrameElementInParentIfFullySelected(
            &NativeFrameOwnerSelection { frame: self, runtime, domain },
        );
    }
}

/// Source FrameSelection's parent-selection leaves over original native
/// owners. Only the selected owner's identity survives focus listener reentry.
struct NativeFrameOwnerSelection<'a> {
    frame: &'a LocalFrame,
    runtime: &'a Rc<LocalFrameRuntime>,
    domain: Rc<LocalFrameDomain>,
}
struct NativeParentSelectionOwner {
    token: u64,
    document: Rc<DocumentEngine>,
    document_identity: dom::Node,
    element: dom::Node,
    parent: dom::Node,
}
impl interaction::embedder::editing::FrameOwnerSelectionSource
    for NativeFrameOwnerSelection<'_>
{
    type Frame = u64;
    type Owner = NativeParentSelectionOwner;
    fn Parent(&self) -> Option<u64> {
        self.domain
            .FocusFrame(self.frame.parent)
            .map(|_| self.frame.parent)
    }
    fn HasPage(&self) -> bool {
        self.domain.page.upgrade().is_some()
    }
    fn SelectionIsRange(&self) -> bool {
        let owner = self.runtime.doc.document.borrow();
        interaction::embedder::editing::CurrentDOMSelectionForFocus(
            owner.GetDocument(),
            &self.runtime.doc.editing.selections,
        )
        .is_some_and(|selection| selection.anchor != selection.focus)
    }
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        self.runtime.doc.document.borrow().GetDocument().Lifecycle().clone()
    }
    fn VisibleSelectionCoversDocument(&self) -> bool {
        if !self.frame.IsCurrentRuntime(self.runtime) {
            return false;
        }
        let layout = self.runtime.doc.layout.borrow();
        let Some(output) = layout.Query().Output() else {
            return false;
        };
        let owner = self.runtime.doc.document.borrow();
        let document = owner.GetDocument();
        let _document_lease = layout::lifecycle::DocumentLease::new(document);
        let selection = interaction::embedder::editing::CurrentDOMSelectionForFocus(
            document,
            &self.runtime.doc.editing.selections,
        );
        interaction::embedder::editing::VisibleDOMSelectionCoversDocumentForFocus(
            document, output, selection,
        )
    }
    fn LocalParentOwner(&self, parent: &u64) -> Option<Self::Owner> {
        if !self.domain.FocusFrame(*parent)?.IsLocalFrame() {
            return None;
        }
        let document = self.domain.Document(*parent)?;
        let element = self.frame.state.Owner()?;
        let (document_identity, parent) = {
            let owner = document.borrow();
            let document = owner.GetDocument();
            let element_index = document.FindNodeById(element.Id())?;
            if document.NodeHandle(element_index) != element {
                return None;
            }
            (
                document.RootHandle(),
                document.NodeHandle(document.Node(element_index).Parent()?),
            )
        };
        Some(NativeParentSelectionOwner {
            token: self.frame.parent,
            document,
            document_identity,
            element,
            parent,
        })
    }
    fn UpdateOwnerDocumentStyleAndLayout(&self, owner: &Self::Owner) -> bool {
        match self.domain.EnsureFocusLayout(owner.token) {
            Ok(()) => true,
            Err(error) => {
                if let Some(page) = self.domain.page.upgrade() {
                    page.client.borrow_mut().DidFail(&error.to_string());
                }
                false
            }
        }
    }
    fn OwnerParentIsEditable(&self, owner: &Self::Owner) -> bool {
        let document = owner.document.borrow();
        let document = document.GetDocument();
        document
            .FindNodeById(owner.parent.Id())
            .is_some_and(|parent| {
                document.NodeHandle(parent) == owner.parent && document.IsEditableForEditing(parent)
            })
    }
    fn FocusParent(&self, parent: &u64) -> bool {
        let controller = self.domain.FocusControllerOwner();
        let Some(controller) = controller else {
            return false;
        };
        let Some(parent) = self.domain.FocusFrame(*parent) else {
            return false;
        };
        let Some(events) = self
            .domain
            .FocusInteraction(self.frame.state.Identity())
            .and_then(|engine| engine.FocusDocumentEventTarget())
            .map(|owner| owner.FocusEvents())
        else {
            return false;
        };
        controller.SetFocusedFrameWithScope(
            Some(parent),
            true,
            &FocusDispatchScope {
                focus_events: Some(events.as_ref()),
                ..Default::default()
            },
        );
        true
    }
    fn OwnerIsConnectedToParentDocument(&self, owner: &Self::Owner, parent: &u64) -> bool {
        let Some(current) = self.domain.Document(*parent) else {
            return false;
        };
        if !Rc::ptr_eq(&current, &owner.document) {
            return false;
        }
        let current = current.borrow();
        let document = current.GetDocument();
        document.RootHandle() == owner.document_identity
            && document
                .FindNodeById(owner.element.Id())
                .is_some_and(|element| {
                    document.NodeHandle(element) == owner.element
                        && document.IsConnectedToDocument(element)
                        && document.NodeDocumentHandle(element) == document.RootHandle()
                })
    }
    fn SelectOwnerInParent(&self, owner: &Self::Owner, parent: &u64) {
        if let Some(selection) = self
            .domain
            .FocusInteraction(*parent)
            .and_then(|engine| engine.FrameSelectionOwner())
        {
            selection.SelectFrameOwnerElement(owner.element);
        }
    }
}

impl LocalFrameRuntime {
    fn FrameMediaValues(
        &self,
        page: &PageState,
    ) -> style::media_queries::media_values_cached::MediaValuesCachedData {
        crate::page::lifecycle::style_step::MediaValuesForLayout(
            &self.constraints.borrow(),
            page.preferred_color_scheme.get(),
            page.forced_colors.get(),
        )
    }
    /// StyleEngine::StyleEngine / the Document attaching to this frame: bind
    /// the Page's CSSFontSelector and this frame's LayoutTheme and MediaValues
    /// (crate::page::lifecycle::style_step::AttachStyleEnvironment).
    pub(super) fn AttachStyleEnvironment(&self, page: &PageState) {
        let media = self.FrameMediaValues(page);
        let _ = crate::page::lifecycle::style_step::AttachStyleEnvironment(
            &mut self.doc.style.borrow_mut(),
            &mut self.doc.document.borrow_mut(),
            &self.constraints.borrow(),
            media,
            &page.style_font_metrics,
        );
    }
    /// Document::MediaQueryAffectingValueChanged (core/dom/document.cc:1204-1211) for
    /// this frame's Document.
    pub(super) fn MediaQueryAffectingValueChanged(&self, page: &PageState) {
        let media = self.FrameMediaValues(page);
        let _ = crate::page::lifecycle::style_step::MediaQueryAffectingValueChanged(
            &mut self.doc.style.borrow_mut(),
            &mut self.doc.document.borrow_mut(),
            media,
        );
    }
    /// The child Document's style update: Document::UpdateStyleAndLayoutTree's
    /// style half (document.cc:2630-2670), StyleEngine::Update over the frame's live
    /// Document. The frame's MediaValues, native theme and the Page's shared
    /// CSSFontSelector already reached its StyleEngine at their change points
    /// (AttachStyleEnvironment, MediaQueryAffectingValueChanged). Returns
    /// false while a font-relative metric is still pending
    /// (DocumentStyleError::FontPending).
    pub(super) fn UpdateStyle(
        &self,
        page: &PageState,
        document: &mut dom::DOM,
        constraints: &ConstraintSpace,
    ) -> bool {
        let mut style = self.doc.style.borrow_mut();
        page.style_font_metrics.Update(constraints);
        // ComputedStyle allocation stays on the owner thread's cppgc heap
        // scope; see PageState::ResolveStyles.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        let complete = match style.Update(document) {
            Ok(_) => true,
            Err(style::DocumentStyleError::FontPending) => false,
            Err(error) => panic!("StyleEngine update failed: {error}"),
        };
        heap_scope.DeferCollection();
        complete
    }
    pub(super) fn UpdateFocusLayout(
        &self,
        size: gfx::Size,
        page: &PageState,
    ) -> io::Result<()> {
        let pending =
            std::mem::take(&mut *self.pending_text_overflow_layout_invalidations.borrow_mut());
        let invalidated = {
            let mut layout = self.doc.layout.borrow_mut();
            let owner = self.doc.document.borrow();
            pending.into_iter().fold(false, |changed, node| {
                layout.Apply(owner.GetDocument(), layout::mutation::LayoutMutation::Selection(
                    layout::queries::selection::SelectionMutation::InvalidateTextOverflowLayoutForNode {
                        node_id: node,
                    },
                ))
                .layout
                    || changed
            })
        };
        let lifecycle = self.doc.document.borrow().GetDocument().Lifecycle().clone();
        let changed = self.doc.view.size.replace(size) != size;
        if changed {
            lifecycle.ScheduleVisualUpdate();
        }
        if invalidated {
            lifecycle.ScheduleLayout();
        }
        let needs_update = invalidated
            || changed
            || !self.doc.document.borrow().GetStyleImpact().IsEmpty()
            || self.doc.layout.borrow().Query().Output().is_none();
        if needs_update {
            let mut constraints = self.constraints.borrow_mut();
            constraints.available_size = layout::values::Size {
                width: size.width() as f64,
                height: size.height() as f64,
            };
            constraints.viewport = Some(
                layout::values::ViewportGeometry {
                    size: layout::values::IntSize {
                        width: size.width(),
                        height: size.height(),
                    },
                    ..Default::default()
                },
            );
            let mut document = self.doc.document.borrow_mut();
            // LocalFrameView::SetLayoutSizeInternal -> Document::
            // MediaQueryAffectingValueChanged(kViewport): the frame size just
            // written reaches the child StyleEngine's MediaValues
            // (StyleEngine ignores an unchanged value).
            let _ = crate::page::lifecycle::style_step::MediaQueryAffectingValueChanged(
                &mut self.doc.style.borrow_mut(),
                &mut document,
                crate::page::lifecycle::style_step::MediaValuesForLayout(
                    &constraints,
                    page.preferred_color_scheme.get(),
                    page.forced_colors.get(),
                ),
            );
            lifecycle.EnsureStateAtMost(dom::document_lifecycle::LifecycleState::StyleClean);
            lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::InStyleRecalc);
            if !self.UpdateStyle(page, &mut document, &constraints) {
                return Err(io::Error::other("child document font preparation required"));
            }
            lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::StyleClean);
            // SelectType's text/style lifecycle runs after the canonical
            // Style/DOM loans and before Layout consumes those same owners.
            drop(document);
            dom::attribute_lifecycle::DrainAttributeLifecycle(&self.doc.document.Handle());
            let mut document = self.doc.document.borrow_mut();
            lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::InPerformLayout);
            crate::page::lifecycle::layout_step::LayoutDocumentWithEngine(
                &mut self.doc.layout.borrow_mut(),
                &mut document,
                &self.doc.interaction_state.borrow(),
                &constraints,
            );
            lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::AfterPerformLayout);
            lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
            self.doc.view.DidLayout();
        }
        if needs_update {
            self.doc.view
                .revision
                .set(self.doc.view.revision.get().wrapping_add(1));
        }
        Ok(())
    }
}

/// LocalFrame's Document owns input and form state before a Window realm is
/// materialized. Script bindings project these same owners; the realm never
/// creates a second EventHandler, pointer, mouse or selection state.
pub(super) struct FrameInteraction {
    pub(super) engine: interaction::Interaction<'static>,
    pub(super) pending_submissions:
        Rc<RefCell<std::collections::VecDeque<interaction::output::PreparedFormSubmission>>>,
    pub(super) controller: Rc<interaction::embedder::forms::PageFormController>,
}
impl LocalFrameRuntime {
    pub(super) fn InstallFrameInteraction(self: &Rc<Self>, frame: &Rc<LocalFrame>) {
        let effect_frame = Rc::downgrade(frame);
        let effect_runtime = Rc::downgrade(self);
        let pending_submissions = Rc::new(RefCell::new(std::collections::VecDeque::new()));
        let effect_pending = pending_submissions.clone();
        let engine = interaction::Interaction::WithSelectionState(
            Rc::new(move |output| {
                let (Some(frame), Some(runtime)) =
                    (effect_frame.upgrade(), effect_runtime.upgrade())
                else {
                    return;
                };
                if !frame.IsCurrentRuntime(&runtime) {
                    return;
                }
                match output {
                    interaction::output::InteractionOutput::DocumentMutation(mutation) => {
                        runtime
                            .doc.document
                            .ApplyDOMMutation(&mutation)
                            .unwrap_or_else(|error| std::panic::panic_any(error));
                        frame.MarkNavigationDirty();
                    }
                    interaction::output::InteractionOutput::StateMutation(mutation) => {
                        *runtime.doc.interaction_state.borrow_mut() = mutation.state;
                        if let Some(window) = frame
                            .navigation
                            .borrow()
                            .window
                            .clone()
                            .filter(|window| Rc::ptr_eq(&window.document, &runtime.doc.document))
                        {
                            if let Ok(mut bindings) = window.web_api.DOMBindings().try_borrow_mut()
                            {
                                bindings.SetFocusedNode(
                                    mutation.state.focused_element.map(dom::Element::Id),
                                );
                            }
                        }
                        runtime
                            .doc.document
                            .borrow_mut()
                            .GetDocumentMut()
                            .StyleStateMut()
                            .impact
                            .Merge(dom::style_state::StyleUpdateImpact {
                                paint: true,
                                ..Default::default()
                            });
                        frame.MarkNavigationDirty();
                    }
                    interaction::output::InteractionOutput::Effect(effect) => {
                        frame.ApplyFrameInteractionEffect(&runtime, &effect_pending, effect);
                    }
                }
            }),
            None,
            self.doc.editing.selections.clone(),
            frame
                .domain
                .upgrade()
                .and_then(|domain| domain.page.upgrade())
                .expect("LocalFrame input clock")
                .InteractionEventClock(),
        );
        // LocalFrame::DidAttachDocument: the Page's engine fans the frame's
        // Document out to every unit before anything binds over it.
        let page = frame
            .domain
            .upgrade()
            .and_then(|domain| domain.page.upgrade())
            .expect("LocalFrame interaction installs in a live Page");
        page.interaction_engine
            .AttachFrame(frame.state.Identity(), engine.clone());
        page.interaction_engine
            .DidBindDocument(frame.state.Identity(), false, &self.doc.document.Handle());
        self.BindNativeInput(frame, &engine);
        if let Some(domain) = frame.domain.upgrade() {
            engine.Bind(interaction::mutation::InteractionBinding::FormNavigationPreparation(
                Some(Rc::new(super::local_frame_navigation::FormNavigationPreparation::new(
                    &domain,
                    frame.state.Identity(),
                ))),
            ));
        }
        engine
            .FormControlState()
            .SetValidationPatternEngine(webapi::form_validation::CreateValidationPatternEngine());
        let lifecycle = self.doc.document.borrow().GetDocument().Lifecycle().clone();
        super::lifecycle::LocalFrameView::Install(
            super::lifecycle::LocalFrameView::Child(Rc::downgrade(frame), Rc::downgrade(self)),
            &lifecycle,
        );
        let services = LocalFrameFocusServices::Child(frame, self);
        let focus_frame = Rc::downgrade(frame);
        assert!(engine.Bind(interaction::mutation::InteractionBinding::FocusNavigation {
            host: services.clone(),
            embedder: services,
            policy: interaction::embedder::focus::FocusNavigationPolicy {
                tabs_to_links: true,
                spatial_navigation_enabled: false
            },
            effects: Rc::new(move |_| {
                if let Some(frame) = focus_frame.upgrade() {
                    frame.MarkNavigationDirty();
                }
            }),
        }));
        let controller = interaction::embedder::forms::PageFormController::Install(
            self.doc.document.Handle(),
            engine.clone(),
        );
        let task_frame = Rc::downgrade(frame);
        let task_runtime = Rc::downgrade(self);
        controller.SetTaskRunner(Rc::new(move |task| {
            let Some(frame) = task_frame.upgrade() else {
                return;
            };
            if let Some(domain) = frame.domain.upgrade() {
                domain
                    .form_state_tasks
                    .borrow_mut()
                    .push_back((task_runtime.clone(), task));
            }
        }));
        if let Some(reader) = page.native_file_reader.borrow().clone() {
            controller.SetFileReader(reader);
        }
        if let Some(ring) = page.kill_ring.borrow().clone() {
            engine.Bind(interaction::mutation::InteractionBinding::KillRing(ring));
        }
        assert!(self
            .frame_interaction
            .set(FrameInteraction {
                engine,
                pending_submissions,
                controller
            })
            .is_ok());
    }
}
impl LocalFrameDomain {
    pub(super) fn RunFormStateTask(&self) {
        let task = self.form_state_tasks.borrow_mut().pop_front();
        if let Some((runtime, task)) = task {
            let Some(runtime) = runtime
                .upgrade()
                .filter(|runtime| runtime.doc.document.borrow().GetDocument().IsActive())
            else {
                return;
            };
            task();
            let frame = self
                .frames
                .borrow()
                .values()
                .find(|frame| frame.IsCurrentRuntime(&runtime))
                .cloned();
            if let Some(frame) = frame {
                if let Some(engine) = self.FocusInteraction(frame.state.Identity()) {
                    runtime.CompleteNoScriptFormSubmissions(&frame, &engine);
                }
            }
        }
    }
}

impl LocalFrameDomain {
    pub(super) fn DocumentFocusState(
        &self,
        token: u64,
        document_node: dom::Node,
    ) -> Option<webapi::dom_bindings::DocumentFocusState> {
        let page = self.page.upgrade()?;
        let document = self.Document(token)?;
        if document.borrow().GetDocument().RootHandle() != document_node {
            return None;
        }
        let engine = self.FocusInteraction(token)?;
        Some(webapi::dom_bindings::DocumentFocusState {
            active_element: engine.Query().DocumentActiveElementNode(),
            has_focus: engine
                .Query()
                .DocumentHasFocus(page.page_focused.get(), page.page_focused.get()),
        })
    }
}
