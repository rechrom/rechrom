//! Same-Page native LocalFrame owners. This is Frame/FrameTree assembly, not a
//! second Page or a projection of DOM/Layout. Source frame.cc:520-560,591-641;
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

/// One local-root Frame registry; entries are the original native owners.
/// The sibling links below are FrameTree's links, never a copied DOM tree.
pub(crate) struct FrameTree {
    /// Frame::GetPage of every frame of the tree. The tree and the Page live
    /// for the Page's lifetime; a navigation replaces only one frame's
    /// Document.
    pub(super) page: super::frame_api::WeakPage,
    pub root: u64,
    pub(super) frames: RefCell<HashMap<u64, Rc<LocalFrame>>>,
    /// The main frame: the root of the frame tree, a LocalFrame like its
    /// children (Page::MainFrame). It is not in `frames`.
    pub(super) main_frame: Rc<LocalFrame>,
    pub(super) session_entry_id: Cell<Option<i64>>,
    pub(super) session_history_state: Cell<navigation_history::SessionHistoryState>,
    pub(super) dirty: Cell<bool>,
    pub(super) intersection_tasks:
        RefCell<std::collections::VecDeque<(Weak<DocumentEngine>, Box<dyn FnOnce()>)>>,
    pub(super) intersection_error: RefCell<Option<FrameOwnerLoadError>>,
    pub(super) intersection_deadline: Cell<Option<std::time::Instant>>,
    pub(super) effective_connection_type:
        Cell<weborigin::network_connection_type::WebEffectiveConnectionType>,
    /// The host's loader wake, given to every frame's FrameLoader (a frame
    /// created later takes it at FrameLoader::Init).
    pub(super) loading_wake: RefCell<Option<loader::network::URLWakeCallback>>,
    /// The Page's session storage namespace (Blink StorageNamespace, the
    /// Page supplement StorageNamespace::ProvideSessionStorageNamespaceTo
    /// installs, storage_namespace.cc:60-71; content's
    /// SessionStorageNamespaceImpl of the WebContents): every frame's
    /// Window reads its sessionStorage area here, across the Page's
    /// navigations. A new Page starts with an empty one.
    pub(super) session_storage: RefCell<Arc<webapi::dom_storage::SessionStorageNamespace>>,
}
pub(super) use super::session_history::FrameSessionHistory;
/// core/frame/local_frame.h. The main frame and every child frame are this
/// type with the same fields; the main frame differs only by having no
/// parent and no owner element (its client's embedder binding is the
/// host's WebLocalFrameClient).
pub(super) struct LocalFrame {
    pub(super) state: ContentFrameState,
    pub(super) domain: Weak<FrameTree>,
    pub(super) parent: u64,
    pub(super) navigation_lifecycle: Rc<
        interaction::embedder::navigation::FrameNavigationLifecycle,
    >,
    pub(super) owner_document: Weak<DocumentEngine>,
    previous: Cell<Option<u64>>,
    next: Cell<Option<u64>>,
    first_child: Cell<Option<u64>>,
    last_child: Cell<Option<u64>>,
    pub name: RefCell<Rc<[u16]>>,
    pub(super) unique_name: RefCell<navigation_history::unique_name::UniqueNameHelper>,
    pub(super) generation: Cell<u64>,
    pub(super) runtime: RefCell<Option<Rc<FrameDocument>>>,
    pub(super) pending_policy: RefCell<Option<FrameOwnerPolicy>>,
    pub(super) loading_client:
        std::cell::OnceCell<Rc<dyn dom::frame_owner_loading::FrameOwnerLoadingClient>>,
    /// LocalFrame::Loader (core/loader/frame_loader.h): the frame's
    /// FrameLoader (its DocumentLoader, provisional navigation, parent
    /// load-event delay and loading state), set by FrameLoader::Init.
    pub(super) loader: std::cell::OnceCell<Rc<loader::FrameLoader>>,
    /// LocalFrame::Client: the frame's one LocalFrameClientImpl.
    pub(super) client: std::cell::OnceCell<Rc<super::local_frame_client::LocalFrameClientImpl>>,
    /// LocalFrame's WindowProxyManager.
    pub(super) window_proxy: Rc<script_runner::window_proxy::WindowProxyManager>,
    /// The frame's session-history match state.
    pub(super) session_history: RefCell<FrameSessionHistory>,
    view: std::cell::OnceCell<Rc<LocalFrameView>>,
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
        // The Window's DOM host holds its FrameDocument; the frame's
        // Document leaves its Window with the frame.
        if let Some(runtime) = self.runtime.get_mut().take() {
            runtime.TakeWindow();
        }
    }
}
/// LocalFrame's actual Document, FrameLoader and LocalFrameView owners. The
/// local root alone owns PaintController/Compositor; children own native Layout.
pub(super) struct LocalFrameView {
    pub size: Cell<gfx::Size>,
    /// LocalFrameView::layout_size_ (SetLayoutSizeInternal): the local
    /// root's is the widget size, a child's its owner's content box.
    pub layout_size: Cell<layout::values::Size>,
    /// The view's viewport geometry Layout reads with its layout size.
    pub layout_viewport: Cell<Option<layout::values::ViewportGeometry>>,
    pub safe_area: Cell<Option<platform::display::SafeAreaInsets>>,
    /// The resident layout result's identity: advanced only when
    /// LocalFrameView::UpdateLayout ran (the LayoutView needed layout), not
    /// when a layout-clean result's PrePaint inputs are published.
    pub revision: Cell<u64>,
    /// `revision` when the local root's last UpdateLifecyclePhases read it,
    /// so a rendering update sees layouts a measurement ran in between.
    pub painted_revision: Cell<u64>,
    pub should_throttle: Cell<bool>,
    // LocalFrameView::first_layout_ and lifecycle_updates_throttled_ are
    // distinct from empty layout output and rendering throttling.
    pub first_layout: Cell<bool>,
    pub lifecycle_updates_throttled: Cell<bool>,
    pub needs_occlusion_tracking: Cell<bool>,
    pub rect_in_parent: Cell<foundation::PhysicalRect>,
    pub rect_in_parent_for_iov2: Cell<foundation::PhysicalRect>,
    pub rect_in_parent_stable_since: Cell<i64>,
    pub rect_in_parent_stable_since_for_iov2: Cell<i64>,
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
}
impl LocalFrameView {
    /// LocalFrameView::EnqueueStartOfLifecycleTask.
    pub(super) fn EnqueueStartOfLifecycleTask(&self, task: Box<dyn FnOnce()>) {
        self.start_of_lifecycle_tasks.borrow_mut().push(task);
    }
    /// The start-of-lifecycle tasks swapped out to run
    /// (local_frame_view.cc:2385-2395).
    pub(super) fn TakeStartOfLifecycleTasks(&self) -> Vec<Box<dyn FnOnce()>> {
        std::mem::take(&mut *self.start_of_lifecycle_tasks.borrow_mut())
    }
    pub(super) fn new() -> Self {
        Self {
            size: Cell::new(gfx::Size::default()),
            layout_size: Cell::new(Default::default()),
            layout_viewport: Cell::new(None),
            safe_area: Cell::new(None),
            revision: Cell::new(1),
            painted_revision: Cell::new(0),
            should_throttle: Cell::new(false),
            first_layout: Cell::new(true),
            lifecycle_updates_throttled: Cell::new(false),
            needs_occlusion_tracking: Cell::new(false),
            rect_in_parent: Default::default(),
            rect_in_parent_for_iov2: Default::default(),
            rect_in_parent_stable_since: Cell::new(0),
            rect_in_parent_stable_since_for_iov2: Cell::new(0),
            start_of_lifecycle_tasks: RefCell::new(Vec::new()),
            post_layout_display_lock_changed: Cell::new(false),
        }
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
    pub(super) fn ShouldSkipLifecycle(&self, doc: &FrameDocument) -> bool {
        self.lifecycle_updates_throttled.set(
            !self.DidFirstLayout()
                && !doc
                    .document
                    .borrow()
                    .GetDocument()
                    .HaveRenderBlockingResourcesLoaded(),
        );
        !self.LifecycleUpdatesActive() || self.should_throttle.get()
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
    frame: Rc<LocalFrame>,
    pub runtime: Rc<FrameDocument>,
    lifecycle: PagePaintLifecycle,
    parent_index: Option<usize>,
    is_cross_origin: bool,
    blocking_wheel_targets: Arc<[u64]>,
}
impl FrameTree {
    pub(super) fn WithParentLayout<T>(
        &self,
        frame: &LocalFrame,
        read: impl FnOnce(&layout::LayoutEngine) -> T,
    ) -> T {
        // The parent LayoutView's objects read their nodes on the parent
        // document's sequence (LayoutObject::GetNode).
        let parent = self.FrameDocument(frame.parent).expect("native frame parent Document");
        let _document_lease = super::LeaseLayoutDocument(&parent.document);
        let value = read(&parent.layout.borrow());
        value
    }
    /// The non-throttled child LocalFrameViews the local-root Paint walks
    /// (ForAllNonThrottledLocalFrameViews), in tree order, after the
    /// lifecycle laid each one out (PageState::
    /// UpdateStyleAndLayoutRecursive); this lays nothing out. Each view's
    /// rect in its parent is updated on the way (FrameView::
    /// UpdateViewportIntersection, local_frame_view.cc:4220-4254). Only
    /// source owners travel to the Paint pass.
    pub fn CollectPaintFrames(&self) -> io::Result<Vec<LocalFramePaint>> {
        let mut prepared = Vec::new();
        self.CollectChildPaintFrames(self.root, None, &mut prepared)?;
        Ok(prepared)
    }
    fn CollectChildPaintFrames(
        &self,
        parent: u64,
        parent_index: Option<usize>,
        prepared: &mut Vec<LocalFramePaint>,
    ) -> io::Result<()> {
        let children = self.Children(parent);
        if children.is_empty() {
            return Ok(());
        }
        // Frame::GetPage of the local root.
        let page = self
            .main_frame
            .Page()
            .ok_or_else(|| io::Error::other("local root detached"))?;
        let parent_runtime = self
            .FrameDocument(parent)
            .ok_or_else(|| io::Error::other("child parent Document detached"))?;
        let parent_layout = parent_runtime.layout.borrow();
        for frame in children {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            if runtime.view.ShouldSkipLifecycle(&runtime) {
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
            // FrameView owns the movement history. Use the same resident
            // IntersectionGeometry path as FrameView::UpdateViewportIntersection,
            // rather than substituting an embedded element's bounding box.
            let standardized_zoom = parent_runtime
                .document
                .borrow()
                .GetDocument()
                .StandardizedBrowserZoomEnabled();
            let geometry = parent_layout
                .Query().ComputeIntersectionGeometryForNode(
                    owner.Id(),
                    None,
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
            runtime
                .view
                .UpdateRectInParent(rect, page.InteractionEventClock().Now().ToInternalValue());
            // The child LayoutView's root fragment stays resident; Paint
            // borrows it (PaintInputs). The blocking wheel registry marked
            // its LayoutObjects through LayoutMutation::EventRegistry, which
            // PrePaint reads at each visit.
            if runtime.layout.borrow().GetLayoutResult().is_none() {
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
            self.CollectChildPaintFrames(frame.state.Identity(), Some(index), prepared)?;
        }
        Ok(())
    }
    /// The prepared child LayoutViews' borrowed root fragments, in
    /// `prepared` order (LayoutView::GetPhysicalFragment(0) of each child).
    pub fn ChildLayoutResults<'a>(
        layouts: &'a [std::cell::Ref<'_, layout::LayoutEngine>],
    ) -> Vec<LayoutPaintOutput<'a>> {
        layouts
            .iter()
            .map(|layout| {
                layout
                    .GetLayoutResult()
                    .expect("prepared child LayoutView result")
            })
            .collect()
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
        root_layout: &'a layout::LayoutEngine,
        prepared: &'a [LocalFramePaint],
        layouts: &'a [std::cell::Ref<'_, layout::LayoutEngine>],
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
        self.dirty.set(false);
    }

    /// The Page's frame tree with its main frame (Page::Page creates the
    /// main LocalFrame; the Page then initializes it, FrameLoader::Init on
    /// its initial empty Document, as FrameTree::Create does for a child).
    pub(super) fn new(
        page: super::frame_api::WeakPage,
        registry: Option<Rc<interaction::events::EventHandlerRegistryTargets>>,
    ) -> Rc<Self> {
        let root = NewFrameToken();
        Rc::new_cyclic(|domain| Self {
            main_frame: LocalFrame::new(
                ContentFrameState::new(root, None),
                registry,
                domain.clone(),
                0,
                Weak::new(),
                Rc::from(&[][..]),
                Default::default(),
                None,
            ),
            page,
            root,
            frames: Default::default(),
            session_entry_id: Cell::new(None),
            session_history_state: Default::default(),
            dirty: Cell::new(false),
            intersection_tasks: Default::default(),
            intersection_error: Default::default(),
            intersection_deadline: Cell::new(None),
            effective_connection_type: Cell::new(
                weborigin::network_connection_type::WebEffectiveConnectionType::Unknown,
            ),
            loading_wake: Default::default(),
            session_storage: RefCell::new(webapi::dom_storage::SessionStorageNamespace::new()),
        })
    }
    pub fn Frame(&self, token: u64) -> Option<Rc<LocalFrame>> {
        self.frames.borrow().get(&token).cloned()
    }
    pub fn IsVisible(&self) -> bool {
        self.main_frame
            .Page()
            .is_some_and(|page| page.page_visible.get())
    }
    pub fn NeedsLifecycle(&self) -> bool {
        self.dirty.get()
    }
    pub fn SubframeCount(&self) -> usize {
        self.frames.borrow().len()
    }
    pub fn DetachChildren(&self) {
        for child in self.Children(self.root) {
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
                    .Frame(*frame_identity)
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
                    .Frame(*frame_identity)
                    .ok_or(FrameOwnerLoadError::UnexpectedCreatedFrame)?;
                *frame.pending_policy.borrow_mut() = Some(policy.clone());
                Ok(())
            }
            // HTMLFrameOwnerElement / Frame::Navigate: the child frame's
            // FrameLoader::StartNavigation.
            Effect::Navigate { frame, navigation }
            | Effect::StartNavigation { frame, navigation } => {
                let target = self
                    .Frame(frame.State().Identity())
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
        let mut frame = self.FrameOrMain(parent).ok_or(missing)?;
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
    pub(crate) fn FrameDocument(&self, token: u64) -> Option<Rc<FrameDocument>> {
        self.FrameOrMain(token)?.CurrentDocument()
    }
    pub fn Document(&self, token: u64) -> Option<Rc<DocumentEngine>> {
        Some(self.FrameDocument(token)?.document.clone())
    }
    pub fn Resources(&self, token: u64) -> Option<Rc<DocumentResourceFetcher>> {
        self.FrameDocument(token)?.Resources()
    }
    fn AppendChild(&self, frame: &Rc<LocalFrame>) {
        let parent = self.Frame(frame.parent);
        let (first, last) = parent
            .as_ref()
            .map_or((&self.main_frame.first_child, &self.main_frame.last_child), |p| {
                (&p.first_child, &p.last_child)
            });
        frame.previous.set(last.get());
        if let Some(previous) = last.get().and_then(|id| self.Frame(id)) {
            previous.next.set(Some(frame.state.Identity()));
        } else {
            first.set(Some(frame.state.Identity()));
        }
        last.set(Some(frame.state.Identity()));
    }
    /// WebLocalFrameImpl::InitializeCoreFrameInternal: bind Frame::owner before
    /// Frame::Init/FrameLoader::Init installs the initial empty Document.
    pub fn Create(
        self: &Rc<Self>,
        parent: u64,
        owner: dom::Node,
        name: &[u16],
        is_created_by_script: bool,
    ) -> Result<Rc<LocalFrame>, FrameOwnerLoadError> {
        let page = self
            .main_frame
            .Page()
            .ok_or(FrameOwnerLoadError::MissingClient)?;
        let parent_document = self
            .FrameDocument(parent)
            .ok_or(FrameOwnerLoadError::ParentFrameFacts)?;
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
            Rc::downgrade(self),
            parent,
            Rc::downgrade(&parent_document.document),
            Rc::from(name),
            self.GenerateUniqueName(parent, name, is_created_by_script),
            Some(policy.clone()),
        );
        parent_document
            .document
            .borrow_mut()
            .GetDocumentMut()
            .InitializeFrame(frame.clone())
            .map_err(|_| FrameOwnerLoadError::UnexpectedCreatedFrame)?;
        self.frames
            .borrow_mut()
            .insert(frame.state.Identity(), frame.clone());
        self.AppendChild(&frame);
        self.MatchChildHistory(&frame);
        drop(page);
        if let Err(error) = frame.Init(&parent_document, &policy) {
            frame.DetachForRemove();
            return Err(error);
        }
        frame.ScheduleVisualUpdate();
        Ok(frame)
    }
    pub fn Children(&self, parent: u64) -> Vec<Rc<LocalFrame>> {
        let mut next = if parent == self.root {
            self.main_frame.first_child.get()
        } else {
            self.Frame(parent).and_then(|p| p.first_child.get())
        };
        let mut children = Vec::new();
        while let Some(frame) = next.and_then(|id| self.Frame(id)) {
            next = frame.next.get();
            children.push(frame);
        }
        children
    }
    fn Remove(&self, frame: &LocalFrame) {
        #[cfg(feature = "inspector")]
        self.main_frame.Client().WebClient().borrow_mut().DidRemoveFrame(frame.state.Identity());
        use browser_tracing::timeline as tl;
        tl::instant(tl::DETAIL, "FrameDeletedInBrowser", &|| {
            tl::json!({"data":{"frame":frame.state.Identity().to_string()}})
        });
        let parent = self.Frame(frame.parent);
        let (first, last) = parent
            .as_ref()
            .map_or((&self.main_frame.first_child, &self.main_frame.last_child), |p| {
                (&p.first_child, &p.last_child)
            });
        if let Some(previous) = frame.previous.get().and_then(|id| self.Frame(id)) {
            previous.next.set(frame.next.get());
        } else {
            first.set(frame.next.get());
        }
        if let Some(next) = frame.next.get().and_then(|id| self.Frame(id)) {
            next.previous.set(frame.previous.get());
        } else {
            last.set(frame.previous.get());
        }
        frame.previous.set(None);
        frame.next.set(None);
        self.frames.borrow_mut().remove(&frame.state.Identity());
        if let Some(page) = self.main_frame.Page() {
            if let Some(engine) = page.InteractionEngine() {
                engine.DetachFrame(&frame.state.Identity());
            }
        }
    }
}
impl FrameTree {
    /// Every local frame, the main frame first, in frame-tree order
    /// (FrameTree::TraverseNext from Page::MainFrame).
    pub(super) fn FramesInTreeOrder(&self) -> Vec<Rc<LocalFrame>> {
        let mut order = Vec::new();
        let mut stack = vec![self.main_frame.clone()];
        while let Some(frame) = stack.pop() {
            stack.extend(self.Children(frame.state.Identity()).into_iter().rev());
            order.push(frame);
        }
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
        for frame in self.FramesInTreeOrder() {
            if let Some(doc) = frame.CurrentDocument() {
                doc.AttachStyleEnvironment(&environment);
            }
        }
    }
}
impl LocalFrame {
    // content/browser/devtools/protocol/tracing_handler.cc:FillFrameData.
    pub(super) fn TraceFrameData(&self, url: &str) -> browser_tracing::timeline::Value {
        use browser_tracing::timeline::json;
        let mut data = json!({
            "frame": self.state.Identity().to_string(),
            "name": String::from_utf16_lossy(&self.name.borrow()),
            "processId": browser_tracing::trace_process_id(),
            "url": url.split('#').next().unwrap_or_default(),
            "isInPrimaryMainFrame": self.IsMainFrame(),
            "isOutermostMainFrame": self.IsMainFrame()
        });
        if !self.IsMainFrame() { data["parent"] = self.parent.to_string().into(); }
        data
    }

    /// FrameTree::SetName (frame_tree.cc:101-131), shared by the owner attribute and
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
        domain: Weak<FrameTree>,
        parent: u64,
        owner_document: Weak<DocumentEngine>,
        name: Rc<[u16]>,
        unique_name: navigation_history::unique_name::UniqueNameHelper,
        pending_policy: Option<FrameOwnerPolicy>,
    ) -> Rc<Self> {
        Rc::new(Self {
            event_handler_registry,
            state,
            domain,
            parent,
            navigation_lifecycle: Default::default(),
            owner_document,
            previous: Cell::new(None),
            next: Cell::new(None),
            first_child: Cell::new(None),
            last_child: Cell::new(None),
            name: RefCell::new(name),
            unique_name: RefCell::new(unique_name),
            generation: Cell::new(1),
            runtime: Default::default(),
            pending_policy: RefCell::new(pending_policy),
            loading_client: Default::default(),
            loader: Default::default(),
            client: Default::default(),
            window_proxy: script_runner::window_proxy::WindowProxyManager::new(),
            session_history: Default::default(),
            view: Default::default(),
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
        fetcher: Rc<ResourceFetcher>,
        document: &DocumentEngine,
        web_client: Rc<RefCell<dyn WebLocalFrameClient>>,
    ) {
        let client = Rc::new(super::local_frame_client::LocalFrameClientImpl::new(
            self, web_client,
        ));
        let loader = loader::FrameLoader::Init(
            fetcher,
            document.Handle(),
            client.clone() as Rc<dyn loader::LocalFrameClient>,
        );
        if let Some(wake) = self.Tree().and_then(|tree| tree.loading_wake.borrow().clone()) {
            loader.SetWakeCallback(wake);
        }
        assert!(self.client.set(client).is_ok(), "one LocalFrameClient per frame");
        assert!(self.loader.set(loader).is_ok(), "FrameLoader::Init runs once");
    }
    /// Frame::Init for a child frame: its initial empty Document, created
    /// from the parent and the owner's policy and committed by the initial
    /// DocumentLoader (FrameLoader::Init), then its FrameLoader over it.
    fn Init(
        self: &Rc<Self>,
        parent: &FrameDocument,
        policy: &FrameOwnerPolicy,
    ) -> Result<(), FrameOwnerLoadError> {
        let page = self.Page().ok_or(FrameOwnerLoadError::MissingClient)?;
        let parent_resources = parent
            .Resources()
            .ok_or(FrameOwnerLoadError::CreateLocalFrame)?;
        let document = Rc::new(DocumentEngine::FromDOM(
            dom::DOM::new_in(page.dom_allocator.clone()).WithoutEditingMutationQueue(),
        ));
        document
            .borrow_mut()
            .GetDocumentMut()
            .InitializeInitialLocalFrameDocument(parent.document.borrow().GetDocument(), policy);
        // LocalFrameView's child constructor is unsized until its owning
        // LayoutEmbeddedContent supplies the physical content-box dimensions
        // (the new view's layout size is empty).
        let (resources, fetcher) = parent_resources.ForChildDocument(
            document.Handle(),
            &page.FrameEnvironment(),
            document.borrow().GetDocument().BaseURL().AsStr().into(),
        );
        drop(page);
        // FrameLoader::Init's initial DocumentLoader commits the empty
        // Document synchronously (DocumentLoader::CommitNavigation for the
        // initial empty document).
        let mut initial = loader::document_loader::DocumentLoader::ForInitialLocalFrame(fetcher.clone());
        initial.BindRequiredDocumentPolicy(policy.required_document.clone());
        initial
            .InitializeLocalFrameDocument(document.borrow_mut().GetDocumentMut())
            .map_err(|_| FrameOwnerLoadError::InitialLocalFrameDocument)?;
        let web_client: Rc<RefCell<dyn WebLocalFrameClient>> = Rc::new(RefCell::new(
            super::local_frame_client::SubframeWebClient::new(self),
        ));
        self.InstallInitialDocument(document, fetcher, resources, web_client)?;
        Ok(())
    }
    /// Frame::Init for the main frame (Page::Page creates it): its initial
    /// empty Document is about:blank with that URL's security context, and
    /// its client binding is the host's WebLocalFrameClient. The install is
    /// the child frame's (`InstallInitialDocument`).
    pub(super) fn InitMainFrame(
        self: &Rc<Self>,
        fetcher: Rc<ResourceFetcher>,
        web_client: Rc<RefCell<dyn WebLocalFrameClient>>,
    ) -> Result<Rc<FrameDocument>, FrameOwnerLoadError> {
        let page = self.Page().ok_or(FrameOwnerLoadError::MissingClient)?;
        let document = Rc::new(DocumentEngine::FromDOM(
            dom::DOM::new_in(page.dom_allocator.clone()).WithoutEditingMutationQueue(),
        ));
        {
            let mut owner = document.borrow_mut();
            let document = owner.GetDocumentMut();
            document.SetIsInitialEmptyDocument(true);
            document.SetDocumentURL("about:blank".into());
            let origin = document.SecurityContext().Origin().clone();
            document.InitializeSecurityContextForNavigation(origin, false);
        }
        let resources = FrameDocument::CreateFetcher(self, &document, fetcher.clone());
        self.InstallInitialDocument(document, fetcher, resources, web_client)
    }
    /// FrameLoader::Init's install of the frame's initial empty Document, one
    /// path for the main frame and every child frame: the frame's FrameLoader
    /// and LocalFrameClientImpl over `web_client`, the Document's engines
    /// (PrepareDocument), its install (InstallPreparedDocument) and the
    /// frame's Interaction attach (DidAttachDocument).
    fn InstallInitialDocument(
        self: &Rc<Self>,
        document: Rc<DocumentEngine>,
        fetcher: Rc<ResourceFetcher>,
        resources: Rc<DocumentResourceFetcher>,
        web_client: Rc<RefCell<dyn WebLocalFrameClient>>,
    ) -> Result<Rc<FrameDocument>, FrameOwnerLoadError> {
        self.InitLoader(fetcher, &document, web_client);
        let runtime = self.PrepareDocument(document, resources, false)?;
        self.InstallPreparedDocument(runtime.clone(), true);
        self.DidAttachDocument(&runtime);
        Ok(runtime)
    }
    /// The outermost Document's own font owners (StyleEngine::StyleEngine,
    /// style_engine.cc:251-286; WebViewImpl::
    /// UpdateFontRenderingFromRendererPrefs, web_view_impl.cc:3647-3668):
    /// its FontEngine in the Page's FontCache session (the previous
    /// Document's context, the Page's platform faces and environment), and
    /// the CSSFontSelector over it, which becomes the Page environment's
    /// FontCache when the Document commits (PageState::
    /// DidCommitMainFrameDocument). A navigation replaces the
    /// document-owned AnimationEngine while the Page's compositor survives:
    /// the previous Document's KeyframeModel identities reach the new
    /// Document's first transaction, so no animation keeps ticking against a
    /// retired property-tree element id.
    fn PrepareOutermostDocument(
        &self,
        document: Rc<DocumentEngine>,
        view: Rc<LocalFrameView>,
    ) -> Result<Rc<FrameDocument>, FrameOwnerLoadError> {
        let page = self.Page().ok_or(FrameOwnerLoadError::MissingClient)?;
        let environment = page.FrameEnvironment();
        document
            .borrow()
            .GetDocument()
            .InitializeCanvasRuntimeFeatures(
                environment.canvas_draw_element_enabled,
                foundation::RuntimeEnabledFeatures::ElementCanvasTransformEnabled(),
            );
        document.borrow_mut().GetDocumentMut().BindDOMWindow();
        document.borrow().GetDocument().SetLifecycleActive(true);
        // The platform provider's context (FontCache::Invalidate advances
        // both together); the replaced Document's FontEngine holds it.
        let font_context = environment
            .font_engine
            .as_ref()
            .map(|engine| engine.with_mut(|engine| engine.Query().ContextVersion()))
            .unwrap_or_default();
        let mut font_engine = font_engine::FontEngine::new(
            font_context,
            environment.font_backend_factory.clone(),
        );
        font_engine
            .Apply(font_engine::mutation::FontMutation::DeviceScaleFactorChanged(
                (environment.device_pixel_ratio
                    / environment.layout_zoom_factor.max(f64::MIN_POSITIVE)) as f32,
            ))
            .expect("device scale factor mutation");
        font_engine
            .Apply(font_engine::mutation::FontMutation::SetFaces(
                page.platform_fonts.iter().cloned().collect(),
            ))
            .expect("initial font catalog mutation");
        font_engine
            .Apply(font_engine::mutation::FontMutation::SystemSettingsChanged(
                page.font_settings.clone(),
            ))
            .expect("system font settings mutation");
        font_engine
            .Apply(font_engine::mutation::FontMutation::BindQueryCollector(Some(
                font_engine::system::FontQueryCollector::default(),
            )))
            .expect("query collector binding");
        let font_engine = font_engine::FontEngineHandle::new(font_engine);
        // StyleEngine::StyleEngine creates the Document's CSSFontSelector
        // over the FontCache (style_engine.cc:251-286).
        let style_engine = style::StyleEngine::WithFontEngine(&document.borrow(), font_engine);
        Ok(Rc::new(FrameDocument::new(
            document,
            style_engine,
            layout::LayoutEngine::new_in(&crate::CreateLayoutRegistry(), page.layout_allocator.clone()),
            view,
        )))
    }
    /// DocumentLoader::CommitNavigation's new Document for this frame,
    /// built while the previous Document is still current: its StyleEngine
    /// and font owners, LocalFrameView, resource fetcher and the frame-owner
    /// loading client. The new Document's Layout and resource catalog take
    /// the Page's environment (with the Document's own FontCache) and the
    /// layout size of the view, which the LocalFrameView keeps across its
    /// Documents.
    pub(super) fn PrepareDocument(
        self: &Rc<Self>,
        document: Rc<DocumentEngine>,
        resources: Rc<DocumentResourceFetcher>,
        credentialless: bool,
    ) -> Result<Rc<FrameDocument>, FrameOwnerLoadError> {
        let page = self.Page().ok_or(FrameOwnerLoadError::MissingClient)?;
        let view = self.View();
        // Blink: the outermost Document's StyleEngine creates the Page's
        // CSSFontSelector over its own FontCache session
        // (StyleEngine::StyleEngine, style_engine.cc:251-286); every child
        // Document binds that one.
        let runtime = if self.IsMainFrame() {
            self.PrepareOutermostDocument(document, view)?
        } else {
            // StyleEngine::StyleEngine: the child Document's StyleEngine
            // binds the Page's CSSFontSelector (over the outermost
            // Document's FontEngine) and reads this frame's MediaValues and
            // LayoutTheme. Later changes arrive at their writers.
            let environment = page.FrameEnvironment();
            let mut style = match environment.font_engine.clone() {
                Some(fonts) => style::StyleEngine::WithFontEngine(&document.borrow(), fonts),
                None => style::StyleEngine::new(&document.borrow()),
            };
            {
                let facts = crate::page::lifecycle::FrameMediaFactsFor(
                    &view,
                    &environment,
                    page.settings.preferred_color_scheme.get(),
                    page.settings.forced_colors.get(),
                    page.settings.pointer_device.get(),
                );
                let _ = style.Apply(
                    &mut document.borrow_mut(),
                    style::mutation::StyleMutation::FrameMediaChanged(&facts),
                );
            }
            Rc::new(FrameDocument {
                window_credentialless: credentialless,
                ..FrameDocument::new(
                    document,
                    style,
                    layout::LayoutEngine::new_in(&crate::CreateLayoutRegistry(), page.layout_allocator.clone()),
                    view,
                )
            })
        };
        // A navigation replaces this frame's document timeline, while the
        // local root's compositor survives.
        if let Some(previous) = self.CurrentDocument() {
            let mut removals = runtime.pending_property_animation_removals.borrow_mut();
            removals.extend(previous.pending_property_animation_removals.borrow().iter().copied());
            removals.extend(previous.animation_engine.borrow_mut().CancelAllCompositorAnimations());
        }
        self.ConnectDocument(&runtime, resources);
        // A new Document's Layout has nothing laid out yet; its first
        // lifecycle runs layout regardless of this invalidation.
        let _first_layout = runtime.ApplyFrameEnvironment(&page.EnvironmentForDocument(&runtime));
        runtime.AdoptViewLayoutSize();
        Ok(runtime)
    }
    /// The frame's services a new Document binds before it is installed:
    /// HTMLFrameOwnerElement's loading client (child frames of this
    /// Document are created through this frame) and the Document's fetcher.
    pub(super) fn ConnectDocument(
        self: &Rc<Self>,
        runtime: &Rc<FrameDocument>,
        resources: Rc<DocumentResourceFetcher>,
    ) {
        let client = self.loading_client.get_or_init(|| {
            let client: Rc<dyn dom::frame_owner_loading::FrameOwnerLoadingClient> =
                Rc::new(super::frame_owner_loading::LocalFrameOwnerLoadingClient {
                    domain: self.domain.clone(),
                    parent: self.state.Identity(),
                });
            client
        });
        dom::frame_owner_loading::BindFrameOwnerLoadingClient(&runtime.document.Handle(), client);
        if let Some(page) = self.Page() {
            resources.SetFontDataFactory(page.font_data_factory.clone());
        }
        runtime.ConnectResources(self, resources);
    }
    /// LocalFrame::View: the frame's LocalFrameView, created with its first
    /// Document and kept across its Documents.
    pub(super) fn View(&self) -> Rc<LocalFrameView> {
        self.view.get_or_init(|| Rc::new(LocalFrameView::new())).clone()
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
        runtime: Rc<FrameDocument>,
        reuse_window: bool,
    ) {
        runtime.BindFrame(self);
        if !reuse_window {
            *self.window_performance_timing.borrow_mut() =
                Rc::new(webapi::realm_global::WindowPerformanceTiming::new());
        }
        let timing = self.window_performance_timing.borrow().clone();
        self.BindWindowEventTiming(&runtime.document, &timing);
        let old = self.runtime.borrow_mut().take();
        if let Some(old) = old {
            // The replaced Document leaves its Window (the commit took it
            // first to hand it to WindowAgent::InitializeWindow).
            old.TakeWindow();
            if let Some(domain) = self.domain.upgrade() {
                for child in domain.Children(self.state.Identity()) {
                    child.DetachForRemove();
                }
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
            old.document.borrow_mut().GetDocumentMut().SetDisplayLockDocumentHasView(false);
            if reuse_window {
                // The reused Window outlives the Document it served
                // (document_loader.cc:2836-2848).
                old.document.borrow().GetDocument().ShutdownForWindowReuse();
            } else {
                old.document
                    .borrow()
                    .GetDocument()
                    .SetLifecycleActive(false);
            }
            self.generation.set(self.generation.get().wrapping_add(1));
        }
        runtime
            .view
            .revision
            .set(runtime.view.revision.get().wrapping_add(1));
        runtime.view.first_layout.set(true);
        runtime.view.lifecycle_updates_throttled.set(false);
        runtime.view.needs_occlusion_tracking.set(false);
        runtime.view.rect_in_parent.set(Default::default());
        runtime.view.rect_in_parent_for_iov2.set(Default::default());
        runtime.view.rect_in_parent_stable_since.set(0);
        runtime.view.rect_in_parent_stable_since_for_iov2.set(0);
        *self.runtime.borrow_mut() = Some(runtime.clone());
        // The installed Document's Document::View() is this frame's
        // LocalFrameView: its DisplayLockContexts are ConnectedToView
        // (display_lock_context.cc:1098-1100), so a forced update scope
        // (getBoundingClientRect inside a closed <details>) dirties layout.
        runtime.document.borrow_mut().GetDocumentMut().SetDisplayLockDocumentHasView(true);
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
                runtime.AttachStyleEnvironment(&page.FrameStyleEnvironment());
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
    pub(super) fn DidAttachDocument(self: &Rc<Self>, runtime: &Rc<FrameDocument>) {
        let Some(page) = self.Page() else { return };
        if let Some(registered) = &page.interaction {
            registered.Attach(self, runtime);
        } else {
            Self::InstallDocumentLifecycle(runtime);
        }
    }

    fn InstallDocumentLifecycle(runtime: &Rc<FrameDocument>) {
        // LocalFrame::SetView: the frame's LocalFrameView serves the
        // Document's lifecycle requests (Document::UpdateStyleAndLayout*).
        let lifecycle = runtime.document.borrow().GetDocument().Lifecycle().clone();
        super::lifecycle::FrameLifecycleHost::Install(Rc::downgrade(runtime), &lifecycle);
    }

    pub(super) fn AttachInteraction(
        self: &Rc<Self>,
        runtime: &Rc<FrameDocument>,
        interaction: &interaction::InteractionEngine,
    ) {
        // LocalFrame::GetEventHandlerRegistry: the local root's registry,
        // the one every frame of the Page attaches with.
        let (Some(page), Some(tree), Some(event_handler_registry)) =
            (self.Page(), self.Tree(), self.GetEventHandlerRegistry())
        else {
            return;
        };
        let token = self.state.Identity();
        let document = runtime.document.Handle();
        // LocalFrame::GetFrameScheduler (the frame's task runners and
        // clocks).
        let scheduler = super::frame_scheduler::LocalFrameScheduler::For(self);
        let engine = interaction.Attach(
            token,
            &document,
            interaction::embedder::frame::doors::FrameAttachment {
                host: super::frame_view_host::FrameViewHost::For(&tree),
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
        let controller =
            interaction::embedder::forms::PageFormController::Install(document.clone(), engine.clone());
        let _ = runtime.form_controller.set(controller);
        // WindowInit borrows these same owners for commit and lazy WindowProxy
        // creation. Even the initial empty Document can be reached by a proxy.
        if page.WindowAgent().is_some() {
            runtime.window_bindings.get_or_init(|| &super::local_frame_window::WindowBindings::SCRIPTED);
        }
    }
    /// Document::SetFocusedElement / SetHoverElement / SetActiveElement for
    /// the frame's Document `runtime`: the Document records selector and
    /// paint invalidation; the Window's bindings learn the focused node.
    pub(super) fn SetUserInteractionState(
        &self,
        runtime: &Rc<FrameDocument>,
        mutation: dom::InteractionStateMutation,
    ) {
        let invalidation = {
            let layout = runtime.layout.borrow();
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
                // records the child's lifecycle (FrameTree::NeedsLifecycle).
                if let Some(tree) = self.Tree() {
                    tree.dirty.set(true);
                }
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
        let Some(domain) = self.domain.upgrade() else {
            return;
        };
        let Some(owner) = domain.Frame(self.state.Identity()) else {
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
        for child in domain.Children(self.state.Identity()) {
            child.DetachForRemove();
        }
        let runtime = self.runtime.borrow().clone();
        if let Some(runtime) = runtime {
            // No successor Document will collect these cancellations. The
            // compositor animations belong to the local root's AnimationHost
            // (LayerTreeView of the local root's WebFrameWidget), so a
            // removed subframe hands its cancellations to the local root.
            if !self.IsLocalRoot() {
                if let Some(root) = domain.main_frame.CurrentDocument() {
                    let mut removals = root.pending_property_animation_removals.borrow_mut();
                    removals.extend(runtime.pending_property_animation_removals.borrow().iter().copied());
                    removals.extend(runtime.animation_engine.borrow_mut().CancelAllCompositorAnimations());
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
            let _ = document
                .borrow_mut()
                .GetDocumentMut()
                .DisconnectFrameOwner(&source);
        }
        domain.Remove(self);
        domain.dirty.set(true);
    }
}

impl FrameTree {
    /// The main frame's LocalFrameView.
    pub(super) fn MainFrameView(&self) -> &Rc<LocalFrameView> {
        self.main_frame.view.get().expect("main frame view")
    }
}
