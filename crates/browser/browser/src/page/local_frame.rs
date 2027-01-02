//! The main LocalFrame owns the Page's hierarchy of nested browsing contexts.
//! Source frame.cc:520-560,591-641;
//! web_local_frame_impl.cc:2391-2517; local_frame.cc:425-507.
use super::*;
use dom::{
    content_frames::{ContentFrameSource, ContentFrameState},
    frame_lifecycle::FrameLifecycleState,
    frame_owner_loading::{FrameOwnerLoadError, FrameOwnerPolicy, FrameOwnerResourceRequest},
    };
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_FRAME_TOKEN: AtomicU64 = AtomicU64::new(1);
fn NewFrameToken() -> u64 {
    NEXT_FRAME_TOKEN.fetch_add(1, Ordering::Relaxed)
}

pub(super) use super::session_history::FrameSessionHistory;
/// core/frame/local_frame.h. The main frame and every child frame are this
/// type with the same fields; the main frame differs only by having no
/// parent and no owner element (its client's embedder binding is the
/// host's WebLocalFrameClient).
pub(super) struct LocalFrame {
    pub(super) state: ContentFrameState,
    pub(super) page: super::frame_api::WeakPage,
    pub(super) parent: u64,
    pub(super) navigation_lifecycle: Rc<
        interaction::embedder::navigation::FrameNavigationLifecycle,
    >,
    pub(super) owner_document: Weak<dyn document::engine::IDocumentEngine>,
    /// Frame::InsertAfter / Frame::RemoveChild (frame.cc). The parent token
    /// above lets a child walk up without creating a strong reference cycle.
    children: RefCell<Vec<Rc<LocalFrame>>>,
    pub name: RefCell<Rc<[u16]>>,
    pub(super) unique_name: RefCell<navigation_history::unique_name::UniqueNameHelper>,
    pub(super) generation: Cell<u64>,
    // Only InstallPreparedDocument writes these slots. The document is
    // published last, after the other engines and their clients are ready.
    pub(super) document: RefCell<Option<Rc<dyn document::engine::IDocumentEngine>>>,
    pub(super) style: RefCell<Option<Rc<RefCell<dyn IStyleEngine>>>>,
    pub(super) layout: RefCell<Option<Rc<RefCell<dyn ILayoutEngine>>>>,
    pub(super) animation: RefCell<Option<Rc<RefCell<Box<dyn animation::IAnimationEngine>>>>>,
    pub(super) document_clients: RefCell<Option<Rc<super::document_engines::DocumentBindings>>>,
    pub(super) pending_policy: RefCell<Option<FrameOwnerPolicy>>,
    pub(super) loading_client:
        std::cell::OnceCell<Rc<dyn dom::frame_owner_loading::FrameOwnerLoadingClient>>,
    /// LocalFrame::Loader (core/loader/frame_loader.h): the frame's
    /// FrameLoader (its DocumentLoader, provisional navigation, parent
    /// load-event delay and loading state), set by FrameLoader::Init.
    pub(super) loader: std::cell::OnceCell<Rc<dyn loader::IFrameLoaderEngine>>,
    /// LocalFrame::Client: the frame's one LocalFrameClientImpl.
    pub(super) client: std::cell::OnceCell<Rc<super::local_frame_client::LocalFrameClientImpl>>,
    /// LocalFrame's WindowProxyManager.
    pub(super) window_proxy: Rc<script_runner::window_proxy::WindowProxyManager>,
    /// The frame's session-history match state.
    pub(super) session_history: RefCell<FrameSessionHistory>,
    view: LocalFrameView,
    /// The resident layout result's identity: advanced only when
    /// LocalFrameView::UpdateLayout ran (the LayoutView needed layout), not
    /// when a layout-clean result's PrePaint inputs are published.
    pub(super) layout_revision: Cell<u64>,
    /// `layout_revision` when the local root's last UpdateLifecyclePhases read it,
    /// so a rendering update sees layouts a measurement ran in between.
    painted_revision: Cell<u64>,
    // LocalFrameView::first_layout_ and lifecycle_updates_throttled_ are
    // distinct from empty layout output and rendering throttling.
    first_layout: Cell<bool>,
    pub(super) lifecycle_updates_throttled: Cell<bool>,
    pub(super) needs_occlusion_tracking: Cell<bool>,
    /// LocalFrameView::start_of_lifecycle_tasks_ (EnqueueStartOfLifecycleTask,
    /// local_frame_view.cc:5198-5200): run after the lifecycle observers'
    /// WillStartLifecycleUpdate at the next kPaintClean update.
    start_of_lifecycle_tasks: RefCell<Vec<Box<dyn FnOnce()>>>,
    /// A synchronous display-lock viewport notification delivered in this
    /// view's post-layout IntersectionObserver step changed what a lock lets
    /// style or layout process: RunPostLayoutIntersectionObserverSteps'
    /// `Lifecycle().GetState() < kPrePaintClean || NeedsLayout()`
    /// (local_frame_view.cc:1600-1604) for that change.
    pub(super) post_layout_display_lock_changed: Cell<bool>,
    pub(super) window_performance_timing:
        RefCell<Rc<webapi::realm_global::WindowPerformanceTiming>>,
    /// LocalFrame::event_handler_registry_ (core/frame/local_frame.cc,
    /// LocalFrame::LocalFrame): created for a local root only; every frame
    /// reads its local root's through `GetEventHandlerRegistry`. It lives
    /// with the frame, across its Documents.
    pub(super) event_handler_registry:
        Option<Rc<interaction::events::EventHandlerRegistryTargets>>,
}
impl Drop for LocalFrame {
    fn drop(&mut self) {
        // The Window's DOM host holds its DocumentEngines; the frame's
        // Document leaves its Window with the frame.
        if let Some(clients) = self.document_clients.get_mut().take() {
            clients.window.take();
        }
    }
}
/// The LocalFrame owns its view across document replacements. The widget
/// supplies the root size and parent layout supplies each embedded size.
pub(super) struct LocalFrameView {
    pub(super) fragment_anchor: Cell<Option<super::fragment_anchor::ElementFragmentAnchor>>,
    pub size: Cell<gfx::Size>,
    /// LocalFrameView::layout_size_ (SetLayoutSizeInternal): the local
    /// root's is the widget size, a child's its owner's content box.
    layout_size: Cell<layout::values::Size>,
    /// Only the printed root has a default sheet. Keep its size separate
    /// from the first page's content size, which can depend on the name.
    pub print_params: Cell<Option<layout::values::PrintParams>>,
    pub print_initial_containing_block: Cell<Option<layout::values::Size>>,
    /// The view's viewport geometry Layout reads with its layout size.
    layout_viewport: Cell<Option<layout::values::ViewportGeometry>>,
    pub safe_area: Cell<Option<platform::display::SafeAreaInsets>>,
    pub rect_in_parent: Cell<foundation::PhysicalRect>,
    pub rect_in_parent_for_iov2: Cell<foundation::PhysicalRect>,
    pub rect_in_parent_stable_since: Cell<i64>,
    pub rect_in_parent_stable_since_for_iov2: Cell<i64>,
}
impl LocalFrameView {
    pub(super) fn LayoutSize(&self) -> layout::values::Size {
        self.layout_size.get()
    }

    pub(super) fn LayoutViewport(&self) -> Option<layout::values::ViewportGeometry> {
        self.layout_viewport.get()
    }

    /// LocalFrameView::SetLayoutSizeInternal (local_frame_view.cc:4075-4085).
    /// A page-scale change can affect fixed boxes at the same CSS layout size.
    pub(super) fn SetLayoutSizeInternal(
        &self,
        size: layout::values::Size,
        viewport: Option<layout::values::ViewportGeometry>,
    ) -> bool {
        if self.LayoutSize() == size && self.LayoutViewport() == viewport {
            return false;
        }
        self.layout_size.set(size);
        self.layout_viewport.set(viewport);
        true
    }

    /// New documents need the current constraints even without a resize.
    pub(super) fn LayoutSizeUpdate(&self) -> layout::mutation::FrameUpdate<'_, '_> {
        layout::mutation::FrameUpdate::SetLayoutSize {
            available_size: self.LayoutSize(),
            viewport: self.LayoutViewport(),
        }
    }

    pub(super) fn new() -> Self {
        Self {
            fragment_anchor: Cell::new(None),
            size: Cell::new(gfx::Size::default()),
            layout_size: Cell::new(Default::default()),
            print_params: Cell::new(None),
            print_initial_containing_block: Cell::new(None),
            layout_viewport: Cell::new(None),
            safe_area: Cell::new(None),
            rect_in_parent: Default::default(),
            rect_in_parent_for_iov2: Default::default(),
            rect_in_parent_stable_since: Cell::new(0),
            rect_in_parent_stable_since_for_iov2: Cell::new(0),
        }
    }
    /// FrameView::UpdateViewportIntersection, frame_view.cc:125-168. The
    /// default feature parameters are distance_factor=DBL_MAX, time_ms=0;
    /// IOv2 always retains its distinct 30 DIP / 500 ms policy.
    pub(super) fn UpdateRectInParent(&self, rect: foundation::PhysicalRect, now: i64) {
        let old = self.rect_in_parent.get();
        if old.size != rect.size {
            self.rect_in_parent.set(rect);
            self.rect_in_parent_stable_since.set(now);
        }
        let old = self.rect_in_parent_for_iov2.get();
        if old.size != rect.size
            || (rect.X() - old.X()).ToDouble().abs() + (rect.Y() - old.Y()).ToDouble().abs() > 30.0
        {
            self.rect_in_parent_for_iov2.set(rect);
            self.rect_in_parent_stable_since_for_iov2.set(now);
        }
    }
}
pub(super) struct LocalFramePaint {
    pub(super) frame: Rc<LocalFrame>,
    pub runtime: DocumentEngines,
    lifecycle: PagePaintLifecycle,
    parent_index: Option<usize>,
    is_cross_origin: bool,
    blocking_wheel_targets: Arc<[u64]>,
}
impl LocalFrame {
    pub(super) fn TakeLayoutChangeForPaint(&self) -> bool {
        let revision = self.layout_revision.get();
        self.painted_revision.replace(revision) != revision
    }

    /// The non-throttled child LocalFrameViews the local-root Paint walks
    /// (ForAllNonThrottledLocalFrameViews), in tree order, after the
    /// lifecycle laid each one out (LocalFrame::
    /// UpdateStyleAndLayoutIfNeededRecursive); this lays nothing out. Each view's
    /// rect in its parent is updated on the way (FrameView::
    /// UpdateViewportIntersection, local_frame_view.cc:4220-4254). Only
    /// source owners travel to the Paint pass.
    pub fn CollectPaintFrames(&self) -> io::Result<Vec<LocalFramePaint>> {
        let mut prepared = Vec::new();
        self.CollectChildPaintFrames(None, &mut prepared)?;
        Ok(prepared)
    }
    fn CollectChildPaintFrames(
        &self,
        parent_index: Option<usize>,
        prepared: &mut Vec<LocalFramePaint>,
    ) -> io::Result<()> {
        let children = self.Children();
        if children.is_empty() {
            return Ok(());
        }
        let page = self
            .Page()
            .ok_or_else(|| io::Error::other("local root detached"))?;
        let parent_runtime = self
            .CurrentDocument()
            .ok_or_else(|| io::Error::other("child parent Document detached"))?;
        let parent_layout = parent_runtime.Layout().borrow();
        for frame in children {
            let Some(runtime) = frame.CurrentDocument() else {
                continue;
            };
            if frame.ShouldSkipLifecycle(&runtime) {
                continue;
            }
            let Some(owner) = frame.state.Owner() else {
                continue;
            };
            // The parent LayoutView's owner reads below run on the parent
            // document's sequence (LayoutObject::GetNode).
            let parent_document_lease = super::LeaseLayoutDocument(&parent_runtime.document);
            if parent_layout
                .Query().Output()
                .and_then(|output| output.Node(owner.Id()))
                .and_then(|node| node.EmbeddedChildFrameSize())
                .is_none()
            {
                continue;
            }
            // FrameView::UpdateViewportIntersection (frame_view.cc:110-131).
            // The owner is observed against the implicit local root, even
            // when its own document is embedded in another frame.
            let standardized_zoom = parent_runtime
                .document
                .borrow()
                .GetDocument()
                .StandardizedBrowserZoomEnabled();
            let geometry = parent_layout
                .Query().ComputeIntersectionGeometryForNode(
                    owner.Id(),
                    self.ImplicitIntersectionRoot(),
                    standardized_zoom,
                    intersection_observer::OcclusionState::Unknown,
                    &intersection_observer::IntersectionObserverParams {
                        thresholds: vec![f32::MIN_POSITIVE],
                        ..Default::default()
                    },
                    intersection_observer::geometry_flags::ROOT_IMPLICIT
                        | intersection_observer::geometry_flags::FRAME_VIEWPORT,
                    &mut None,
                    &mut Default::default(),
                )
                // IntersectionGeometry never fails in Chromium; a mechanism
                // this translation lacks yields the uncomputed,
                // non-intersecting geometry, never a Page failure.
                .unwrap_or_else(|required| {
                    browser_tracing::instant_with_text(
                        "lifecycle",
                        "FrameView.IntersectionRequiredMechanism",
                        &format!("{required:?}"),
                        &[],
                    );
                    Default::default()
                });
            drop(parent_document_lease);
            let rect = geometry.intersection_rect;
            let scale = page.FrameEnvironment().device_pixel_ratio as f32;
            let rect =
                foundation::PhysicalRect::FastAndLossyFromRectF(&gfx::RectF::new(
                    gfx::PointF::new(rect.x() / scale, rect.y() / scale),
                    gfx::SizeF::new(rect.width() / scale, rect.height() / scale),
                ));
            frame.View().UpdateRectInParent(rect, page.InteractionEventClock().Now().ToInternalValue());
            // The child LayoutView's root fragment stays resident; Paint
            // borrows it (PaintInputs). The blocking wheel registry marked
            // its LayoutObjects through LayoutMutation::EventRegistry, which
            // PrePaint reads at each visit.
            if runtime.Layout().borrow().Fragments().is_none() {
                return Err(io::Error::other("child LayoutView result required"));
            }
            let is_cross_origin = !parent_runtime
                .document
                .borrow()
                .GetDocument()
                .SecurityContext()
                .Origin()
                .CanAccess(
                    runtime
                        .document
                        .borrow()
                        .GetDocument()
                        .SecurityContext()
                        .Origin()
                        .as_ref(),
                );
            let index = prepared.len();
            let lifecycle = runtime.document.borrow().GetDocument().Lifecycle().clone();
            prepared.push(LocalFramePaint {
                frame: frame.clone(),
                runtime: runtime.clone(),
                lifecycle: PagePaintLifecycle(lifecycle),
                parent_index,
                is_cross_origin,
                blocking_wheel_targets: runtime.BlockingWheelEventHandlerTargets(),
            });
            frame.CollectChildPaintFrames(Some(index), prepared)?;
        }
        Ok(())
    }
    /// The prepared child frames' Documents, borrowed in `prepared` order for
    /// the Paint Update that leases them (LayoutObject::GetNode on each
    /// child LayoutView).
    pub fn ChildDocuments(prepared: &[LocalFramePaint]) -> Vec<std::cell::Ref<'_, dom::DOM>> {
        prepared
            .iter()
            .map(|child| child.runtime.document.borrow())
            .collect()
    }
    pub fn PaintInputs<'a>(
        root: &'a LayoutPaintOutput<'a>,
        root_layout: &'a dyn layout::lifecycle::ILayoutEngine,
        prepared: &'a [LocalFramePaint],
        layouts: &'a [std::cell::Ref<'_, dyn layout::lifecycle::ILayoutEngine>],
        outputs: &'a [LayoutPaintOutput<'a>],
        documents: &'a [std::cell::Ref<'_, dom::DOM>],
    ) -> Vec<paint::LocalFrameViewPaintInput<'a>> {
        prepared
            .iter()
            .enumerate()
            .map(|(child_index, child)| {
                let (output, layout) = child.parent_index.map_or((root, root_layout), |index| {
                    (&outputs[index], &*layouts[index])
                });
                let node = layout
                    .Query().Output()
                    .unwrap()
                    .Node(child.frame.state.Owner().unwrap().Id())
                    .unwrap();
                paint::LocalFrameViewPaintInput {
                    owner: output
                        .PaintCursor()
                        .ForPaintObject(node.PaintObjectIdentity())
                        .expect("original embedded owner fragment"),
                    layout: &outputs[child_index],
                    dom: documents[child_index].GetDocument(),
                    is_cross_origin_to_parent: child.is_cross_origin,
                    blocking_wheel_targets: child.blocking_wheel_targets.clone(),
                    lifecycle: &child.lifecycle,
                }
            })
            .collect()
    }
    /// After Paint's commit, which validated the clients of every painted
    /// child LayoutView itself: the child documents' post-paint steps. Each
    /// painted frame's loader reaches its rendering opportunity here, at its
    /// paint commit, as the local root's does after the Page's commit.
    pub fn CommitPaint(&self, prepared: Vec<LocalFramePaint>) {
        for child in prepared {
            child.runtime.document.borrow_mut().DidCommitPaint();
            child.frame.ApplyAnimationMutation(animation::AnimationMutation::CommitPaint);
            child.frame.Loader().DidBeginRendering();
            if let Some(performance) = child
                .frame
                .window_performance_timing
                .borrow()
                .ExistingEventTimingSource()
            {
                performance.OnPaintFinished();
            }
        }
        if let Some(page) = self.Page() {
            page.frames_dirty.set(false);
        }
    }

    /// The Page owns the root. Like each child it keeps only a weak Page link.
    pub(super) fn new_main(
        page: super::frame_api::WeakPage,
        registry: Option<Rc<interaction::events::EventHandlerRegistryTargets>>,
    ) -> Rc<Self> {
        Self::new(
            ContentFrameState::new(NewFrameToken(), None),
            registry,
            page,
            0,
            Weak::<DocumentEngine>::new(),
            Rc::from(&[][..]),
            Default::default(),
            None,
        )
    }
    pub fn IsVisible(&self) -> bool {
        self
            .Page()
            .is_some_and(|page| page.page_visible.get())
    }
    pub fn SubframeCount(&self) -> usize {
        self.Page().map_or(0, |page| page.SubframeCount())
    }
    pub fn DetachChildren(&self) {
        for child in self.Children() {
            child.DetachForRemove();
        }
    }
    /// HTMLFrameOwnerElement's frame effects: attribute and policy changes
    /// update the frame; a navigation starts the frame's FrameLoader.
    pub fn RouteEffect(
        &self,
        effect: &dom::frame_owner_loading::FrameOwnerLoadEffect,
    ) -> Result<(), FrameOwnerLoadError> {
        use dom::frame_owner_loading::FrameOwnerLoadEffect as Effect;
        match effect {
            Effect::DidChangeAttributes {
                owner,
                frame_identity,
            } => {
                let frame = self
                    .FindSubframe(*frame_identity)
                    .ok_or(FrameOwnerLoadError::UnexpectedCreatedFrame)?;
                if frame.state.Owner() != Some(*owner) {
                    return Err(FrameOwnerLoadError::UnexpectedCreatedFrame);
                }
                let doc = frame
                    .owner_document
                    .upgrade()
                    .ok_or(FrameOwnerLoadError::MissingOwner)?;
                let dom = doc.borrow();
                let doc = dom.GetDocument();
                let index = doc
                    .FindNodeById(owner.Id())
                    .ok_or(FrameOwnerLoadError::MissingOwner)?;
                let name: Rc<[u16]> = Rc::from(
                    doc.Node(index)
                        .FindAttribute("name")
                        .map_or_else(Vec::new, |a| a.value.encode_utf16().collect::<Vec<_>>()),
                );
                frame.SetName(name);
                Ok(())
            }
            Effect::DidChangeFramePolicy {
                frame_identity,
                policy,
            } => {
                let frame = self
                    .FindSubframe(*frame_identity)
                    .ok_or(FrameOwnerLoadError::UnexpectedCreatedFrame)?;
                *frame.pending_policy.borrow_mut() = Some(policy.clone());
                Ok(())
            }
            // HTMLFrameOwnerElement / Frame::Navigate: the child frame's
            // FrameLoader::StartNavigation.
            Effect::Navigate { frame, navigation }
            | Effect::StartNavigation { frame, navigation } => {
                let target = self
                    .FindSubframe(frame.State().Identity())
                    .ok_or(FrameOwnerLoadError::UnexpectedCreatedFrame)?;
                if target.state.Owner() != Some(navigation.owner) {
                    return Err(FrameOwnerLoadError::WrongOwnerDocument);
                }
                // Resolve the owner's request before a history restore can
                // replace it. A navigation initiated inside the child has
                // its own referrer and does not pass through this branch.
                let mut navigation = navigation.clone();
                self.SetFrameOwnerReferrer(target.parent, &mut navigation.request)?;
                target.StartOwnerNavigation(navigation);
                Ok(())
            }
            // A changed srcdoc reaches the frame as its Navigate effect
            // (HTMLIFrameElement::ParseAttribute -> SetSrcdocAttribute ->
            // OpenURL); the loader reads the owner's srcdoc when the about:
            // navigation commits.
            Effect::SrcDocChanged { .. } => Ok(()),
            _ => Err(FrameOwnerLoadError::HostEffect),
        }
    }
    /// HTMLFrameOwnerElement::LoadOrRedirectSubframe (html_frame_owner_element.cc:
    /// 762-775,834-842) constructs a FrameLoadRequest with the owner's Window.
    /// SetReferrerForRequest (frame_load_request.cc:34-55) resolves the element
    /// policy against that Window, before the child has a fetch context.
    fn SetFrameOwnerReferrer(
        &self,
        parent: u64,
        request: &mut FrameOwnerResourceRequest,
    ) -> Result<(), FrameOwnerLoadError> {
        let missing = FrameOwnerLoadError::ParentFrameFacts;
        if request.referrer_policy == navigation_history::ReferrerPolicy::Default {
            let resources = self.Resources(parent).ok_or(missing)?;
            request.referrer_policy = loader::HistoryReferrerPolicy(resources.ReferrerPolicy());
        }
        // LocalDOMWindow::OutgoingReferrerUrl (local_dom_window.cc:581-606).
        // An opaque initiator has no outgoing referrer. A srcdoc document
        // uses its containing document's URL, never the HTML base URL.
        let policy = loader::LoaderReferrerPolicy(request.referrer_policy);
        let mut frame = self.FindFrame(parent).ok_or(missing)?;
        loop {
            let current = frame.CurrentDocument().ok_or(missing)?;
            let owner = current.document.borrow();
            let document = owner.GetDocument();
            if document.SecurityContext().Origin().IsOpaque() {
                request.referrer.clear();
                break;
            }
            if document.DocumentURL() != "about:srcdoc" {
                request.referrer =
                    policy.GenerateReferrer(document.DocumentURL(), request.url.AsStr());
                break;
            }
            frame = frame.Parent().ok_or(missing)?;
        }
        Ok(())
    }
    /// The Document and per-document engines of frame `token`, the main
    /// frame included.
    pub(crate) fn EnginesForFrame(&self, token: u64) -> Option<DocumentEngines> {
        self.FindFrame(token)?.CurrentDocument()
    }
    pub fn Document(&self, token: u64) -> Option<Rc<dyn document::engine::IDocumentEngine>> {
        self.FindFrame(token)?.document.borrow().clone()
    }
    pub fn Resources(&self, token: u64) -> Option<Rc<DocumentResourceFetcher>> {
        self.FindFrame(token)?.document_clients.borrow().as_ref()?.resources.borrow().clone()
    }
    /// WebLocalFrameImpl::InitializeCoreFrameInternal: bind Frame::owner before
    /// Frame::Init/FrameLoader::Init installs the initial empty Document.
    pub fn CreateChild(
        self: &Rc<Self>,
        owner: dom::Node,
        name: &[u16],
        is_created_by_script: bool,
    ) -> Result<Rc<LocalFrame>, FrameOwnerLoadError> {
        let page = self
            .Page()
            .ok_or(FrameOwnerLoadError::MissingClient)?;
        let parent = self.state.Identity();
        let parent_document = self.CurrentDocument().ok_or(FrameOwnerLoadError::ParentFrameFacts)?;
        let policy = {
            let dom = parent_document.document.borrow();
            let doc = dom.GetDocument();
            let index = doc
                .FindNodeById(owner.Id())
                .ok_or(FrameOwnerLoadError::MissingOwner)?;
            if doc.NodeHandle(index) != owner {
                return Err(FrameOwnerLoadError::WrongOwnerDocument);
            }
            doc.FrameOwnerPolicy(index)
                .ok_or(FrameOwnerLoadError::ContainerPolicy)?
        };
        let frame = LocalFrame::new(
            ContentFrameState::new(NewFrameToken(), Some(owner)),
            None,
            self.page.clone(),
            parent,
            Rc::downgrade(&parent_document.document),
            Rc::from(name),
            page.MainFrame().GenerateUniqueName(parent, name, is_created_by_script),
            Some(policy.clone()),
        );
        parent_document.document.AttachFrame(frame.clone())
            .map_err(|_| FrameOwnerLoadError::UnexpectedCreatedFrame)?;
        self.children.borrow_mut().push(frame.clone());
        page.IndexSubframe(&frame);
        page.MainFrame().MatchChildHistory(&frame);
        drop(page);
        if let Err(error) = frame.Init(&parent_document, &policy) {
            frame.DetachForRemove();
            return Err(error);
        }
        frame.ScheduleVisualUpdate();
        Ok(frame)
    }
    pub fn ChildrenOf(&self, parent: u64) -> Vec<Rc<LocalFrame>> {
        self.FindFrame(parent).map_or_else(Vec::new, |frame| frame.Children())
    }

    /// Snapshot before running callbacks that can navigate or detach frames.
    /// LocalFrame::TraverseNext visits each parent's children in insertion order.
    pub(super) fn FramesInTreeOrder(self: &Rc<Self>) -> Vec<Rc<LocalFrame>> {
        let mut order = Vec::with_capacity(1 + self.SubframeCount());
        order.push(self.clone());
        self.AppendDescendants(&mut order);
        order
    }

    pub(super) fn Descendants(&self) -> Vec<Rc<LocalFrame>> {
        let mut order = Vec::with_capacity(self.SubframeCount());
        self.AppendDescendants(&mut order);
        order
    }

    /// The main frame committed a new Document: every frame's Document
    /// StyleEngine binds that Document's CSSFontSelector and the current
    /// media/theme facts (AttachStyleEnvironment; StyleEngine ignores
    /// unchanged values).
    pub(super) fn AttachStyleEnvironment(&self) {
        let Some(page) = self.Page() else {
            return;
        };
        let environment = page.FrameStyleEnvironment();
        for frame in page.MainFrame().FramesInTreeOrder() {
            frame.ApplyFrameMediaFacts(&environment);
        }
    }
}
impl LocalFrame {
    /// LocalFrameView::EnqueueStartOfLifecycleTask.
    pub(super) fn EnqueueStartOfLifecycleTask(&self, task: Box<dyn FnOnce()>) {
        self.start_of_lifecycle_tasks.borrow_mut().push(task);
    }
    /// The start-of-lifecycle tasks swapped out to run
    /// (local_frame_view.cc:2385-2395).
    pub(super) fn TakeStartOfLifecycleTasks(&self) -> Vec<Box<dyn FnOnce()>> {
        std::mem::take(&mut *self.start_of_lifecycle_tasks.borrow_mut())
    }
    pub(super) fn DidFirstLayout(&self) -> bool {
        !self.first_layout.get()
    }
    pub(super) fn LifecycleUpdatesActive(&self) -> bool {
        !self.lifecycle_updates_throttled.get()
    }
    pub(super) fn DidLayout(&self) {
        self.first_layout.set(false);
    }
    /// LocalFrameView::ShouldThrottleRendering for a child frame's view over
    /// its Document `doc`: before its first layout, lifecycle updates wait
    /// for the render-blocking resources (lifecycle_updates_throttled_);
    /// a view that is throttled either way is neither laid out nor painted.
    pub(super) fn ShouldSkipLifecycle(&self, doc: &DocumentEngines) -> bool {
        self.lifecycle_updates_throttled.set(
            !self.DidFirstLayout()
                && !doc
                    .document
                    .borrow()
                    .GetDocument()
                    .HaveRenderBlockingResourcesLoaded(),
        );
        !self.LifecycleUpdatesActive()
    }

    pub(super) fn Children(&self) -> Vec<Rc<LocalFrame>> {
        self.children.borrow().clone()
    }

    fn AppendDescendants(&self, order: &mut Vec<Rc<LocalFrame>>) {
        if self.children.borrow().is_empty() {
            return;
        }
        let mut stack = self.Children();
        stack.reverse();
        while let Some(frame) = stack.pop() {
            stack.extend(frame.children.borrow().iter().rev().cloned());
            order.push(frame);
        }
    }

    // content/browser/devtools/protocol/tracing_handler.cc:FillFrameData.
    pub(super) fn TraceFrameData(&self, url: &str) -> browser_tracing::timeline::Value {
        use browser_tracing::timeline::json;
        let parent = self.ParentId();
        let mut data = json!({
            "frame": self.state.Identity().to_string(),
            "name": String::from_utf16_lossy(&self.name.borrow()),
            "processId": browser_tracing::trace_process_id(),
            "url": url.split('#').next().unwrap_or_default(),
            "isInPrimaryMainFrame": parent.is_none(),
            "isOutermostMainFrame": parent.is_none()
        });
        if let Some(parent) = parent {
            data["parent"] = parent.to_string().into();
        }
        data
    }

    /// LocalFrame::SetName (frame_tree.cc:101-131), shared by the owner attribute and
    /// LocalDOMWindow::setName (local_dom_window.cc:1894-1900).
    pub(super) fn SetName(&self, name: Rc<[u16]>) {
        if *self.name.borrow() != name {
            *self.name.borrow_mut() = name;
            // RenderFrameImpl::DidChangeName (render_frame_impl.cc:3970-3976).
            // The main frame has no child history slot. Committed child
            // names are frozen by UpdateUniqueName.
            // Blink: RenderFrameImpl::DidChangeName updates the unique name
            // only for a subframe (render_frame_impl.cc:3970-3976).
            if !self.IsMainFrame() {
                self.UpdateUniqueName();
            }
        }
    }

    /// LocalFrame::LocalFrame: one constructor for the main frame and every
    /// child frame. The frame's FrameLoader and client are bound by
    /// `InitLoader` once the frame is shared.
    fn new(
        state: ContentFrameState,
        event_handler_registry: Option<Rc<interaction::events::EventHandlerRegistryTargets>>,
        page: super::frame_api::WeakPage,
        parent: u64,
        owner_document: Weak<dyn document::engine::IDocumentEngine>,
        name: Rc<[u16]>,
        unique_name: navigation_history::unique_name::UniqueNameHelper,
        pending_policy: Option<FrameOwnerPolicy>,
    ) -> Rc<Self> {
        Rc::new(Self {
            event_handler_registry,
            state,
            page,
            parent,
            navigation_lifecycle: Default::default(),
            owner_document,
            children: Default::default(),
            name: RefCell::new(name),
            unique_name: RefCell::new(unique_name),
            generation: Cell::new(1),
            document: Default::default(),
            style: Default::default(),
            layout: Default::default(),
            animation: Default::default(),
            document_clients: Default::default(),
            pending_policy: RefCell::new(pending_policy),
            loading_client: Default::default(),
            loader: Default::default(),
            client: Default::default(),
            window_proxy: script_runner::window_proxy::WindowProxyManager::new(),
            session_history: Default::default(),
            view: LocalFrameView::new(),
            layout_revision: Cell::new(1),
            painted_revision: Cell::new(0),
            first_layout: Cell::new(true),
            lifecycle_updates_throttled: Cell::new(false),
            needs_occlusion_tracking: Cell::new(false),
            start_of_lifecycle_tasks: RefCell::new(Vec::new()),
            post_layout_display_lock_changed: Cell::new(false),
            window_performance_timing: RefCell::new(Rc::new(
                webapi::realm_global::WindowPerformanceTiming::new(),
            )),
        })
    }
    /// FrameLoader::Init (frame_loader.cc) with the frame's
    /// LocalFrameClientImpl over `web_client`, the frame's embedder binding:
    /// the loader starts on the frame's initial empty `document` and fetches
    /// through `fetcher` until its first navigation.
    pub(super) fn InitLoader(
        self: &Rc<Self>,
        fetcher: Rc<dyn IResourceFetchEngine>,
        document: &Rc<dyn document::engine::IDocumentEngine>,
        web_client: Rc<RefCell<dyn WebLocalFrameClient>>,
        owner_policy: Option<&FrameOwnerPolicy>,
    ) -> Result<(), FrameOwnerLoadError> {
        let client = Rc::new(super::local_frame_client::LocalFrameClientImpl::new(
            self, web_client,
        ));
        let page = self.Page().ok_or(FrameOwnerLoadError::MissingClient)?;
        let loader = page.view_client
            .try_borrow_mut()
            .map_err(|_| FrameOwnerLoadError::MissingClient)?
            .TakeFrameLoader(self.state.Identity())
            .unwrap_or_else(|| Rc::new(loader::FrameLoader::new(page.parser.clone())));
        if Rc::strong_count(&loader) != 1 {
            return Err(FrameOwnerLoadError::InitialLocalFrameDocument);
        }
        loader.Init(fetcher, document.Handle(), client.clone())
            .map_err(|_| FrameOwnerLoadError::InitialLocalFrameDocument)?;
        if let Some(policy) = owner_policy {
            loader.InitializeLocalFrameDocument(policy.required_document.clone())
                .map_err(|_| FrameOwnerLoadError::InitialLocalFrameDocument)?;
        }
        if let Some(wake) = self.Page().and_then(|page| page.loading_wake.borrow().clone()) {
            loader.SetWakeCallback(wake);
        }
        assert!(self.client.set(client).is_ok(), "one LocalFrameClient per frame");
        assert!(self.loader.set(loader).is_ok(), "one FrameLoader per frame");
        Ok(())
    }
    /// Frame::Init for a child frame: its initial empty Document, created
    /// from the parent and the owner's policy and committed by the initial
    /// DocumentLoader of the selected FrameLoader (FrameLoader::Init).
    fn Init(
        self: &Rc<Self>,
        parent: &DocumentEngines,
        policy: &FrameOwnerPolicy,
    ) -> Result<(), FrameOwnerLoadError> {
        let page = self.Page().ok_or(FrameOwnerLoadError::MissingClient)?;
        let parent_resources = parent
            .Resources()
            .ok_or(FrameOwnerLoadError::CreateLocalFrame)?;
        let arena = Rc::new(RefCell::new(
            DOM::new_in(page.dom_allocator.clone()).WithoutEditingMutationQueue(),
        ));
        let engines = parent.for_document(arena, page.layout_allocator.clone())
            .map_err(|_| FrameOwnerLoadError::CreateLocalFrame)?;
        let document = &engines.document;
        document.Apply(document::DocumentInput::InitialChild {
            parent: parent.document.borrow().GetDocument(),
            policy,
        });
        // LocalFrameView's child constructor is unsized until its owning
        // LayoutEmbeddedContent supplies the physical content-box dimensions
        // (the new view's layout size is empty).
        let (resources, fetcher) = parent_resources.ForChildDocument(
            document.Handle(),
            &page.FrameEnvironment(),
            document.borrow().GetDocument().BaseURL().AsStr().into(),
        );
        drop(page);
        let web_client: Rc<RefCell<dyn WebLocalFrameClient>> = Rc::new(RefCell::new(
            super::local_frame_client::SubframeWebClient::new(self),
        ));
        self.InstallInitialDocument(engines, fetcher, resources, web_client, Some(policy))?;
        Ok(())
    }
    /// Frame::Init for the main frame (Page::Page creates it): its initial
    /// empty Document is about:blank with that URL's security context, and
    /// its client binding is the host's WebLocalFrameClient. The install is
    /// the child frame's (`InstallInitialDocument`).
    pub(super) fn InitMainFrame(
        self: &Rc<Self>,
        engines: DocumentEngines,
        fetcher: Rc<dyn IResourceFetchEngine>,
        web_client: Rc<RefCell<dyn WebLocalFrameClient>>,
    ) -> Result<DocumentEngines, FrameOwnerLoadError> {
        let document = &engines.document;
        document.Apply(document::DocumentInput::InitialMain);
        let resources = DocumentEngines::CreateFetcher(self, &engines, fetcher.clone());
        self.InstallInitialDocument(engines, fetcher, resources, web_client, None)
    }
    /// FrameLoader::Init's install of the frame's initial empty Document, one
    /// path for the main frame and every child frame: the frame's FrameLoader
    /// and LocalFrameClientImpl over `web_client`, the Document's engines
    /// (PrepareDocument), its install (InstallPreparedDocument) and the
    /// frame's Interaction attach (DidAttachDocument).
    fn InstallInitialDocument(
        self: &Rc<Self>,
        engines: DocumentEngines,
        fetcher: Rc<dyn IResourceFetchEngine>,
        resources: Rc<DocumentResourceFetcher>,
        web_client: Rc<RefCell<dyn WebLocalFrameClient>>,
        owner_policy: Option<&FrameOwnerPolicy>,
    ) -> Result<DocumentEngines, FrameOwnerLoadError> {
        self.InitLoader(fetcher, &engines.document, web_client, owner_policy)?;
        let runtime = self.PrepareDocument(engines, resources, false)?;
        self.InstallPreparedDocument(runtime.clone(), true);
        self.DidAttachDocument(&runtime);
        Ok(runtime)
    }
    /// DocumentLoader::CommitNavigation's new Document for this frame,
    /// built while the previous Document is still current: its StyleEngine
    /// and font owners, LocalFrameView, resource fetcher and the frame-owner
    /// loading client. The new Document's Layout and resource catalog take
    /// the Page's environment (with the Document's own FontCache) and the
    /// layout size is delivered at commit from the frame's own view.
    pub(super) fn PrepareDocument(
        self: &Rc<Self>,
        engines: DocumentEngines,
        resources: Rc<DocumentResourceFetcher>,
        credentialless: bool,
    ) -> Result<DocumentEngines, FrameOwnerLoadError> {
        let page = self.Page().ok_or(FrameOwnerLoadError::MissingClient)?;
        let document = &engines.document;
        let view = self.View();
        // Blink: the outermost Document creates the CSSFontSelector for
        // this Page. Child StyleEngines share it (style_engine.cc:251-286).
        let main = self.IsMainFrame();
        if main {
            let environment = page.FrameEnvironment();
            document
                .borrow()
                .GetDocument()
                .InitializeCanvasRuntimeFeatures(
                    environment.canvas_draw_element_enabled,
                    foundation::RuntimeEnabledFeatures::ElementCanvasTransformEnabled(),
                );
        }
        // A static child inherits policy from the replaced Document and
        // never passes through the parent-driven navigation constructor.
        // All Documents must be active before the StyleEngine attaches.
        document.Apply(document::DocumentInput::ActivateWindow);
        page.AttachStyle(&engines, view, main);
        engines.window_credentialless.set(!main && credentialless);
        let runtime = engines;
        // A navigation replaces this frame's document timeline, while the
        // local root's compositor survives.
        if let Some(previous) = self.CurrentDocument() {
            let mut removals = runtime.pending_property_animation_removals.borrow_mut();
            removals.extend(previous.pending_property_animation_removals.borrow().iter().copied());
            removals.extend(previous.animation.borrow_mut().CancelAllCompositorAnimations());
        }
        self.ConnectDocument(&runtime, resources);
        // A new Document's Layout has nothing laid out yet; its first
        // lifecycle runs layout regardless of this invalidation.
        let _first_layout = self.ApplyFrameEnvironment(&runtime, &page.EnvironmentForDocument(&runtime));
        Ok(runtime)
    }
    /// The frame's services a new Document binds before it is installed:
    /// HTMLFrameOwnerElement's loading client (child frames of this
    /// Document are created through this frame) and the Document's fetcher.
    pub(super) fn ConnectDocument(
        self: &Rc<Self>,
        runtime: &DocumentEngines,
        resources: Rc<DocumentResourceFetcher>,
    ) {
        let client = self.loading_client.get_or_init(|| {
            let client: Rc<dyn dom::frame_owner_loading::FrameOwnerLoadingClient> =
                Rc::new(super::frame_owner_loading::LocalFrameOwnerLoadingClient {
                    parent: Rc::downgrade(self),
                });
            client
        });
        dom::frame_owner_loading::BindFrameOwnerLoadingClient(&runtime.document.Handle(), client);
        if let Some(page) = self.Page() {
            resources.SetFontDataFactory(page.font_data_factory.clone());
        }
        runtime.ConnectResources(self, resources);
    }
    /// LocalFrame::View. The frame owns one view across document commits.
    pub(super) fn View(&self) -> &LocalFrameView {
        &self.view
    }
    /// LocalFrame::SetDocument / DocumentLoader::CommitNavigation's install
    /// step, the same for every frame: the replaced Document leaves the frame
    /// (its children detach, its LayoutView is destroyed, its lifecycle
    /// stops) and `runtime` becomes the frame's Document. `reuse_window`
    /// keeps the Window's performance timeline (the Loader's
    /// ShouldReuseDOMWindow decision). The local root then resets its
    /// local-root owners (PageState::DidCommitMainFrameDocument).
    pub(super) fn InstallPreparedDocument(
        self: &Rc<Self>,
        runtime: DocumentEngines,
        reuse_window: bool,
    ) {
        self.View().fragment_anchor.take();
        runtime.BindFrame(self);
        if !reuse_window {
            *self.window_performance_timing.borrow_mut() =
                Rc::new(webapi::realm_global::WindowPerformanceTiming::new());
        }
        let timing = self.window_performance_timing.borrow().clone();
        self.BindWindowEventTiming(&runtime.document, &timing);
        let old = self.TakeDocument();
        if let Some(old) = old {
            // The replaced Document leaves its Window (the commit took it
            // first to hand it to WindowAgent::InitializeWindow).
            old.TakeWindow();
            for child in self.Children() {
                child.DetachForRemove();
            }
            if let Some(page) = self.Page() {
                // LocalFrame::Detach's per-frame half for the replaced
                // Document: its frame entry leaves the Page's
                // InteractionEngine; the new Document attaches
                // (DidAttachDocument).
                if let Some(engine) = page.InteractionEngine() {
                    engine.DetachFrame(&self.state.Identity());
                }
            }
            old.Shutdown();
            // Document::View() is null once the Document leaves its frame
            // (DisplayLockContext::ConnectedToView, display_lock_context.cc:
            // 1098-1100).
            old.document.Apply(document::DocumentInput::RetireView { reuse_window });
            self.generation.set(self.generation.get().wrapping_add(1));
        }
        self.layout_revision.set(self.layout_revision.get().wrapping_add(1));
        self.first_layout.set(true);
        self.lifecycle_updates_throttled.set(false);
        self.needs_occlusion_tracking.set(false);
        // These callbacks and post-layout notices belong to the old document.
        self.start_of_lifecycle_tasks.borrow_mut().clear();
        self.post_layout_display_lock_changed.set(false);
        self.view.rect_in_parent.set(Default::default());
        self.view.rect_in_parent_for_iov2.set(Default::default());
        self.view.rect_in_parent_stable_since.set(0);
        self.view.rect_in_parent_stable_since_for_iov2.set(0);
        self.style.replace(runtime.style.clone());
        self.layout.replace(runtime.layout.clone());
        self.animation.replace(Some(runtime.animation.clone()));
        self.document_clients.replace(Some(runtime.clients.clone()));
        self.document.replace(Some(runtime.document.clone()));
        // A commit replaces Layout but keeps the frame view. Deliver its
        // constraints even at the same size, without firing a resize event.
        self.view.print_initial_containing_block.set(None);
        if let Some(layout) = &runtime.layout {
            let mut layout = layout.borrow_mut();
            layout.UpdateFrame(self.view.LayoutSizeUpdate());
            if let Some(params) = self.view.print_params.get() {
                layout.UpdateFrame(layout::mutation::FrameUpdate::SetPrintParams(Some(params)));
            }
        }
        // The installed Document's Document::View() is this frame's
        // LocalFrameView: its DisplayLockContexts are ConnectedToView
        // (display_lock_context.cc:1098-1100), so a forced update scope
        // (getBoundingClientRect inside a closed <details>) dirties layout.
        runtime.document.Apply(document::DocumentInput::AttachView);
        // Document::Initialize (core/dom/document.cc:3292-3306). Install
        // the LayoutView even before the parser has produced an element.
        if let Some(layout) = &runtime.layout {
            let owner = runtime.document.borrow();
            layout.borrow_mut().UpdateTree(
                owner.GetDocument(), layout::mutation::LayoutTreeUpdate::Initialize,
            );
        }
        if let Some(page) = self.Page() {
            if self.IsLocalRoot() {
                // The local root's widget, PaintController and Page-level
                // owners start over with its new Document, and every frame's
                // StyleEngine binds the new main Document's CSSFontSelector.
                page.DidCommitMainFrameDocument();
            } else {
                // The Document attaches to this frame now; a Page media fact
                // that changed after PrepareDocument (a navigation's response
                // may arrive much later) reaches its StyleEngine here.
                // StyleEngine ignores unchanged values.
                self.ApplyFrameMediaFacts(&page.FrameStyleEnvironment());
            }
        }
        self.ScheduleVisualUpdate();
    }
    /// LocalFrame::DidAttachDocument (local_frame.cc:1021-1030) and the
    /// LocalFrame constructor's per-Document services: the frame's
    /// Interaction (EventHandler, FrameSelection, Editor, FocusController
    /// registration, ...) is attached to the Page's InteractionEngine for
    /// `runtime` over the frame's upward doors (InteractionEngine::Attach,
    /// the one attach for every frame), then the LocalFrameView serves the
    /// Document's lifecycle and the Document's FormController is created.
    /// It runs before the Document's Window (WindowInit takes the frame's
    /// Interaction and FormController).
    pub(super) fn DidAttachDocument(self: &Rc<Self>, runtime: &DocumentEngines) {
        let Some(page) = self.Page() else { return };
        if let Some(registered) = &page.interaction {
            registered.Attach(self, runtime);
        } else {
            Self::InstallDocumentLifecycle(runtime);
            if let Some((_, bindings)) = &page.window_agent {
                (bindings.attach_events)(
                    self, runtime, page.DocumentEvents(bindings.default_events), page.InteractionEventClock(),
                );
            }
        }
        // Install before both navigation commits and lazy Window access.
        if let Some((_, bindings)) = &page.window_agent {
            runtime.window_bindings.get_or_init(|| *bindings);
        }
    }

    fn InstallDocumentLifecycle(runtime: &DocumentEngines) {
        // LocalFrame::SetView: the frame's LocalFrameView serves the
        // Document's lifecycle requests (Document::UpdateStyleAndLayout*).
        let lifecycle = runtime.document.borrow().GetDocument().Lifecycle().clone();
        super::lifecycle::FrameLifecycleHost::Install(runtime.downgrade(), &lifecycle);
    }

    pub(super) fn AttachInteraction(
        self: &Rc<Self>,
        runtime: &DocumentEngines,
        interaction: &dyn interaction::embedder::IInteractionEngine,
    ) {
        // LocalFrame::GetEventHandlerRegistry: the local root's registry,
        // the one every frame of the Page attaches with.
        let (Some(page), Some(event_handler_registry)) =
            (self.Page(), self.GetEventHandlerRegistry())
        else {
            return;
        };
        let token = self.state.Identity();
        let document = runtime.document.Handle();
        // LocalFrame::GetFrameScheduler (the frame's task runners and
        // clocks).
        let scheduler = super::frame_scheduler::LocalFrameScheduler::For(self, runtime);
        let engine = interaction.Attach(
            token,
            &document,
            runtime.RegisterEvents(
                page.DocumentEvents(crate::DocumentEventEngine::default), Some(interaction),
            ),
            interaction::embedder::frame::doors::FrameAttachment {
                host: super::frame_view_host::FrameViewHost::For(page.MainFrame()),
                // Page::GetChromeClient.
                chrome: page.ChromeClient(),
                // LocalFrame::Client.
                client: super::anchor_navigation::FrameNavigationClient::new(self, runtime),
                scheduler,
                editing: runtime.editing.clone(),
                event_handler_registry,
            },
        );
        *runtime.interaction.borrow_mut() = Some(engine.clone());
        engine.Bind(interaction::mutation::InteractionBinding::WindowPerformance(
            self.window_performance_timing.borrow().EventTimingSource(),
        ));
        engine.Bind(interaction::mutation::InteractionBinding::ValidationPatternEngine(
            webapi::form_validation::CreateValidationPatternEngine(),
        ));
        // Locale::DefaultLocale is process-wide: each Document's DateTimeEdit
        // owner uses the platform locale the embedder installed on the Page.
        if let Some(locale) = page.settings.temporal_input_locale.borrow().clone() {
            engine.Bind(interaction::mutation::InteractionBinding::TemporalInputLocale(locale));
        }
        Self::InstallDocumentLifecycle(runtime);
        // The Document's FormController (Document::GetFormController); its
        // restore tasks post to the Window's task runner once it exists.
        if let Some(controller) = engine.InstallFormController(&document) {
            let _ = runtime.form_controller.set(controller);
        }
    }
    /// Document::SetFocusedElement / SetHoverElement / SetActiveElement for
    /// the frame's Document `runtime`: the Document records selector and
    /// paint invalidation; the Window's bindings learn the focused node.
    pub(super) fn SetUserInteractionState(
        &self,
        runtime: &DocumentEngines,
        mutation: dom::InteractionStateMutation,
    ) {
        let invalidation = {
            let layout = runtime.Layout().borrow();
            runtime.document.borrow_mut().SetUserInteractionState(
                &mut runtime.interaction_state.borrow_mut(),
                mutation.state,
                &|id| layout.Query().HasEffectiveAppearance(id),
            )
        };
        if !invalidation.is_empty() {
            if let Some(window) = runtime.Window() {
                if let Ok(mut bindings) = window.web_api.DOMBindings().try_borrow_mut() {
                    bindings.SetFocusedNode(mutation.state.focused_element.map(dom::Element::Id));
                }
            }
        }
        self.ApplyInvalidation(invalidation);
    }
    /// The one value an owner of this frame's objects returns after changing
    /// them in place (crates/browser/README.md, "Page flags and
    /// LifecycleInvalidation"): the frame records its Document's lifecycle
    /// needs and the local root's PaintController flags, as Blink's owners
    /// mark their own dirty bits and schedule through LocalFrameView::
    /// ScheduleAnimation.
    pub(crate) fn ApplyInvalidation(&self, invalidation: foundation::LifecycleInvalidation) {
        let (Some(page), Some(runtime)) = (self.Page(), self.CurrentDocument()) else {
            return;
        };
        // Merging flags never re-borrows the Document: an owner may report
        // while it still holds it (the parser's stylesheet receiver lends the
        // Document under its mutable arena borrow). That owner already
        // scheduled its own lifecycle (Document::ScheduleLayoutTreeUpdate).
        let lifecycle = runtime
            .document
            .Handle()
            .try_borrow()
            .ok()
            .map(|owner| owner.GetDocument().Lifecycle().clone());
        // A scroll offset moved Layout's resident ScrollableArea in place; the
        // geometry that depends on it (sticky offsets, anchoring) settles at
        // the next layout update, so it drops the published revision too.
        if invalidation.layout || invalidation.scroll_offset {
            if let Some(lifecycle) = &lifecycle {
                lifecycle.ScheduleLayout();
            }
        }
        let mut references = super::ResourceReferenceDirty::STYLE_ONLY;
        if invalidation.active_style_sheets {
            references.Insert(super::ResourceReferenceDirty(
                super::ResourceReferenceDirty::STYLE_SHEETS,
            ));
        }
        if invalidation.image_sources {
            browser_tracing::instant(
                "lifecycle",
                "Page.ImageDiscoveryInvalidation",
                &[("active_style_sheets", invalidation.active_style_sheets as u8 as f64)],
            );
            references.Insert(super::ResourceReferenceDirty(super::ResourceReferenceDirty::IMAGES));
        }
        if invalidation.style {
            if let Some(lifecycle) = &lifecycle {
                lifecycle.ScheduleVisualUpdate();
            }
        }
        if invalidation.style || !references.IsEmpty() {
            runtime.MarkResourceReferencesDirty(references);
        }
        // The local root's PaintController paints every local frame.
        // Paint has work an owner reported (the lifecycle's all-frames-clean
        // early-out reads it).
        if invalidation.paint_resources || invalidation.paint {
            page.paint_resources_dirty.set(true);
        }
        if invalidation.animation_frame {
            page.animation_begin_frame_requested.set(true);
        }
        if invalidation.needs_lifecycle() {
            if !self.IsLocalRoot() {
                // LocalFrameView::ScheduleAnimation of a child view
                // schedules through its local root, whose retained scroll
                // path covers only its own scrollers: the frame tree
                // records the child's pending lifecycle on its Page.
                page.frames_dirty.set(true);
            }
            page.ScheduleFrame();
        }
    }
}
impl ContentFrameSource for LocalFrame {
    fn State(&self) -> &ContentFrameState {
        &self.state
    }
    fn IsRemoteFrame(&self) -> bool {
        false
    }
    fn DetachForRemove(&self) {
        if self.state.Lifecycle().GetState() == FrameLifecycleState::Detached {
            return;
        }
        let Some(page) = self.Page() else {
            return;
        };
        let Some(owner) = self.FindSubframe(self.state.Identity()) else {
            return;
        };
        self.state
            .Lifecycle()
            .AdvanceTo(FrameLifecycleState::Detaching);
        self.DetachFocus();
        // WindowProxyManager::ClearForClose (window_proxy_manager.cc:22-27).
        // This is frame removal, never a Document commit.
        self.WindowProxy().Clear();
        self.StopNavigation();
        for child in self.Children() {
            child.DetachForRemove();
        }
        let runtime = self.CurrentDocument();
        if let Some(runtime) = runtime {
            // No successor Document will collect these cancellations. The
            // compositor animations belong to the local root's AnimationHost
            // (LayerTreeView of the local root's WebFrameWidget), so a
            // removed subframe hands its cancellations to the local root.
            if !self.IsLocalRoot() {
                if let Some(root) = page.MainFrame().CurrentDocument() {
                    let mut removals = root.pending_property_animation_removals.borrow_mut();
                    removals.extend(runtime.pending_property_animation_removals.borrow().iter().copied());
                    removals.extend(runtime.animation.borrow_mut().CancelAllCompositorAnimations());
                }
            }
            runtime.Shutdown();
            runtime
                .document
                .borrow()
                .GetDocument()
                .SetLifecycleActive(false);
        }
        self.generation.set(self.generation.get().wrapping_add(1));
        self.state.SetIsLoading(false);
        self.state
            .Lifecycle()
            .AdvanceTo(FrameLifecycleState::Detached);
        if let Some(document) = self.owner_document.upgrade() {
            let source: Rc<dyn ContentFrameSource> = owner;
            document.Apply(document::DocumentInput::DisconnectFrame(&source));
        }
        let token = self.state.Identity();
        #[cfg(feature = "inspector")]
        if let Some(observer) = page.MainFrame().WebClient().borrow().DocumentObserver() {
            observer.frame_removed(token);
        }
        use browser_tracing::timeline as tl;
        tl::instant(tl::DETAIL, "FrameDeletedInBrowser", &|| {
            tl::json!({"data":{"frame":token.to_string()}})
        });
        page.UnindexSubframe(token);
        if let Some(parent) = page.FindFrame(self.parent) {
            parent.children.borrow_mut().retain(|child| !std::ptr::eq(child.as_ref(), self));
        }
        if let Some(engine) = page.InteractionEngine() {
            engine.DetachFrame(&token);
        }
        page.frames_dirty.set(true);
    }
}
