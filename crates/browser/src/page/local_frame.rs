//! Same-Page native LocalFrame owners. This is Frame/FrameTree assembly, not a
//! second Page or a projection of DOM/Layout. Source frame.cc:520-560,591-641;
//! web_local_frame_impl.cc:2391-2517; local_frame.cc:425-507.
use super::*;
use dom::{
    content_frames::{ContentFrameSource, ContentFrameState},
    frame_lifecycle::FrameLifecycleState,
    frame_owner_loading::{FrameOwnerLoadError, FrameOwnerPolicy},
    };
use interaction::embedder::hit_test::{
    HitTestLocation, HitTestResultRequest, ChildFrameHitTestResult, LocalChildFrameFacts,
    LocalChildFrameHitTest, NativeHitTestRequiredPort, LocalChildFrameIdentity,
    PreparedLocalChildFrameQueries, PreparedLayoutViewLifecycle,
    PreparedResidentLayoutView, ResidentQueryServices, ResidentQueryViewport,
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
    pub(super) focus_identity: Rc<()>,
    pub(super) form_state_tasks:
        RefCell<std::collections::VecDeque<(Weak<FrameDocument>, Box<dyn FnOnce()>)>>,
    pub(super) focus_frames: RefCell<HashMap<u64, Rc<super::local_frame_focus::NativeFocusFrame>>>,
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
}
/// A frame's session-history match state (content's FrameNavigationEntry
/// for this frame): the history item a pending child navigation restores
/// and the item tree its committed Document restored from.
#[derive(Default)]
pub(super) struct FrameSessionHistory {
    pub(super) pending_history_restore: Option<Arc<navigation_history::HistoryItemSnapshot>>,
    pub(super) committed_history_restore: Option<Arc<navigation_history::HistoryItemSnapshot>>,
}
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
    pub(super) anchor_navigation: std::cell::OnceCell<
        Rc<super::navigation_api::anchor_navigation::NativeAnchorNavigationHost>,
    >,
    view: std::cell::OnceCell<Rc<LocalFrameView>>,
    pub(super) window_performance_timing:
        RefCell<Rc<webapi::realm_global::WindowPerformanceTiming>>,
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
    pub revision: Cell<u64>,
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
}
impl LocalFrameView {
    pub(super) fn new() -> Self {
        Self {
            size: Cell::new(gfx::Size::default()),
            revision: Cell::new(1),
            should_throttle: Cell::new(false),
            first_layout: Cell::new(true),
            lifecycle_updates_throttled: Cell::new(false),
            needs_occlusion_tracking: Cell::new(false),
            rect_in_parent: Default::default(),
            rect_in_parent_for_iov2: Default::default(),
            rect_in_parent_stable_since: Cell::new(0),
            rect_in_parent_stable_since_for_iov2: Cell::new(0),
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
pub(super) struct LocalFrameQueries<'a> {
    pub domain: &'a FrameTree,
    pub paint: &'a paint::PaintEngine,
}
struct CurrentLocalFrameQuery<'a> {
    queries: &'a LocalFrameQueries<'a>,
    frame: Rc<LocalFrame>,
    generation: u64,
}
impl PreparedLocalChildFrameQueries for LocalFrameQueries<'_> {
    fn ForFrame(
        &self,
        frame_identity: u64,
    ) -> Result<Box<dyn LocalChildFrameHitTest + '_>, NativeHitTestRequiredPort> {
        let frame = self
            .domain
            .Frame(frame_identity)
            .ok_or(NativeHitTestRequiredPort::LocalChildFrame { frame_identity })?;
        let generation = frame.generation.get();
        Ok(Box::new(CurrentLocalFrameQuery {
            queries: self,
            frame,
            generation,
        }))
    }
}
impl CurrentLocalFrameQuery<'_> {
    fn Required(&self) -> NativeHitTestRequiredPort {
        NativeHitTestRequiredPort::LocalChildFrame {
            frame_identity: self.frame.state.Identity(),
        }
    }
    fn Validate(&self) -> Result<Rc<FrameDocument>, NativeHitTestRequiredPort> {
        if self.frame.generation.get() != self.generation
            || self.frame.state.Lifecycle().GetState() != FrameLifecycleState::Attached
        {
            return Err(self.Required());
        }
        self.frame
            .runtime
            .borrow()
            .clone()
            .ok_or_else(|| self.Required())
    }
}
impl LocalChildFrameHitTest for CurrentLocalFrameQuery<'_> {
    fn Facts(&self) -> Result<LocalChildFrameFacts, NativeHitTestRequiredPort> {
        let runtime = self.Validate()?;
        let doc = runtime.document.borrow();
        let state = doc.GetDocument().Lifecycle().GetState();
        let facts = LocalChildFrameFacts {
            should_throttle_rendering: runtime.view.should_throttle.get(),
            has_document: true,
            is_prepaint_clean: state >= dom::document_lifecycle::LifecycleState::PrePaintClean
                && state < dom::document_lifecycle::LifecycleState::Stopping,
            has_layout_view: runtime.layout.borrow().Pointer().HasLayoutView(),
        };
        Ok(facts)
    }
    fn HitTestNoLifecycleUpdate<'r>(
        &self,
        location: &HitTestLocation,
        request: &HitTestResultRequest<'r, ()>,
    ) -> Result<ChildFrameHitTestResult<'r>, NativeHitTestRequiredPort> {
        let runtime = self.Validate()?;
        // LayoutView::HitTest reads each LayoutObject's node on the child
        // document's sequence (LayoutObject::GetNode).
        let _document_lease = super::LeaseLayoutDocument(&runtime.document);
        let layout = runtime.layout.borrow();
        let result = layout.GetLayoutResult().ok_or_else(|| self.Required())?;
        let cursor = result.PaintCursor();
        let view = layout
            .Pointer()
            .ResidentLayoutView()
            .ok_or_else(|| self.Required())?;
        layout.Query().Output().ok_or_else(|| self.Required())?;
        let nodes = interaction::embedder::hit_test::ResidentDOMNodes::new(
            runtime.document.Handle(),
            self.queries,
            super::resident_editing_positions::EditingPositions(&runtime),
            Arc::new(paint_skia::svg_shape_path::SkiaNativePathFactory),
        );
        let services = ResidentQueryServices::new(
            self.queries.paint.Query(),
            cursor,
            &nodes,
            self,
            &paint_skia::path_hit_test::SkiaPathHitTestFactory,
        );
        let lifecycle = CurrentLocalFrameView {
            query: self,
            runtime: &runtime,
        };
        let query = PreparedResidentLayoutView::new(
            view,
            cursor,
            &services,
            &lifecycle,
            &runtime.hit_test,
        )?;
        let result = query.HitTestNoLifecycleUpdate(location, request)?;
        nodes.CheckQuery().map_err(|_| self.Required())?;
        self.Validate()?;
        Ok(result)
    }
}
impl ResidentQueryViewport for CurrentLocalFrameQuery<'_> {
    fn RootFrameToVisualViewport(&self, point: gfx::Point) -> gfx::Point {
        point
    }
}
struct CurrentLocalFrameView<'a> {
    query: &'a CurrentLocalFrameQuery<'a>,
    runtime: &'a FrameDocument,
}
impl PreparedLayoutViewLifecycle for CurrentLocalFrameView<'_> {
    fn Identity(&self) -> LocalChildFrameIdentity {
        LocalChildFrameIdentity {
            frame: self.query.frame.state.Identity(),
            local_root: self.query.queries.domain.root,
            document_generation: self.query.frame.generation.get(),
        }
    }
    fn IsPrePaintClean(&self) -> bool {
        let doc = self.runtime.document.borrow();
        let state = doc.GetDocument().Lifecycle().GetState();
        state >= dom::document_lifecycle::LifecycleState::PrePaintClean
            && state < dom::document_lifecycle::LifecycleState::Stopping
    }
    fn PreparedRevision(&self) -> u64 {
        self.runtime.view.revision.get()
    }
    fn DomTreeVersion(&self) -> u64 {
        self.runtime
            .document
            .borrow()
            .GetDocument()
            .DomTreeVersion()
    }
    fn FrameSize(&self) -> Option<gfx::Size> {
        Some(self.runtime.view.size.get())
    }
    fn DocumentToFrameOffset(&self) -> foundation::PhysicalOffset {
        let layout = self.runtime.layout.borrow();
        -layout
            .Pointer()
            .LayoutViewScrolledContentOffset()
            .expect("prepared child LayoutView")
    }
    fn HasActiveUnboundedElements(&self) -> bool {
        // There is no unbounded activation producer in this embedding. Its
        // source feature is disabled, so LayoutView never enters this branch.
        assert!(!foundation::RuntimeEnabledFeatures::UnboundedElementEnabled());
        false
    }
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
    /// UpdateChildFramesStyleAndLayout); this lays nothing out. Each view's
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
                .map_err(|error| {
                    io::Error::other(format!("child FrameView intersection: {error:?}"))
                })?;
            drop(parent_document_lease);
            let rect = geometry.intersection_rect;
            let scale = page.constraints.borrow().device_pixel_ratio as f32;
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
                blocking_wheel_targets: super::local_frame_scroll::InteractionScrollOwner::new(
                    &frame, &runtime,
                )
                .BlockingWheelTargets(),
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
    pub(super) fn new(page: super::frame_api::WeakPage) -> Rc<Self> {
        let root = NewFrameToken();
        Rc::new_cyclic(|domain| Self {
            main_frame: LocalFrame::new(
                ContentFrameState::new(root, None),
                domain.clone(),
                0,
                Weak::new(),
                Rc::from(&[][..]),
                Default::default(),
                None,
            ),
            page,
            root,
            focus_identity: Rc::new(()),
            focus_frames: Default::default(),
            form_state_tasks: Default::default(),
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
        })
    }
    pub fn Frame(&self, token: u64) -> Option<Rc<LocalFrame>> {
        self.frames.borrow().get(&token).cloned()
    }
    pub fn IsVisible(&self) -> bool {
        self.main_frame
            .Page()
            .is_some_and(|page| page.performance_visible.get())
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
                if *frame.name.borrow() != name {
                    *frame.name.borrow_mut() = name;
                    frame.UpdateUniqueName();
                }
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
                target.StartOwnerNavigation(navigation.clone());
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
        let constraints = page.constraints.borrow().clone();
        drop(page);
        if let Err(error) = frame.Init(constraints, &parent_document, &policy) {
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
        self.focus_frames
            .borrow_mut()
            .remove(&frame.state.Identity());
        if let Some(page) = self.main_frame.Page() {
            page.interaction_engine.DetachFrame(&frame.state.Identity());
        }
    }
}
impl FrameTree {
    /// The Page's FocusController, owned by the interaction engine's FocusUnit.
    pub(super) fn FocusControllerOwner(
        &self,
    ) -> Option<Rc<interaction::embedder::focus::FocusController>> {
        self.main_frame.Page()?.interaction_engine.Focus().Controller()
    }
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
    /// LocalFrame::LocalFrame: one constructor for the main frame and every
    /// child frame. The frame's FrameLoader and client are bound by
    /// `InitLoader` once the frame is shared.
    fn new(
        state: ContentFrameState,
        domain: Weak<FrameTree>,
        parent: u64,
        owner_document: Weak<DocumentEngine>,
        name: Rc<[u16]>,
        unique_name: navigation_history::unique_name::UniqueNameHelper,
        pending_policy: Option<FrameOwnerPolicy>,
    ) -> Rc<Self> {
        Rc::new(Self {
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
            anchor_navigation: Default::default(),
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
        mut constraints: ConstraintSpace,
        parent: &FrameDocument,
        policy: &FrameOwnerPolicy,
    ) -> Result<(), FrameOwnerLoadError> {
        let parent_resources = parent
            .Resources()
            .ok_or(FrameOwnerLoadError::CreateLocalFrame)?;
        let document = Rc::new(DocumentEngine::new());
        document
            .borrow_mut()
            .GetDocumentMut()
            .InitializeInitialLocalFrameDocument(parent.document.borrow().GetDocument(), policy);
        // LocalFrameView's child constructor is unsized until its owning
        // LayoutEmbeddedContent supplies the physical content-box dimensions.
        constraints.available_size = layout::values::Size {
            width: 0.0,
            height: 0.0,
        };
        constraints.viewport = None;
        let constraints = Rc::new(RefCell::new(constraints));
        let (resources, fetcher) = parent_resources.ForChildDocument(
            document.Handle(),
            constraints.clone(),
            document.borrow().GetDocument().BaseURL().AsStr().into(),
        );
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
        self.InitLoader(fetcher, &document, web_client);
        let runtime = self.PrepareDocument(document, resources, constraints, false)?;
        self.InstallPreparedDocument(runtime.clone(), true);
        self.DidAttachDocument(&runtime);
        Ok(())
    }
    /// DocumentLoader::CommitNavigation's new Document for this frame,
    /// built while the previous Document is still current: its StyleEngine
    /// and font owners, LocalFrameView, resource fetcher and the frame-owner
    /// loading client.
    pub(super) fn PrepareDocument(
        self: &Rc<Self>,
        document: Rc<DocumentEngine>,
        resources: Rc<DocumentResourceFetcher>,
        constraints: Rc<RefCell<ConstraintSpace>>,
        credentialless: bool,
    ) -> Result<Rc<FrameDocument>, FrameOwnerLoadError> {
        let page = self.Page().ok_or(FrameOwnerLoadError::MissingClient)?;
        let view = self.View();
        let runtime = if self.IsMainFrame() {
            // Blink: the outermost Document's StyleEngine creates the Page's
            // CSSFontSelector over its own FontCache session
            // (StyleEngine::StyleEngine, style_engine.cc:251-286); every
            // child Document binds that one (r10 S3: PrepareDocument's one
            // main-frame branch).
            page.PrepareMainDocument(document, view)
        } else {
            let mut style = style::StyleEngine::new(&document.borrow());
            // StyleEngine::StyleEngine: the child Document's StyleEngine
            // binds the Page's CSSFontSelector and reads this frame's
            // MediaValues and LayoutTheme (AttachStyleEnvironment). Later
            // changes arrive at their writers.
            {
                let constraints = constraints.borrow();
                let _ = crate::page::lifecycle::style_step::AttachStyleEnvironment(
                    &mut style,
                    &mut document.borrow_mut(),
                    &constraints,
                    crate::page::lifecycle::style_step::MediaValuesForLayout(
                        &constraints,
                        page.preferred_color_scheme.get(),
                        page.forced_colors.get(),
                    ),
                    page.MainDocument().StyleFontMetrics(),
                );
            }
            Rc::new(FrameDocument {
                window_credentialless: credentialless,
                ..FrameDocument::new(
                    document,
                    style,
                    layout::LayoutEngine::new(&crate::CreateLayoutRegistry()),
                    view,
                    constraints,
                )
            })
        };
        drop(page);
        self.ConnectDocument(&runtime, resources);
        Ok(runtime)
    }
    /// The frame's services a new Document binds before it is installed:
    /// HTMLFrameOwnerElement's loading client (child frames of this
    /// Document are created through this frame), the Document's fetcher
    /// and its scroll animators.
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
        runtime.ConnectResources(self, resources);
        runtime.InstallProgrammaticScroll(self);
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
        if let Some(page) = self.Page() {
            page.ValidationMessageFrameDetached(self.state.Identity());
            page.native_event_handler_host
                .layout_shift_trackers
                .borrow_mut()
                .remove(&self.state.Identity());
            page.native_event_handler_host
                .accessibility_caches
                .borrow_mut()
                .remove(&self.state.Identity());
        }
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
                page.interaction_engine.DetachFrame(&self.state.Identity());
            }
            old.Shutdown();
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
    /// Interaction (EventHandler, FrameSelection, Editor, ...) is attached
    /// to the Page's InteractionEngine for `runtime` (InteractionEngine::
    /// Attach, the one attach for every frame), then the frame's
    /// LocalFrameView, focus, form and EventHandler services bind over it.
    /// It runs before the Document's Window (WindowInit takes the frame's
    /// Interaction and FormController).
    pub(super) fn DidAttachDocument(self: &Rc<Self>, runtime: &Rc<FrameDocument>) {
        let (Some(page), Some(tree)) = (self.Page(), self.Tree()) else {
            return;
        };
        let token = self.state.Identity();
        let document = runtime.document.Handle();
        let client = FrameClient::For(self);
        let engine = page.interaction_engine.Attach(
            token,
            &document,
            interaction::embedder::frame::doors::FrameAttachment {
                host: super::frame_view_host::FrameViewHost::For(&tree),
                chrome: client.clone(),
                client: client.clone(),
                scheduler: client.clone(),
                editing: runtime.editing.clone(),
                // The Window's listener invoker binds when the Window exists.
                listeners: None,
            },
        );
        *runtime.interaction.borrow_mut() = Some(engine.clone());
        // SelectType's host and the frame's LocalFrameView services.
        client.InstallSelectControlHost(&engine, runtime);
        engine.Bind(interaction::mutation::InteractionBinding::MouseFrameGeometry(Some(
            client.clone(),
        )));
        engine.Bind(interaction::mutation::InteractionBinding::PointerInput {
            controls: client.clone(),
        });
        engine.Bind(interaction::mutation::InteractionBinding::FormNavigationPreparation(Some(
            client.clone(),
        )));
        engine.Bind(interaction::mutation::InteractionBinding::WindowPerformance(
            self.window_performance_timing.borrow().EventTimingSource(),
        ));
        engine
            .FormControlState()
            .SetValidationPatternEngine(webapi::form_validation::CreateValidationPatternEngine());
        // LocalFrame::SetView: the frame's LocalFrameView serves the
        // Document's lifecycle requests (Document::UpdateStyleAndLayout*).
        let lifecycle = runtime.document.borrow().GetDocument().Lifecycle().clone();
        super::lifecycle::FrameLifecycleHost::Install(Rc::downgrade(runtime), &lifecycle);
        let focus_frame = Rc::downgrade(self);
        assert!(engine.Bind(interaction::mutation::InteractionBinding::FocusNavigation {
            host: client.clone(),
            selection: client.clone(),
            policy: interaction::embedder::focus::FocusNavigationPolicy {
                tabs_to_links: true,
                spatial_navigation_enabled: false,
            },
            // FocusController's emitted effect is active-state custom
            // scrollbar invalidation: the frame repaints.
            effects: Rc::new(move |_| {
                if let Some(frame) = focus_frame.upgrade() {
                    frame.ScheduleVisualUpdate();
                }
            }),
        }));
        // The Document's FormController (Document::GetFormController); its
        // restore tasks run on the frame tree's form-state task queue.
        let controller =
            interaction::embedder::forms::PageFormController::Install(document.clone(), engine.clone());
        let task_frame = Rc::downgrade(self);
        let task_runtime = Rc::downgrade(runtime);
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
        let _ = runtime
            .frame_interaction
            .set(super::local_frame_focus::FrameInteraction {
                pending_submissions: Default::default(),
                controller,
            });
        // The frame's EventHandler embedding and anchor navigation host.
        engine.Bind(interaction::mutation::InteractionBinding::AnchorNavigationHost(
            tree.AnchorNavigationHost(token)
                .map(|host| host as Rc<dyn interaction::mutation::AnchorNavigationHost>),
        ));
        if engine.NativeFrameSource().is_none() {
            engine.SetEventHandlerEmbedding(
                &document,
                super::native_event_handler_host::NativeEventHandlerEmbedding::new(&tree, token),
            );
        }
        if self.IsLocalRoot() {
            // Page::GetFocusController: the Page's FocusController is the
            // local root's frame's, handed over at each of its commits.
            page.interaction_engine
                .Focus()
                .SetController(engine.FocusControllerOwner());
            if let Some(controller) = engine.FocusControllerOwner() {
                controller.SetFocusedFrame(tree.FocusFrame(tree.root), false);
            }
        }
    }
    /// The frame's EventHandler / Editor outputs: InteractionEngine's Page
    /// sink delivers each with the frame that produced it, the main frame's
    /// as an iframe's. A Document the frame no longer shows takes none.
    pub(super) fn DispatchInteractionOutput(
        &self,
        output: interaction::output::InteractionOutput,
    ) {
        let Some(runtime) = self.CurrentDocument() else {
            return;
        };
        match output {
            interaction::output::InteractionOutput::DocumentMutation(mutation) => {
                runtime
                    .document
                    .ApplyDOMMutation(&mutation)
                    .unwrap_or_else(|error| std::panic::panic_any(error));
                self.ScheduleVisualUpdate();
            }
            interaction::output::InteractionOutput::StateMutation(mutation) => {
                self.SetUserInteractionState(&runtime, mutation);
            }
            interaction::output::InteractionOutput::Effect(effect) => {
                let Some(pending) = runtime
                    .frame_interaction
                    .get()
                    .map(|owner| owner.pending_submissions.clone())
                else {
                    return;
                };
                self.ApplyFrameInteractionEffect(&runtime, &pending, effect);
            }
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
            runtime.layout_revision.set(None);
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
            references.Insert(super::ResourceReferenceDirty(super::ResourceReferenceDirty::IMAGES));
        }
        if invalidation.style {
            if let Some(lifecycle) = &lifecycle {
                lifecycle.ScheduleVisualUpdate();
            }
            runtime.styles_resolved.set(false);
        }
        if invalidation.style || !references.IsEmpty() {
            runtime.MarkResourceReferencesDirty(references);
        }
        // The local root's PaintController paints every local frame.
        if invalidation.paint_resources {
            page.paint_resources_dirty.set(true);
        }
        if invalidation.animation_frame {
            page.animation_begin_frame_requested.set(true);
        }
        if invalidation.invalidates_retained_paint() {
            page.scroll_only.set(false);
        } else if invalidation.scroll_offset && !page.dirty.get() {
            // Keep the proof across coalesced offset writes, but never admit
            // a scroll that follows another pending mutation.
            page.scroll_only.set(true);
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
        if let Some(page) = self.Page() {
            page.ValidationMessageFrameDetached(self.state.Identity());
            page.native_event_handler_host
                .layout_shift_trackers
                .borrow_mut()
                .remove(&self.state.Identity());
            page.native_event_handler_host
                .accessibility_caches
                .borrow_mut()
                .remove(&self.state.Identity());
        }
        self.state
            .Lifecycle()
            .AdvanceTo(FrameLifecycleState::Detaching);
        self.DetachFocus();
        self.StopNavigation();
        for child in domain.Children(self.state.Identity()) {
            child.DetachForRemove();
        }
        let runtime = self.runtime.borrow().clone();
        if let Some(runtime) = runtime {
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
