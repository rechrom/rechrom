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
pub(crate) struct LocalFrameDomain {
    pub(super) page: LocalFramePageOwner,
    pub root: u64,
    pub(super) focus_identity: Rc<()>,
    pub(super) form_state_tasks:
        RefCell<std::collections::VecDeque<(Weak<LocalFrameRuntime>, Box<dyn FnOnce()>)>>,
    pub(super) focus_frames: RefCell<HashMap<u64, Rc<super::local_frame_focus::NativeFocusFrame>>>,
    pub(super) navigation_lifecycle: Rc<
        interaction::embedder::navigation::FrameNavigationLifecycle,
    >,
    pub(super) frames: RefCell<HashMap<u64, Rc<LocalFrame>>>,
    /// The main frame: the root of the frame tree, a LocalFrame like its
    /// children (Page::MainFrame). It is not in `frames`.
    pub(super) main_frame: Rc<LocalFrame>,
    pub(super) session_entry_id: Cell<Option<i64>>,
    pub(super) session_history_state: Cell<navigation_history::SessionHistoryState>,
    pub(super) root_navigation: RefCell<Weak<super::navigation_api::NavigationWindowEnvironment>>,
    pub(super) dirty: Cell<bool>,
    pub(super) script_factory:
        std::cell::OnceCell<Rc<super::local_frame_navigation::LocalFrameScriptFactory>>,
    pub(super) intersection_tasks:
        RefCell<std::collections::VecDeque<(Weak<DocumentEngine>, Box<dyn FnOnce()>)>>,
    pub(super) intersection_error: RefCell<Option<FrameOwnerLoadError>>,
    pub(super) intersection_deadline: Cell<Option<std::time::Instant>>,
    pub(super) effective_connection_type:
        Cell<weborigin::network_connection_type::WebEffectiveConnectionType>,
    pub(super) loading_wake: RefCell<Option<loader::network::URLWakeCallback>>,
}
/// The Frame tree survives a root Document swap. Its current assembly root
/// changes atomically when DocumentLoader publishes the replacement owner.
#[derive(Clone)]
pub(super) struct LocalFramePageOwner(Rc<RefCell<Weak<PageState>>>);
impl LocalFramePageOwner {
    pub(super) fn upgrade(&self) -> Option<Rc<PageState>> {
        self.0.borrow().upgrade()
    }
    pub(super) fn Downgrade(&self) -> Weak<PageState> {
        self.0.borrow().clone()
    }
    pub(super) fn Rebind(&self, page: Weak<PageState>) {
        *self.0.borrow_mut() = page;
    }
}
pub(super) struct LocalFrame {
    pub(super) state: ContentFrameState,
    pub(super) domain: Weak<LocalFrameDomain>,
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
    pub(super) runtime: RefCell<Option<Rc<LocalFrameRuntime>>>,
    pub(super) pending_policy: RefCell<Option<FrameOwnerPolicy>>,
    pub(super) loading_client:
        std::cell::OnceCell<Rc<dyn dom::frame_owner_loading::FrameOwnerLoadingClient>>,
    pub(super) navigation: RefCell<super::local_frame_navigation::LocalFrameNavigation>,
    pub(super) anchor_navigation: std::cell::OnceCell<
        Rc<super::navigation_api::anchor_navigation::NativeAnchorNavigationHost>,
    >,
    view: std::cell::OnceCell<Rc<LocalFrameView>>,
    pub(super) window_performance_timing:
        RefCell<Rc<webapi::realm_global::WindowPerformanceTiming>>,
}
/// LocalFrame's actual Document, FrameLoader and LocalFrameView owners. The
/// local root alone owns PaintController/Compositor; children own native Layout.
pub(super) struct LocalFrameRuntime {
    /// The frame's Document and per-document engines.
    pub doc: Rc<FrameDocument>,
    pub(super) window_credentialless: bool,
    pub loader: Option<RefCell<loader::document_loader::DocumentLoader>>,
    pub(super) navigation_state: std::cell::OnceCell<Rc<loader::document_loader::DocumentLoaderNavigationState>>,
    pub constraints: Rc<RefCell<ConstraintSpace>>,
    hit_test: interaction::embedder::hit_test::LayoutViewHitTestState,
    pub(super) interaction_scroll: RefCell<Option<super::local_frame_scroll::ChildInteractionScroll>>,
    pub(super) compositor_scroll_pending: Cell<bool>,
    pub(super) frame_interaction:
        std::cell::OnceCell<super::local_frame_focus::FrameInteraction>,
    pub pending_text_overflow_layout_invalidations: RefCell<Vec<u64>>,
    pub(super) positions: std::cell::OnceCell<Rc<ChildResidentEditingPositions>>,
}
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
    pub runtime: Rc<LocalFrameRuntime>,
    lifecycle: PagePaintLifecycle,
    parent_index: Option<usize>,
    is_cross_origin: bool,
    blocking_wheel_targets: Arc<[u64]>,
}
pub(super) struct LocalFrameQueries<'a> {
    pub domain: &'a LocalFrameDomain,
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
    fn Validate(&self) -> Result<Rc<LocalFrameRuntime>, NativeHitTestRequiredPort> {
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
        let doc = runtime.doc.document.borrow();
        let state = doc.GetDocument().Lifecycle().GetState();
        let facts = LocalChildFrameFacts {
            should_throttle_rendering: runtime.doc.view.should_throttle.get(),
            has_document: true,
            is_prepaint_clean: state >= dom::document_lifecycle::LifecycleState::PrePaintClean
                && state < dom::document_lifecycle::LifecycleState::Stopping,
            has_layout_view: runtime.doc.layout.borrow().Pointer().HasLayoutView(),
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
        let _document_lease = super::LeaseLayoutDocument(&runtime.doc.document);
        let layout = runtime.doc.layout.borrow();
        let result = layout.GetLayoutResult().ok_or_else(|| self.Required())?;
        let cursor = result.PaintCursor();
        let view = layout
            .Pointer()
            .ResidentLayoutView()
            .ok_or_else(|| self.Required())?;
        let output = layout.Query().Output().ok_or_else(|| self.Required())?;
        let nodes = interaction::embedder::hit_test::ResidentDOMNodes::new(
            runtime.doc.document.Handle(),
            self.queries,
            runtime
                .positions
                .get()
                .expect("child Frame editing query owner")
                .clone(),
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
    runtime: &'a LocalFrameRuntime,
}
pub(super) struct ChildResidentEditingPositions {
    frame: Weak<LocalFrame>,
    runtime: Weak<LocalFrameRuntime>,
}
impl ChildResidentEditingPositions {
    fn Owners(&self) -> (Rc<LocalFrame>, Rc<LocalFrameRuntime>, Rc<LocalFrameDomain>) {
        let frame = self.frame.upgrade().expect("live child Frame query");
        let runtime = self.runtime.upgrade().expect("live child Document query");
        let domain = frame.domain.upgrade().expect("live child local root");
        (frame, runtime, domain)
    }
    fn Settings(
        domain: &LocalFrameDomain,
    ) -> interaction::embedder::hit_test::InteractionTextSettings {
        domain
            .page
            .upgrade()
            .expect("live child local root")
            .interaction_text_settings
            .borrow()
            .clone()
            .expect("embedding interaction text settings")
    }
}
impl interaction::embedder::editing::ResidentEditingPositionQueries
    for ChildResidentEditingPositions
{
    fn VisibleContentRectExcludingScrollbars(&self) -> gfx::RectF {
        let (_, runtime, _) = self.Owners();
        let _document_lease = super::LeaseLayoutDocument(&runtime.doc.document);
        let result = runtime
            .doc.layout
            .borrow()
            .Query().Output()
            .expect("prepared child LayoutView")
            .CursorVisibleContentRectExcludingScrollbars()
            .expect("child LocalFrameView viewport");
        result
    }
    fn UpdateCursorStyleAndLayout(&self) {
        let (_, runtime, _) = self.Owners();
        assert!(
            runtime.doc.layout.borrow().Query().Output().is_some()
                && runtime
                    .doc.document
                    .borrow()
                    .GetDocument()
                    .Lifecycle()
                    .GetState()
                    >= dom::document_lifecycle::LifecycleState::PrePaintClean,
            "child cursor requires its current prepared lifecycle"
        );
    }
    fn PositionForPoint(
        &self,
        object: &foundation::Persistent<layout::object::LayoutObject>,
        point: &foundation::PhysicalOffset,
    ) -> Option<interaction::embedder::hit_test::HitTestPositionData> {
        let (_, runtime, domain) = self.Owners();
        let settings = Self::Settings(&domain);
        let document = runtime.doc.document.borrow();
        let _document_lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
        let layout = runtime.doc.layout.borrow();
        interaction::embedder::editing::QueryPositionForPoint(
            document.GetDocument(),
            layout.Query().Output()?,
            unsafe { object.Get().as_ref() }?,
            point,
            layout::values::EditingPositionOptions {
                move_caret_to_horizontal_boundary_when_past_top_or_bottom: settings
                    .editing_behavior
                    .ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(),
                ..Default::default()
            },
            &settings.ui_locale,
        )
    }
    fn CaretPosition(
        &self,
        node: u64,
        query: interaction::embedder::hit_test::CaretPositionQuery,
    ) -> Option<interaction::embedder::hit_test::HitTestPositionData> {
        let (_, runtime, domain) = self.Owners();
        let settings = Self::Settings(&domain);
        let document = runtime.doc.document.borrow();
        let _document_lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
        let layout = runtime.doc.layout.borrow();
        interaction::embedder::editing::QueryCaretPosition(
            document.GetDocument(),
            layout.Query().Output()?,
            node,
            query,
            &settings.ui_locale,
        )
    }
    fn SelectionContains(&self, point: &foundation::PhysicalOffset) -> bool {
        let (frame, runtime, domain) = self.Owners();
        let settings = Self::Settings(&domain);
        let document = runtime.doc.document.borrow();
        let _document_lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
        let layout = runtime.doc.layout.borrow();
        let Some(output) = layout.Query().Output() else {
            return false;
        };
        interaction::embedder::editing::QuerySelectionContains(
            document.GetDocument(),
            output,
            &runtime.doc.editing.selections,
            &settings.ui_locale,
            point,
            || {
                use interaction::embedder::hit_test::{
                    RequestType, HitTestPositionAnchor as A, HitTestTextAffinity as F,
                };
                let page = domain.page.upgrade().expect("child local root");
                let paint = page.paint_engine.borrow();
                let queries = LocalFrameQueries {
                    domain: &domain,
                    paint: &paint,
                };
                let query = CurrentLocalFrameQuery {
                    queries: &queries,
                    frame: frame.clone(),
                    generation: frame.generation.get(),
                };
                let location = HitTestLocation::FromPhysicalOffset(*point);
                let request = HitTestResultRequest::<()>::new(
                    RequestType::kReadOnly as u32 | RequestType::kActive as u32,
                    None,
                );
                let result = query
                    .HitTestNoLifecycleUpdate(&location, &request)
                    .expect("prepared child FrameSelection active hit query");
                let p = result
                    .Result()
                    .GetPositionForInnerNodeOrImageMapImage()?
                    .Value();
                if p.document != document.GetDocument().RootHandle().Identity() {
                    return None;
                }
                Some(layout::values::EditingPositionWithAffinity {
                    position: layout::values::EditingPosition::WithAnchor(
                        p.node_id?,
                        p.offset,
                        match p.anchor {
                            A::OffsetInAnchor => {
                                layout::values::EditingPositionAnchorType::OffsetInAnchor
                            }
                            A::BeforeAnchor => {
                                layout::values::EditingPositionAnchorType::BeforeAnchor
                            }
                            A::AfterAnchor => {
                                layout::values::EditingPositionAnchorType::AfterAnchor
                            }
                            A::AfterChildren => {
                                layout::values::EditingPositionAnchorType::AfterChildren
                            }
                        },
                    ),
                    affinity: match p.affinity {
                        F::Downstream => layout::values::EditingTextAffinity::Downstream,
                        F::Upstream => layout::values::EditingTextAffinity::Upstream,
                    },
                })
            },
        )
    }
    fn VisibleSelectionInDomTreeIsNone(&self) -> bool {
        let (_, runtime, _) = self.Owners();
        let selections = &runtime.doc.editing.selections;
        selections.DOMSelection().is_none()
            && selections.Document().is_none()
            && selections.ActiveControl().is_none()
    }
    fn UpdateSelectionStyleTree(&self, _node: u64) {
        let (_, runtime, _) = self.Owners();
        let document = runtime.doc.document.borrow();
        assert!(
            document.GetDocument().Lifecycle().GetState()
                >= dom::document_lifecycle::LifecycleState::PrePaintClean,
            "child cursor admitted only after its own lifecycle preparation"
        );
    }
    fn ContentLocalToRootAncestorPoint(
        &self,
        point: gfx::PointF,
    ) -> gfx::PointF {
        let (frame, runtime, domain) = self.Owners();
        let _document_lease = super::LeaseLayoutDocument(&runtime.doc.document);
        let point = runtime
            .doc.layout
            .borrow()
            .Query().Output()
            .expect("prepared child LayoutView")
            .CursorContentLocalToRootAncestorPoint(point);
        domain.MapChildPoint(&frame, point)
    }
    fn MapContentRectToRootAncestorSpace(
        &self,
        rect: gfx::RectF,
    ) -> gfx::RectF {
        let (frame, runtime, domain) = self.Owners();
        let _document_lease = super::LeaseLayoutDocument(&runtime.doc.document);
        let rect = runtime
            .doc.layout
            .borrow()
            .Query().Output()
            .expect("prepared child LayoutView")
            .CursorMapContentRectToRootAncestorSpace(rect);
        domain.MapChildRect(&frame, rect)
    }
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
        let doc = self.runtime.doc.document.borrow();
        let state = doc.GetDocument().Lifecycle().GetState();
        state >= dom::document_lifecycle::LifecycleState::PrePaintClean
            && state < dom::document_lifecycle::LifecycleState::Stopping
    }
    fn PreparedRevision(&self) -> u64 {
        self.runtime.doc.view.revision.get()
    }
    fn DomTreeVersion(&self) -> u64 {
        self.runtime
            .doc.document
            .borrow()
            .GetDocument()
            .DomTreeVersion()
    }
    fn FrameSize(&self) -> Option<gfx::Size> {
        Some(self.runtime.doc.view.size.get())
    }
    fn DocumentToFrameOffset(&self) -> foundation::PhysicalOffset {
        let layout = self.runtime.doc.layout.borrow();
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
impl LocalFrameDomain {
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
    pub(super) fn MapChildPoint(
        &self,
        frame: &LocalFrame,
        point: gfx::PointF,
    ) -> gfx::PointF {
        let point = self.WithParentLayout(frame, |layout| {
            layout
                .Query().Output()
                .expect("prepared parent LayoutView")
                .Node(frame.state.Owner().unwrap().Id())
                .expect("native embedded owner")
                .EmbeddedContentPointToDocument(point)
        });
        if frame.parent == self.root {
            point
        } else {
            self.MapChildPoint(&self.Frame(frame.parent).unwrap(), point)
        }
    }
    pub(super) fn MapChildRect(
        &self,
        frame: &LocalFrame,
        rect: gfx::RectF,
    ) -> gfx::RectF {
        let rect = self.WithParentLayout(frame, |layout| {
            layout
                .Query().Output()
                .expect("prepared parent LayoutView")
                .Node(frame.state.Owner().unwrap().Id())
                .expect("native embedded owner")
                .EmbeddedContentRectToDocument(rect)
        });
        if frame.parent == self.root {
            rect
        } else {
            self.MapChildRect(&self.Frame(frame.parent).unwrap(), rect)
        }
    }
    /// LocalFrameView updates the original child documents after the parent
    /// layout has supplied their viewport geometry (local_frame_view.cc:4220-
    /// 4254). Only source owners/receipts travel to the local-root Paint pass.
    pub fn PreparePaint(
        &self,
        root: &layout::LayoutEngine,
    ) -> io::Result<Vec<LocalFramePaint>> {
        let page = self
            .page
            .upgrade()
            .ok_or_else(|| io::Error::other("local root detached"))?;
        let mut prepared = Vec::new();
        self.PrepareChildren(self.root, root, None, &page, &mut prepared)?;
        Ok(prepared)
    }
    fn PrepareChildren(
        &self,
        parent: u64,
        parent_layout: &layout::LayoutEngine,
        parent_index: Option<usize>,
        page: &PageState,
        prepared: &mut Vec<LocalFramePaint>,
    ) -> io::Result<()> {
        for frame in self.Children(parent) {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            runtime.doc.view.lifecycle_updates_throttled.set(
                !runtime.doc.view.DidFirstLayout()
                    && !runtime
                        .doc.document
                        .borrow()
                        .GetDocument()
                        .HaveRenderBlockingResourcesLoaded(),
            );
            if !runtime.doc.view.LifecycleUpdatesActive() {
                continue;
            }
            let Some(owner) = frame.state.Owner() else {
                continue;
            };
            // The parent LayoutView's owner reads below run on the parent
            // document's sequence (LayoutObject::GetNode).
            let parent_document_owner = self.Document(parent);
            let parent_document_lease = parent_document_owner
                .as_deref()
                .and_then(super::LeaseLayoutDocument);
            let Some(size) = parent_layout
                .Query().Output()
                .and_then(|output| output.Node(owner.Id()))
                .and_then(|node| node.EmbeddedChildFrameSize())
            else {
                continue;
            };
            if runtime.doc.view.should_throttle.get() {
                continue;
            }
            // FrameView owns the movement history. Use the same resident
            // IntersectionGeometry path as FrameView::UpdateViewportIntersection,
            // rather than substituting an embedded element's bounding box.
            let parent_document = self
                .Document(parent)
                .ok_or_else(|| io::Error::other("child parent Document detached"))?;
            let standardized_zoom = parent_document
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
                .doc.view
                .UpdateRectInParent(rect, page.InteractionEventClock().Now().ToInternalValue());
            if let Some(interaction) = self.FocusInteraction(frame.state.Identity()) {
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
            runtime.UpdateFocusLayout(size, page)?;
            // The child LayoutView's root fragment stays resident; Paint
            // borrows it (PaintInputs). The blocking wheel registry marked
            // its LayoutObjects through LayoutMutation::EventRegistry, which
            // PrePaint reads at each visit.
            if runtime.doc.layout.borrow().GetLayoutResult().is_none() {
                return Err(io::Error::other("child LayoutView result required"));
            }
            let parent_document = self
                .Document(parent)
                .ok_or_else(|| io::Error::other("child parent document detached"))?;
            let is_cross_origin = !parent_document
                .borrow()
                .GetDocument()
                .SecurityContext()
                .Origin()
                .CanAccess(
                    runtime
                        .doc.document
                        .borrow()
                        .GetDocument()
                        .SecurityContext()
                        .Origin()
                        .as_ref(),
                );
            let index = prepared.len();
            let lifecycle = runtime.doc.document.borrow().GetDocument().Lifecycle().clone();
            prepared.push(LocalFramePaint {
                frame: frame.clone(),
                runtime: runtime.clone(),
                lifecycle: PagePaintLifecycle(lifecycle),
                parent_index,
                is_cross_origin,
                blocking_wheel_targets: super::local_frame_scroll::InteractionScrollOwner::Child {
                    frame: Rc::downgrade(&frame),
                    runtime: Rc::downgrade(&runtime),
                }
                .BlockingWheelTargets(),
            });
            self.PrepareChildren(
                frame.state.Identity(),
                &runtime.doc.layout.borrow(),
                Some(index),
                page,
                prepared,
            )?;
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
            .map(|child| child.runtime.doc.document.borrow())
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
    /// child LayoutView itself: the child documents' post-paint steps.
    pub fn CommitPaint(&self, prepared: Vec<LocalFramePaint>) {
        for child in prepared {
            child.runtime.doc.document.borrow_mut().DidCommitPaint();
            if let Some(performance) = child
                .frame
                .window_performance_timing
                .borrow()
                .ExistingEventTimingSource()
            {
                performance.OnPaintFinished();
            }
            child.runtime.doc.blocking_wheel_registry_dirty.set(false);
        }
        self.dirty.set(false);
    }

    pub fn new(page: Weak<PageState>, main_frame_view: Rc<LocalFrameView>) -> Rc<Self> {
        let root = NewFrameToken();
        Rc::new_cyclic(|domain| Self {
            main_frame: LocalFrame::MainFrame(root, domain.clone(), main_frame_view),
            page: LocalFramePageOwner(Rc::new(RefCell::new(page))),
            root,
            focus_identity: Rc::new(()),
            focus_frames: Default::default(),
            form_state_tasks: Default::default(),
            navigation_lifecycle: Default::default(),
            frames: Default::default(),
            session_entry_id: Cell::new(None),
            session_history_state: Default::default(),
            root_navigation: Default::default(),
            dirty: Cell::new(false),
            script_factory: Default::default(),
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
        self.page
            .upgrade()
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
            Effect::Navigate { .. }
            | Effect::StartNavigation { .. }
            | Effect::SrcDocChanged { .. } => self.RouteNavigationEffect(effect),
            _ => Err(FrameOwnerLoadError::HostEffect),
        }
    }
    /// The Document and per-document engines of frame `token`, the main
    /// frame included.
    pub(crate) fn FrameDocument(&self, token: u64) -> Option<Rc<FrameDocument>> {
        if token == self.root {
            return Some(self.page.upgrade()?.main.clone());
        }
        Some(self.Frame(token)?.runtime.borrow().as_ref()?.doc.clone())
    }
    pub fn Document(&self, token: u64) -> Option<Rc<DocumentEngine>> {
        Some(self.FrameDocument(token)?.document.clone())
    }
    pub fn Resources(&self, token: u64) -> Option<Rc<DocumentResourceFetcher>> {
        self.FrameDocument(token)?.Resources()
    }
    pub fn LoadType(&self, token: u64) -> Option<navigation_history::FrameLoadType> {
        if token == self.root {
            return self
                .page
                .upgrade()?
                .document_loader_owners
                .borrow()
                .as_ref()?
                .navigation
                .LoadType();
        }
        let frame = self.Frame(token)?;
        if let Some(load_type) = frame.navigation.borrow().LoadType() {
            return Some(load_type);
        }
        let load_type = frame
            .runtime
            .borrow()
            .as_ref()?
            .loader
            .as_ref()?
            .borrow()
            .NavigationState()
            .LoadType();
        load_type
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
            .page
            .upgrade()
            .ok_or(FrameOwnerLoadError::MissingClient)?;
        let parent_document = self
            .Document(parent)
            .ok_or(FrameOwnerLoadError::ParentFrameFacts)?;
        let resources = self
            .Resources(parent)
            .ok_or(FrameOwnerLoadError::CreateLocalFrame)?;
        let policy = {
            let dom = parent_document.borrow();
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
        let frame = Rc::new(LocalFrame {
            state: ContentFrameState::new(NewFrameToken(), Some(owner)),
            domain: Rc::downgrade(self),
            parent,
            navigation_lifecycle: Default::default(),
            owner_document: Rc::downgrade(&parent_document),
            previous: Cell::new(None),
            next: Cell::new(None),
            first_child: Cell::new(None),
            last_child: Cell::new(None),
            name: RefCell::new(Rc::from(name)),
            unique_name: RefCell::new(self.GenerateUniqueName(parent, name, is_created_by_script)),
            generation: Cell::new(1),
            runtime: Default::default(),
            pending_policy: RefCell::new(Some(policy.clone())),
            loading_client: Default::default(),
            navigation: Default::default(),
            anchor_navigation: Default::default(),
            view: Default::default(),
            window_performance_timing: RefCell::new(Rc::new(
                webapi::realm_global::WindowPerformanceTiming::new(),
            )),
        });
        parent_document
            .borrow_mut()
            .GetDocumentMut()
            .InitializeFrame(frame.clone())
            .map_err(|_| FrameOwnerLoadError::UnexpectedCreatedFrame)?;
        self.frames
            .borrow_mut()
            .insert(frame.state.Identity(), frame.clone());
        self.AppendChild(&frame);
        self.MatchChildHistory(&frame);
        if let Err(error) = frame.Init(&page, &parent_document, &resources, &policy) {
            frame.DetachForRemove();
            return Err(error);
        }
        page.ScheduleVisualUpdate();
        self.dirty.set(true);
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
        if let Some(page) = self.page.upgrade() {
            page.interaction_engine.DetachFrame(&frame.state.Identity());
        }
    }
}
impl LocalFrameDomain {
    /// The Page's FocusController, owned by the interaction engine's FocusUnit.
    pub(super) fn FocusControllerOwner(
        &self,
    ) -> Option<Rc<interaction::embedder::focus::FocusController>> {
        self.page.upgrade()?.interaction_engine.Focus().Controller()
    }
    fn ChildFrameRuntimes(&self) -> Vec<Rc<LocalFrameRuntime>> {
        self.frames
            .borrow()
            .values()
            .filter_map(|frame| frame.runtime.borrow().clone())
            .collect()
    }
    /// The child half of LocalFrame::
    /// MediaQueryAffectingValueChangedForLocalSubtree (core/frame/
    /// local_frame.cc:1824-1833): a Page-wide media fact reaches every local child
    /// frame's Document StyleEngine.
    pub(super) fn ChildFramesMediaQueryAffectingValueChanged(&self, page: &PageState) {
        for runtime in self.ChildFrameRuntimes() {
            runtime.MediaQueryAffectingValueChanged(page);
        }
    }
    /// The domain was rebound to a replacement PageState: every child
    /// Document's StyleEngine binds that Page's CSSFontSelector and its
    /// current media/theme facts (AttachStyleEnvironment).
    pub(super) fn ChildFramesAttachStyleEnvironment(&self, page: &PageState) {
        for runtime in self.ChildFrameRuntimes() {
            runtime.AttachStyleEnvironment(page);
        }
    }
}
impl LocalFrame {
    fn Init(
        &self,
        page: &Rc<PageState>,
        parent: &DocumentEngine,
        parent_resources: &DocumentResourceFetcher,
        policy: &FrameOwnerPolicy,
    ) -> Result<(), FrameOwnerLoadError> {
        let document = Rc::new(DocumentEngine::new());
        document
            .borrow_mut()
            .GetDocumentMut()
            .InitializeInitialLocalFrameDocument(parent.borrow().GetDocument(), policy);
        let mut constraints = page.constraints.borrow().clone();
        // LocalFrameView's child constructor is unsized until its owning
        // LayoutEmbeddedContent supplies the physical content-box dimensions.
        constraints.available_size = layout::values::Size {
            width: 0.0,
            height: 0.0,
        };
        constraints.viewport = None;
        let constraints = Rc::new(RefCell::new(constraints));
        let (resources, resource_engine) = parent_resources.ForChildDocument(
            document.Handle(),
            constraints.clone(),
            document.borrow().GetDocument().BaseURL().AsStr().into(),
        );
        let mut loader = loader::document_loader::DocumentLoader::ForInitialLocalFrame(resource_engine);
        loader.BindRequiredDocumentPolicy(policy.required_document.clone());
        loader
            .InitializeLocalFrameDocument(document.borrow_mut().GetDocumentMut())
            .map_err(|_| FrameOwnerLoadError::InitialLocalFrameDocument)?;
        self.InstallDocument(document, Some(loader), resources, constraints)
    }
    pub(super) fn InstallDocument(
        &self,
        document: Rc<DocumentEngine>,
        loader: Option<loader::document_loader::DocumentLoader>,
        resources: Rc<DocumentResourceFetcher>,
        constraints: Rc<RefCell<ConstraintSpace>>,
    ) -> Result<(), FrameOwnerLoadError> {
        let runtime = self.PrepareDocument(document, loader, resources, constraints)?;
        self.InstallPreparedDocument(runtime);
        Ok(())
    }
    pub(super) fn PrepareDocument(
        &self,
        document: Rc<DocumentEngine>,
        loader: Option<loader::document_loader::DocumentLoader>,
        resources: Rc<DocumentResourceFetcher>,
        constraints: Rc<RefCell<ConstraintSpace>>,
    ) -> Result<Rc<LocalFrameRuntime>, FrameOwnerLoadError> {
        let mut style = style::StyleEngine::new(&document.borrow());
        // StyleEngine::StyleEngine: the child Document's StyleEngine binds the
        // Page's CSSFontSelector and reads this frame's MediaValues and
        // LayoutTheme (AttachStyleEnvironment). Later changes arrive at their
        // writers (LocalFrameRuntime::UpdateFocusLayout's frame size, the
        // Page's color-scheme / forced-colors setters).
        if let Some(page) = self.domain.upgrade().and_then(|domain| domain.page.upgrade()) {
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
                &page.style_font_metrics,
            );
        }
        let client = self.loading_client.get_or_init(|| {
            let client: Rc<dyn dom::frame_owner_loading::FrameOwnerLoadingClient> =
                Rc::new(super::frame_owner_loading::PageFrameOwnerLoadingClient {
                    domain: self.domain.clone(),
                    parent: self.state.Identity(),
                });
            client
        });
        dom::frame_owner_loading::BindFrameOwnerLoadingClient(&document.Handle(), client);
        let navigation_state = std::cell::OnceCell::new();
        if let Some(loader) = &loader {
            let _ = navigation_state.set(loader.NavigationState());
        }
        let runtime = Rc::new(LocalFrameRuntime {
            doc: Rc::new(FrameDocument::new(
                document,
                style,
                layout::LayoutEngine::new(&crate::CreateLayoutRegistry()),
                self.view.get_or_init(|| Rc::new(LocalFrameView::new())).clone(),
            )),
            window_credentialless: super::local_frame_window::FrameCredentialless(self),
            loader: loader.map(RefCell::new),
            navigation_state,
            constraints,
            hit_test: Default::default(),
            interaction_scroll: Default::default(),
            compositor_scroll_pending: Default::default(),
            frame_interaction: Default::default(),
            pending_text_overflow_layout_invalidations: Default::default(),
            positions: Default::default(),
        });
        let domain = self
            .domain
            .upgrade()
            .ok_or(FrameOwnerLoadError::MissingClient)?;
        let frame = domain
            .Frame(self.state.Identity())
            .ok_or(FrameOwnerLoadError::UnexpectedCreatedFrame)?;
        *runtime.doc.resources.borrow_mut() = Some(resources);
        runtime.InstallProgrammaticScroll(&frame);
        assert!(runtime
            .positions
            .set(Rc::new(ChildResidentEditingPositions {
                frame: Rc::downgrade(&frame),
                runtime: Rc::downgrade(&runtime)
            }))
            .is_ok());
        runtime.InstallFrameInteraction(&frame);
        Ok(runtime)
    }
    pub(super) fn InstallPreparedDocument(&self, runtime: Rc<LocalFrameRuntime>) {
        // DocumentLoader::ShouldReuseDefaultView is independent of whether
        // ScriptController has materialized a realm for this Window.
        let reuse_window = self.runtime.borrow().as_ref().is_none_or(|old| {
            let old_document = old.doc.document.borrow();
            let next_document = runtime.doc.document.borrow();
            let old_document = old_document.GetDocument();
            let next_document = next_document.GetDocument();
            old_document.IsInitialEmptyDocument()
                && old.window_credentialless == runtime.window_credentialless
                && old_document
                    .SecurityContext()
                    .Origin()
                    .CanAccess(next_document.SecurityContext().Origin().as_ref())
                && old_document
                    .ExecutionContextIsolation()
                    .CrossOriginIsolatedCapability()
                    == next_document
                        .ExecutionContextIsolation()
                        .CrossOriginIsolatedCapability()
        });
        if !reuse_window {
            *self.window_performance_timing.borrow_mut() =
                Rc::new(webapi::realm_global::WindowPerformanceTiming::new());
        }
        if let Some(page) = self
            .domain
            .upgrade()
            .and_then(|domain| domain.page.upgrade())
        {
            let timing = self.window_performance_timing.borrow().clone();
            page.BindWindowEventTiming(self.state.Identity(), &runtime.doc.document, &timing);
            // The Document attaches to this frame now; a Page media fact that
            // changed after PrepareDocument (a navigation's response may
            // arrive much later) reaches its StyleEngine here. From now on
            // the frame is reachable through `runtime` and its writers notify
            // it directly. StyleEngine ignores unchanged values.
            runtime.AttachStyleEnvironment(&page);
            runtime
                .frame_interaction
                .get()
                .expect("Document input owner")
                .engine
                .Bind(interaction::mutation::InteractionBinding::WindowPerformance(
                    timing.EventTimingSource(),
                ));
        }
        if let Some(page) = self
            .domain
            .upgrade()
            .and_then(|domain| domain.page.upgrade())
        {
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
            if let Some(domain) = self.domain.upgrade() {
                for child in domain.Children(self.state.Identity()) {
                    child.DetachForRemove();
                }
            }
            if let Some(loader) = old.loader.as_ref() {
                loader.borrow_mut().StopLoading();
            }
            crate::page::lifecycle::layout_step::DetachDocumentLayoutTreeWithEngine(
                &mut old.doc.layout.borrow_mut(),
                &old.doc.document.borrow(),
            );
            old.doc.document
                .borrow()
                .GetDocument()
                .SetLifecycleActive(false);
            self.generation.set(self.generation.get().wrapping_add(1));
        }
        runtime
            .doc.view
            .revision
            .set(runtime.doc.view.revision.get().wrapping_add(1));
        runtime.doc.view.first_layout.set(true);
        runtime.doc.view.lifecycle_updates_throttled.set(false);
        runtime.doc.view.needs_occlusion_tracking.set(false);
        runtime.doc.view.rect_in_parent.set(Default::default());
        runtime.doc.view.rect_in_parent_for_iov2.set(Default::default());
        runtime.doc.view.rect_in_parent_stable_since.set(0);
        runtime.doc.view.rect_in_parent_stable_since_for_iov2.set(0);
        *self.runtime.borrow_mut() = Some(runtime);
        if let Some(domain) = self.domain.upgrade() {
            domain.BindChildEventHandler(self.state.Identity());
            domain.dirty.set(true);
            if let Some(page) = domain.page.upgrade() {
                page.ScheduleVisualUpdate();
            }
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
        if let Some(page) = domain.page.upgrade() {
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
            if let Some(loader) = runtime.loader.as_ref() {
                loader.borrow_mut().StopLoading();
            }
            crate::page::lifecycle::layout_step::DetachDocumentLayoutTreeWithEngine(
                &mut runtime.doc.layout.borrow_mut(),
                &runtime.doc.document.borrow(),
            );
            runtime
                .doc.document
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

impl LocalFrame {
    pub(super) fn CaretSelectionForContentsPoint(
        &self,
        runtime: &Rc<LocalFrameRuntime>,
        point: (i32, i32),
    ) -> Option<layout::values::DOMSelection> {
        use interaction::embedder::hit_test::RequestType;
        let domain = self.domain.upgrade()?;
        let frame = domain.Frame(self.state.Identity())?;
        let page = domain.page.upgrade()?;
        let settings = page.interaction_text_settings.borrow().clone()?;
        let paint = page.paint_engine.borrow();
        let queries = LocalFrameQueries {
            domain: &domain,
            paint: &paint,
        };
        let query = CurrentLocalFrameQuery {
            queries: &queries,
            frame,
            generation: self.generation.get(),
        };
        let location = HitTestLocation::FromPhysicalOffset(foundation::PhysicalOffset::new(
            foundation::LayoutUnit::FromDoubleRound(f64::from(point.0)),
            foundation::LayoutUnit::FromDoubleRound(f64::from(point.1)),
        ));
        let request = HitTestResultRequest::<()>::new(
            RequestType::kMove as u32
                | RequestType::kReadOnly as u32
                | RequestType::kActive as u32
                | RequestType::kIgnoreClipping as u32,
            None,
        );
        let hit = query.HitTestNoLifecycleUpdate(&location, &request).ok()?;
        let target = hit.Result().InnerNode()?.Id();
        let position = hit.Result().GetPosition().map(|position| position.Value());
        let layout = runtime.doc.layout.borrow();
        let owner = runtime.doc.document.borrow();
        let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        let selection = interaction::embedder::editing::CurrentDOMSelectionForFocus(
            owner.GetDocument(),
            &runtime.doc.editing.selections,
        )?;
        interaction::embedder::editing::CaretSelectionForContentsHit(
            owner.GetDocument(),
            layout.Query().Output()?,
            selection,
            target,
            position,
            *hit.Result().LocalPoint(),
            layout::values::EditingPositionOptions {
                move_caret_to_horizontal_boundary_when_past_top_or_bottom: settings
                    .editing_behavior
                    .ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(),
                ..Default::default()
            },
            &settings.ui_locale,
        )
    }
}

impl LocalFrame {
    /// Page::MainFrame: the root LocalFrame of the frame tree. It has no
    /// parent and no owner element; its Document and engines are the
    /// Page's main FrameDocument.
    pub(super) fn MainFrame(
        identity: u64,
        domain: Weak<LocalFrameDomain>,
        view: Rc<LocalFrameView>,
    ) -> Rc<Self> {
        let main_view = std::cell::OnceCell::new();
        let _ = main_view.set(view);
        Rc::new(Self {
            state: ContentFrameState::new(identity, None),
            domain,
            parent: 0,
            navigation_lifecycle: Default::default(),
            owner_document: Weak::new(),
            previous: Cell::new(None),
            next: Cell::new(None),
            first_child: Cell::new(None),
            last_child: Cell::new(None),
            name: RefCell::new(Rc::from(&[][..])),
            unique_name: RefCell::new(Default::default()),
            generation: Cell::new(1),
            runtime: Default::default(),
            pending_policy: RefCell::new(None),
            loading_client: Default::default(),
            navigation: Default::default(),
            anchor_navigation: Default::default(),
            view: main_view,
            window_performance_timing: RefCell::new(Rc::new(
                webapi::realm_global::WindowPerformanceTiming::new(),
            )),
        })
    }
}

impl LocalFrameDomain {
    /// The main frame's LocalFrameView.
    pub(super) fn MainFrameView(&self) -> &Rc<LocalFrameView> {
        self.main_frame.view.get().expect("main frame view")
    }
}
