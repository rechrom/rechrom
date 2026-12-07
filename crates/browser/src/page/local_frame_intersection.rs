//! Native Document/Element bindings for the original IntersectionObserver
//! owners. Geometry is calculated by LayoutNG's resident source translation;
//! delivery stays after released-borrow local-root lifecycle completion.
use super::local_frame::LocalFrameDomain;
use super::*;
use dom::{frame_owner_loading::FrameOwnerLoadError};
use intersection_observer::*;
use std::{
    cell::OnceCell,
    collections::VecDeque,
    time::{Duration, Instant},
};

struct FrameIntersectionEnvironment {
    domain: Weak<LocalFrameDomain>,
    frame: u64,
    document: Weak<DocumentEngine>,
    identity: u128,
    clock: Rc<webapi::realm_global::WindowPerformanceTiming>,
    controller: OnceCell<Weak<IntersectionObserverController>>,
    needs_occlusion_tracking: Cell<bool>,
}
impl IntersectionObserverEnvironment for FrameIntersectionEnvironment {
    fn Controller(&self) -> Rc<IntersectionObserverController> {
        self.controller
            .get()
            .and_then(Weak::upgrade)
            .expect("Document intersection controller")
    }
    fn ExecutionContextAlive(&self) -> bool {
        self.document
            .upgrade()
            .is_some_and(|d| d.borrow().GetDocument().IsActive())
    }
    fn DocumentIdentity(&self) -> u128 {
        self.identity
    }
    fn MonotonicTime(&self) -> Duration {
        self.clock.MonotonicElapsed()
    }
    fn TimeStamp(&self, time: Duration) -> f64 {
        self.clock
            .MonotonicTimeToDOMHighResTimeStamp(self.clock.MonotonicOrigin() + time)
    }
    fn PostTask(&self, task: Box<dyn FnOnce()>) {
        if let Some(domain) = self.domain.upgrade() {
            domain
                .intersection_tasks
                .borrow_mut()
                .push_back((self.document.clone(), task));
            domain.intersection_deadline.set(Some(Instant::now()));
        }
    }
    fn ScheduleDelayedIntersection(&self, delay: Duration) {
        if let Some(domain) = self.domain.upgrade() {
            let deadline = Instant::now() + delay;
            domain.intersection_deadline.set(Some(
                domain
                    .intersection_deadline
                    .get()
                    .map_or(deadline, |old| old.min(deadline)),
            ));
        }
    }
    fn SetNeedsOcclusionTracking(&self) {
        self.needs_occlusion_tracking.set(true);
        if let Some(domain) = self.domain.upgrade() {
            if self.frame == domain.root {
                domain.root_view.needs_occlusion_tracking.set(true);
            } else if let Some(frame) = domain.Frame(self.frame) {
                if let Some(runtime) = frame.runtime.borrow().as_ref() {
                    runtime.view.needs_occlusion_tracking.set(true);
                }
            }
        }
    }
}
struct FrameIntersectionTarget {
    document: Weak<DocumentEngine>,
    domain: Weak<LocalFrameDomain>,
    frame: u64,
    owner: dom::Node,
    data: Rc<ElementIntersectionObserverData>,
}
impl IntersectionObserverTarget for FrameIntersectionTarget {
    fn Data(&self) -> Rc<ElementIntersectionObserverData> {
        self.data.clone()
    }
    fn Controller(&self) -> Option<Rc<IntersectionObserverController>> {
        let document = self.document.upgrade()?;
        let dom = document.borrow();
        let doc = dom.GetDocument();
        doc.IntersectionController(doc.RootHandle())
    }
    fn DocumentIdentity(&self) -> u128 {
        let document = self.document.upgrade().expect("live observer document");
        let id = document.borrow().GetDocument().RootHandle().Identity();
        id
    }
    fn NodeId(&self) -> u64 {
        self.owner.Id()
    }
    fn IsDocumentRoot(&self) -> bool {
        self.document
            .upgrade()
            .is_some_and(|d| d.borrow().GetDocument().RootHandle() == self.owner)
    }
    fn IsConnected(&self) -> bool {
        self.document.upgrade().is_some_and(|d| {
            let owner = d.borrow();
            let doc = owner.GetDocument();
            doc.FindNodeById(self.owner.Id()).is_some_and(|index| {
                doc.NodeHandle(index) == self.owner && doc.IsConnectedToDocument(index)
            })
        })
    }
    fn HasFrame(&self) -> bool {
        self.domain
            .upgrade()
            .is_some_and(|d| self.frame == d.root || d.Frame(self.frame).is_some())
    }
    fn OcclusionState(&self) -> OcclusionState {
        OcclusionState::Unknown
    }
    fn ScheduleRequiredUpdate(&self) {
        if let Some(domain) = self.domain.upgrade() {
            domain.dirty.set(true);
            if let Some(page) = domain.page.upgrade() {
                page.dirty.set(true);
                page.scroll_only.set(false);
            }
        }
    }
    fn ComputeGeometry(
        &self,
        root: Option<&dyn IntersectionObserverTarget>,
        params: &IntersectionObserverParams,
        flags: u32,
        root_geometry: &mut Option<RootGeometry>,
        cache: &mut CachedRects,
    ) -> Result<IntersectionGeometry, RequiredIntersectionMechanism> {
        let result = self.ComputeNativeGeometry(root, params, flags, root_geometry, cache);
        match result {
            // A script observer's geometry over a mechanism this translation
            // does not provide yet (cross-frame implicit roots, precise
            // clip-path / mask clips, SVG replaced-content transforms,
            // visibility hit tests) is an uncomputed, non-intersecting
            // geometry for that observation, not a Page failure; internal
            // observers (lazy frames) keep requiring the mechanism.
            Err(required) if !params.internal => {
                browser_tracing::instant_with_text(
                    "lifecycle",
                    "IntersectionObserver.RequiredMechanism",
                    &format!("{required:?}"),
                    &[],
                );
                cache.valid = false;
                Ok(IntersectionGeometry::default())
            }
            result => result,
        }
    }
}
impl FrameIntersectionTarget {
    fn ComputeNativeGeometry(
        &self,
        root: Option<&dyn IntersectionObserverTarget>,
        params: &IntersectionObserverParams,
        mut flags: u32,
        root_geometry: &mut Option<RootGeometry>,
        cache: &mut CachedRects,
    ) -> Result<IntersectionGeometry, RequiredIntersectionMechanism> {
        let Some(domain) = self.domain.upgrade() else {
            return Ok(Default::default());
        };
        let Some(document) = self.document.upgrade() else {
            return Ok(Default::default());
        };
        let dom = document.borrow();
        let doc = dom.GetDocument();
        if !doc.IsActive() || !self.IsConnected() {
            cache.valid = false;
            return Ok(Default::default());
        }
        let root = match root {
            None => {
                if self.frame != domain.root {
                    return Err(RequiredIntersectionMechanism::CrossFrameGeometry);
                }
                flags |= geometry_flags::ROOT_IMPLICIT;
                None
            }
            Some(root) => {
                if root.DocumentIdentity() != doc.RootHandle().Identity() {
                    return Err(RequiredIntersectionMechanism::CrossFrameGeometry);
                }
                Some(if root.IsDocumentRoot() {
                    layout::result::NativeIntersectionRoot::Document
                } else {
                    layout::result::NativeIntersectionRoot::Element(root.NodeId())
                })
            }
        };
        domain
            .WithLayout(self.frame, |layout| {
                layout.Query().ComputeIntersectionGeometryForNode(
                    self.owner.Id(),
                    root,
                    doc.StandardizedBrowserZoomEnabled(),
                    OcclusionState::Unknown,
                    params,
                    flags,
                    root_geometry,
                    cache,
                )
            })
            .unwrap_or_else(|| {
                cache.valid = false;
                Ok(Default::default())
            })
    }
}
struct LazyFrameDelegate {
    owner: dom::Node,
    observer: Weak<dom::lazy_load_frame_observer::LazyLoadFrameObserver>,
    domain: Weak<LocalFrameDomain>,
}
impl IntersectionObserverDelegate for LazyFrameDelegate {
    fn Deliver(&self, entries: &[IntersectionObserverEntry], _: &Rc<IntersectionObserver>) {
        let entry = entries.last().expect("source lazy frame observation entry");
        assert_eq!(entry.target.NodeId(), self.owner.Id());
        if let Some(observer) = self.observer.upgrade() {
            if let Err(error) =
                observer.LoadIfNearViewport(self.owner, entry.geometry.IsIntersecting())
            {
                if let Some(domain) = self.domain.upgrade() {
                    *domain.intersection_error.borrow_mut() = Some(error);
                }
            }
        }
    }
}
struct LazyFrameSubscription(Rc<IntersectionObserver>);
impl dom::lazy_load_frame_observer::LazyFrameIntersectionSubscription for LazyFrameSubscription {
    fn Disconnect(&self) {
        self.0.Disconnect();
    }
}
impl LocalFrameDomain {
    pub(super) fn WithLayout<T>(
        &self,
        frame: u64,
        read: impl FnOnce(&layout::LayoutEngine) -> T,
    ) -> Option<T> {
        // The frame's LayoutObjects read their nodes on its document's
        // sequence (LayoutObject::GetNode).
        if frame == self.root {
            let page = self.page.upgrade()?;
            let _document_lease = super::LeaseLayoutDocument(&page.main.document);
            let result = read(&page.main.layout.borrow());
            Some(result)
        } else {
            let frame = self.Frame(frame)?;
            let runtime = frame.runtime.borrow().clone()?;
            let _document_lease = super::LeaseLayoutDocument(&runtime.doc.document);
            let result = read(&runtime.doc.layout.borrow());
            Some(result)
        }
    }
    pub(super) fn EnsureIntersectionTarget(
        self: &Rc<Self>,
        frame: u64,
        document: &Rc<DocumentEngine>,
        doc: &dom::Document,
        owner: dom::Node,
    ) -> Result<Rc<dyn IntersectionObserverTarget>, FrameOwnerLoadError> {
        let index = doc
            .FindNodeById(owner.Id())
            .ok_or(FrameOwnerLoadError::MissingOwner)?;
        if doc.NodeHandle(index) != owner {
            return Err(FrameOwnerLoadError::WrongOwnerDocument);
        }
        self.EnsureIntersectionController(frame, document, doc)?;
        if let Some(target) = doc.IntersectionObserverTarget(index) {
            return Ok(target);
        }
        let target: Rc<dyn IntersectionObserverTarget> = Rc::new(FrameIntersectionTarget {
            document: Rc::downgrade(document),
            domain: Rc::downgrade(self),
            frame,
            owner,
            data: doc.EnsureIntersectionObserverData(index),
        });
        doc.SetIntersectionObserverTarget(index, target.clone());
        Ok(target)
    }
    /// Document::EnsureIntersectionObserverController: the Document's one
    /// controller over the frame's clock, task posting and post-lifecycle
    /// update.
    pub(super) fn EnsureIntersectionController(
        self: &Rc<Self>,
        frame: u64,
        document: &Rc<DocumentEngine>,
        doc: &dom::Document,
    ) -> Result<Rc<IntersectionObserverController>, FrameOwnerLoadError> {
        if let Some(controller) = doc.IntersectionController(doc.RootHandle()) {
            return Ok(controller);
        }
        {
            let page = self
                .page
                .upgrade()
                .ok_or(FrameOwnerLoadError::MissingClient)?;
            let clock = if frame == self.root {
                page.window_performance_timing.clone()
            } else {
                self.Frame(frame)
                    .and_then(|frame| frame.WindowPerformanceTiming())
                    .ok_or(FrameOwnerLoadError::LazyLoadObserver)?
            };
            let environment = Rc::new(FrameIntersectionEnvironment {
                domain: Rc::downgrade(self),
                frame,
                document: Rc::downgrade(document),
                identity: doc.RootHandle().Identity(),
                clock,
                controller: Default::default(),
                needs_occlusion_tracking: Cell::new(false),
            });
            let controller = IntersectionObserverController::Create(environment.clone());
            assert!(environment
                .controller
                .set(Rc::downgrade(&controller))
                .is_ok());
            doc.SetIntersectionController(doc.RootHandle(), controller.clone());
            Ok(controller)
        }
    }
    pub(super) fn ObserveLazyFrame(
        self: &Rc<Self>,
        owner: dom::Node,
        target: Rc<dyn IntersectionObserverTarget>,
        observer: Weak<dom::lazy_load_frame_observer::LazyLoadFrameObserver>,
    ) -> Result<
        Rc<dyn dom::lazy_load_frame_observer::LazyFrameIntersectionSubscription>,
        FrameOwnerLoadError,
    > {
        let controller = target
            .Controller()
            .ok_or(FrameOwnerLoadError::LazyLoadObserver)?;
        let params =
            dom::lazy_load_frame_observer::IntersectionParams(self.effective_connection_type.get());
        let observer = IntersectionObserver::Create(
            controller.Environment(),
            Rc::new(LazyFrameDelegate {
                owner,
                observer,
                domain: Rc::downgrade(self),
            }),
            None,
            params,
        )
        .map_err(|_| FrameOwnerLoadError::LazyLoadObserver)?;
        observer.Observe(target);
        Ok(Rc::new(LazyFrameSubscription(observer)))
    }
    pub(super) fn HasIntersectionTask(&self) -> bool {
        !self.intersection_tasks.borrow().is_empty()
    }
    pub(super) fn RunIntersectionTask(&self) {
        let next = self.intersection_tasks.borrow_mut().pop_front();
        if let Some((document, task)) = next {
            if document
                .upgrade()
                .is_some_and(|d| d.borrow().GetDocument().IsActive())
            {
                task();
            }
        }
    }
    pub(super) fn UpdateIntersections(&self) -> io::Result<()> {
        let mut frames = VecDeque::from([self.root]);
        let mut controllers = Vec::new();
        while let Some(frame) = frames.pop_front() {
            frames.extend(
                self.Children(frame)
                    .iter()
                    .map(|frame| frame.state.Identity()),
            );
            let Some(document) = self.Document(frame) else {
                continue;
            };
            let dom = document.borrow();
            let doc = dom.GetDocument();
            let state = doc.Lifecycle().GetState();
            if state < dom::document_lifecycle::LifecycleState::LayoutClean
                || state >= dom::document_lifecycle::LifecycleState::Stopping
            {
                continue;
            }
            if let Some(controller) = doc.IntersectionController(doc.RootHandle()) {
                controllers.push(controller);
            }
        }
        self.intersection_deadline.set(None);
        for controller in &controllers {
            controller.UpdateIntersectionObserverStatus();
            let mut context =
                ComputeIntersectionsContext::new(controller.Environment().MonotonicTime());
            controller
                .ComputeIntersections(
                    compute_flags::IMPLICIT_ROOT_NEEDS_UPDATE
                        | compute_flags::EXPLICIT_ROOT_NEEDS_UPDATE
                        | compute_flags::REPORT_IMPLICIT_ROOT_BOUNDS
                        | compute_flags::UPDATE_TRACKING,
                    [0.0; 2],
                    &mut context,
                )
                .map_err(|error| {
                    io::Error::other(format!("native intersection geometry required: {error:?}"))
                })?;
        }
        for controller in controllers {
            controller.DeliverNotifications(DeliveryBehavior::PostLifecycle);
        }
        if !self.intersection_tasks.borrow().is_empty() {
            self.intersection_deadline.set(Some(Instant::now()));
        }
        if let Some(error) = self.intersection_error.borrow_mut().take() {
            return Err(io::Error::other(format!(
                "lazy frame navigation required: {error:?}"
            )));
        }
        Ok(())
    }
}

/// The observer targets door of one frame's Window bindings
/// (`webapi::dom_bindings::ObserverTargets`): Element::
/// EnsureIntersectionObserverData / EnsureResizeObserverData's canonical
/// targets over this frame's Document and resident Layout, and Document::
/// EnsureIntersectionObserverController's environment.
pub(super) struct FrameObserverTargets {
    pub(super) domain: Weak<LocalFrameDomain>,
    pub(super) frame: u64,
}
impl FrameObserverTargets {
    /// The frame's live Document and `node`'s arena index there, when the
    /// node is an Element (or, with `document_root`, the Document).
    fn Node(
        &self,
        node: dom::Node,
        document_root: bool,
    ) -> Option<(Rc<LocalFrameDomain>, Rc<DocumentEngine>, usize)> {
        let domain = self.domain.upgrade()?;
        let document = domain.Document(self.frame)?;
        let index = {
            let dom = document.borrow();
            let doc = dom.GetDocument();
            let index = node.Index(doc)?;
            match doc.Node(index).Type() {
                dom::DOMNodeType::kElement => index,
                dom::DOMNodeType::kDocument if document_root && index == doc.Root() => index,
                _ => return None,
            }
        };
        Some((domain, document, index))
    }
}
impl webapi::dom_bindings::ObserverTargets for FrameObserverTargets {
    fn IntersectionTarget(&self, node: dom::Node) -> Option<Rc<dyn IntersectionObserverTarget>> {
        let (domain, document, index) = self.Node(node, true)?;
        let dom = document.borrow();
        let doc = dom.GetDocument();
        let owner = doc.NodeHandle(index);
        domain
            .EnsureIntersectionTarget(self.frame, &document, doc, owner)
            .ok()
    }
    fn IntersectionEnvironment(&self) -> Option<Rc<dyn IntersectionObserverEnvironment>> {
        let domain = self.domain.upgrade()?;
        let document = domain.Document(self.frame)?;
        let dom = document.borrow();
        let doc = dom.GetDocument();
        domain
            .EnsureIntersectionController(self.frame, &document, doc)
            .ok()
            .map(|controller| controller.Environment())
    }
    fn ResizeTarget(&self, element: dom::Element) -> Option<Rc<dyn resize_observer::ResizeObserverTarget>> {
        let (domain, document, index) = self.Node(element.AsNode(), false)?;
        let dom = document.borrow();
        let doc = dom.GetDocument();
        if let Some(target) = doc.ResizeObserverTarget(index) {
            return Some(target);
        }
        let target: Rc<dyn resize_observer::ResizeObserverTarget> = Rc::new(FrameResizeTarget {
            document: Rc::downgrade(&document),
            domain: Rc::downgrade(&domain),
            frame: self.frame,
            owner: doc.NodeHandle(index),
            data: doc.EnsureResizeObserverData(index),
        });
        doc.SetResizeObserverTarget(index, target.clone());
        Some(target)
    }
}

/// An Element's ResizeObserver target (resize_observation.cc): the
/// Element's observation data and its geometry read from the frame's
/// resident LayoutObject (resize_observer_utilities.cc through
/// `LayoutNode::ResizeObserverGeometry`).
struct FrameResizeTarget {
    document: Weak<DocumentEngine>,
    domain: Weak<LocalFrameDomain>,
    frame: u64,
    owner: dom::Node,
    data: Rc<resize_observer::ResizeObserverData>,
}
impl FrameResizeTarget {
    fn Index(&self, doc: &dom::Document) -> Option<usize> {
        doc.FindNodeById(self.owner.Id())
            .filter(|&index| doc.NodeHandle(index) == self.owner)
    }
}
impl resize_observer::ResizeObserverTarget for FrameResizeTarget {
    fn Data(&self) -> Rc<resize_observer::ResizeObserverData> {
        self.data.clone()
    }
    fn Geometry(&self) -> resize_observer::ResizeObserverGeometry {
        let (Some(domain), Some(document)) = (self.domain.upgrade(), self.document.upgrade()) else {
            return Default::default();
        };
        let svg_graphics = {
            let dom = document.borrow();
            let doc = dom.GetDocument();
            match self.Index(doc) {
                Some(index) => doc.Node(index).IsSVGGraphicsElement(),
                None => return Default::default(),
            }
        };
        domain
            .WithLayout(self.frame, |layout| {
                layout
                    .Query().CurrentLayoutNode(self.owner.Id())
                    .map(|node| node.ResizeObserverGeometry(svg_graphics).0)
            })
            .flatten()
            .unwrap_or_default()
    }
    /// ResizeObservation::TargetDepth (resize_observation.cc:113-121).
    fn TargetDepth(&self) -> usize {
        self.document.upgrade().map_or(0, |document| {
            let dom = document.borrow();
            let doc = dom.GetDocument();
            self.Index(doc)
                .map_or(0, |index| doc.ResizeObserverTargetDepth(index))
        })
    }
    fn IsInLockedSubtree(&self) -> bool {
        self.document.upgrade().is_some_and(|document| {
            let dom = document.borrow();
            let doc = dom.GetDocument();
            self.Index(doc)
                .is_some_and(|index| doc.ResizeObserverIsInLockedSubtree(index))
        })
    }
    /// Only consulted by delegates that skip non-atomic inlines
    /// (SkipNonAtomicInlineObservations); script observers do not.
    fn IsNonAtomicInline(&self) -> bool {
        false
    }
    fn IsContextDestroyed(&self) -> bool {
        !self
            .document
            .upgrade()
            .is_some_and(|d| d.borrow().GetDocument().IsActive())
    }
    /// ResizeObserver::observe's ScheduleAnimation: the next lifecycle
    /// gathers the new observation.
    fn ScheduleAnimation(&self) {
        if let Some(domain) = self.domain.upgrade() {
            domain.dirty.set(true);
            if let Some(page) = domain.page.upgrade() {
                page.dirty.set(true);
                page.scroll_only.set(false);
            }
        }
    }
    fn NodeId(&self) -> u64 {
        self.owner.Id()
    }
}
