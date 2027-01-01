//! Native Document/Element bindings for the original IntersectionObserver
//! owners. Geometry is calculated by LayoutNG's resident source translation;
//! delivery stays after released-borrow local-root lifecycle completion.
use super::local_frame::LocalFrame;
use layout::result::{LayoutOutput, NativeIntersectionFrames, NativeIntersectionRoot};
use super::*;
use dom::{frame_owner_loading::FrameOwnerLoadError};
use intersection_observer::*;
use std::{
    cell::OnceCell,
    collections::VecDeque,
    time::{Duration, Instant},
};

struct FrameIntersectionEnvironment {
    domain: Weak<LocalFrame>,
    frame: u64,
    document: Weak<dyn document::engine::IDocumentEngine>,
    identity: u128,
    clock: Rc<webapi::realm_global::WindowPerformanceTiming>,
    controller: OnceCell<Weak<IntersectionObserverController>>,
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
        if let Some(page) = self.domain.upgrade().and_then(|root| root.Page()) {
            page
                .intersection_tasks
                .borrow_mut()
                .push_back((self.document.clone(), task));
            page.intersection_deadline.set(Some(Instant::now()));
        }
    }
    fn ScheduleDelayedIntersection(&self, delay: Duration) {
        if let Some(page) = self.domain.upgrade().and_then(|root| root.Page()) {
            let deadline = Instant::now() + delay;
            page.intersection_deadline.set(Some(
                page
                    .intersection_deadline
                    .get()
                    .map_or(deadline, |old| old.min(deadline)),
            ));
        }
    }
    fn SetNeedsOcclusionTracking(&self) {
        if let Some(frame) = self.domain.upgrade().and_then(|tree| tree.FindFrame(self.frame)) {
            if frame.CurrentDocument().is_some_and(|doc| {
                self.document.ptr_eq(&Rc::downgrade(&doc.document))
            }) {
                frame.needs_occlusion_tracking.set(true);
            }
        }
    }
}
impl LocalFrame {
    pub(super) fn ImplicitIntersectionRoot(&self) -> Option<NativeIntersectionRoot<'_>> {
        (!self.IsLocalRoot()).then_some(NativeIntersectionRoot::ImplicitFrame(self))
    }
}

impl NativeIntersectionFrames for LocalFrame {
    fn VisitAncestors(
        &self,
        visit: &mut dyn FnMut(LayoutOutput<'_>, u64, bool) -> bool,
    ) -> bool {
        let Some(domain) = self.LocalFrameRoot() else {
            return false;
        };
        let mut id = self.state.Identity();
        while id != domain.state.Identity() {
            let Some(frame) = domain.FindSubframe(id) else {
                return false;
            };
            let Some(owner) = frame.state.Owner() else {
                return false;
            };
            id = frame.parent;
            let visited = domain.WithLayout(id, |layout| {
                layout.Query().Output().is_some_and(|output| {
                    visit(output, owner.Id(), id == domain.state.Identity())
                })
            });
            if visited != Some(true) {
                return false;
            }
        }
        true
    }
}

struct FrameIntersectionTarget {
    document: Weak<dyn document::engine::IDocumentEngine>,
    controller: Weak<IntersectionObserverController>,
    domain: Weak<LocalFrame>,
    frame: u64,
    owner: dom::Node,
    data: Rc<ElementIntersectionObserverData>,
}
impl IntersectionObserverTarget for FrameIntersectionTarget {
    fn Data(&self) -> Rc<ElementIntersectionObserverData> {
        self.data.clone()
    }
    fn Controller(&self) -> Option<Rc<IntersectionObserverController>> {
        // IntersectionObserver::observe (intersection_observer.cc:382-384)
        // uses the target Document's controller. Frame owner navigation can
        // register or disconnect an observer while mutating that same DOM.
        self.controller.upgrade()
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
            .is_some_and(|d| self.frame == d.state.Identity() || d.FindSubframe(self.frame).is_some())
    }
    fn OcclusionState(&self) -> OcclusionState {
        OcclusionState::Unknown
    }
    fn ScheduleRequiredUpdate(&self) {
        if let Some(domain) = self.domain.upgrade() {
            // LocalFrameView::ScheduleAnimation through the main frame.
            domain.ScheduleAnimation();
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
            // An observation's geometry over a mechanism this translation
            // does not provide yet (SVG replaced-content transforms,
            // visibility hit tests) yields an uncomputed, non-intersecting
            // entry. Chromium's IntersectionGeometry cannot fail the Page
            // for either script or internal observers.
            Err(required) => {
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
        let Some(frame) = domain.FindFrame(self.frame) else {
            cache.valid = false;
            return Ok(Default::default());
        };
        let root = match root {
            None => {
                flags |= geometry_flags::ROOT_IMPLICIT;
                frame.ImplicitIntersectionRoot()
            }
            Some(root) => {
                if root.DocumentIdentity() != doc.RootHandle().Identity() {
                    return Err(RequiredIntersectionMechanism::CrossFrameGeometry);
                }
                Some(if root.IsDocumentRoot() {
                    NativeIntersectionRoot::Document
                } else {
                    NativeIntersectionRoot::Element(root.NodeId())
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
    domain: Weak<LocalFrame>,
}
impl IntersectionObserverDelegate for LazyFrameDelegate {
    fn Deliver(&self, entries: &[IntersectionObserverEntry], _: &Rc<IntersectionObserver>) {
        let entry = entries.last().expect("source lazy frame observation entry");
        assert_eq!(entry.target.NodeId(), self.owner.Id());
        if let Some(observer) = self.observer.upgrade() {
            if let Err(error) =
                observer.LoadIfNearViewport(self.owner, entry.geometry.IsIntersecting())
            {
                if let Some(page) = self.domain.upgrade().and_then(|root| root.Page()) {
                    *page.intersection_error.borrow_mut() = Some(error);
                }
            }
        }
    }
}
/// DisplayLockDocumentState::ProcessDisplayLockActivationObservation
/// (display_lock_document_state.cc:140-180), the callback of the
/// Document's display-lock IntersectionObserver.
struct DisplayLockActivationDelegate {
    document_engines: WeakDocument,
    /// The observer's Document environment, for the posted
    /// ScheduleAnimation task.
    environment: Rc<dyn IntersectionObserverEnvironment>,
}
impl IntersectionObserverDelegate for DisplayLockActivationDelegate {
    fn Deliver(&self, entries: &[IntersectionObserverEntry], _: &Rc<IntersectionObserver>) {
        let Some(doc) = self.document_engines.upgrade() else {
            return;
        };
        let Some(frame) = doc.CurrentFrame() else { return };
        let mut had_asynchronous_notifications = false;
        for entry in entries {
            let node_id = entry.target.NodeId();
            let intersecting = entry.geometry.IsIntersecting();
            let had_notifications = {
                let owner = doc.document.borrow();
                let document = owner.GetDocument();
                document
                    .FindNodeById(node_id)
                    .and_then(|index| document.DisplayLockHadAnyViewportIntersectionNotifications(index))
            };
            let Some(had_notifications) = had_notifications else {
                continue;
            };
            if had_notifications {
                // Delivered before the next lifecycle (cc:149-158).
                let weak = doc.downgrade();
                frame.EnqueueStartOfLifecycleTask(Box::new(move || {
                    if let Some(doc) = weak.upgrade() {
                        NotifyDisplayLockViewportIntersection(&doc, node_id, intersecting);
                    }
                }));
                had_asynchronous_notifications = true;
            } else if NotifyDisplayLockViewportIntersection(&doc, node_id, intersecting) {
                // The first observation of a context is synchronous
                // (cc:160-164); its lock change reruns the lifecycle.
                frame.post_layout_display_lock_changed.set(true);
            }
        }
        if had_asynchronous_notifications {
            // Processing runs inside the lifecycle: post a task to schedule
            // the next frame (cc:167-178), DisplayLockDocumentState::
            // ScheduleAnimation (cc:182-185).
            let weak = doc.downgrade();
            self.environment.PostTask(Box::new(move || {
                if let Some(frame) = weak.upgrade().and_then(|doc| doc.CurrentFrame()) {
                    frame.ScheduleAnimation();
                }
            }));
        }
    }
}
/// DisplayLockContext::NotifyIsIntersectingViewport /
/// NotifyIsNotIntersectingViewport on `node_id`'s context in `doc`, when
/// its Document is still active and the context still exists
/// (WrapWeakPersistent(context)). Returns whether it dirtied the lifecycle.
#[allow(non_snake_case)]
fn NotifyDisplayLockViewportIntersection(doc: &DocumentEngines, node_id: u64, intersecting: bool) -> bool {
    doc.document.Update(document::DocumentUpdate::DisplayLockIntersection {
        node: node_id,
        intersecting,
    })
}
struct LazyFrameSubscription(Rc<IntersectionObserver>);
impl dom::lazy_load_frame_observer::LazyFrameIntersectionSubscription for LazyFrameSubscription {
    fn Disconnect(&self) {
        self.0.Disconnect();
    }
}
impl LocalFrame {
    pub(super) fn WithLayout<T>(
        &self,
        frame: u64,
        read: impl FnOnce(&dyn layout::lifecycle::ILayoutEngine) -> T,
    ) -> Option<T> {
        // The frame's LayoutObjects read their nodes on its document's
        // sequence (LayoutObject::GetNode).
        let frame = self.EnginesForFrame(frame)?;
        let _document_lease = super::LeaseLayoutDocument(&frame.document);
        let result = read(&*frame.layout.as_ref()?.borrow());
        Some(result)
    }
    pub(super) fn EnsureIntersectionTarget(
        self: &Rc<Self>,
        frame: u64,
        document: &Rc<dyn document::engine::IDocumentEngine>,
        doc: &dom::Document,
        owner: dom::Node,
    ) -> Result<Rc<dyn IntersectionObserverTarget>, FrameOwnerLoadError> {
        let index = doc
            .FindNodeById(owner.Id())
            .ok_or(FrameOwnerLoadError::MissingOwner)?;
        if doc.NodeHandle(index) != owner {
            return Err(FrameOwnerLoadError::WrongOwnerDocument);
        }
        let controller = self.EnsureIntersectionController(frame, document, doc)?;
        if let Some(target) = doc.IntersectionObserverTarget(index) {
            return Ok(target);
        }
        let target: Rc<dyn IntersectionObserverTarget> = Rc::new(FrameIntersectionTarget {
            document: Rc::downgrade(document),
            controller: Rc::downgrade(&controller),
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
        document: &Rc<dyn document::engine::IDocumentEngine>,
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
            let clock = if frame == self.state.Identity() {
                page.MainWindowPerformanceTiming()
            } else {
                self.FindSubframe(frame)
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
            dom::lazy_load_frame_observer::IntersectionParams(self.Page().ok_or(FrameOwnerLoadError::MissingClient)?.effective_connection_type.get());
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
    pub(super) fn RunIntersectionTask(&self) {
        let next = self.Page().and_then(|page| page.intersection_tasks.borrow_mut().pop_front());
        if let Some((document, task)) = next {
            if document
                .upgrade()
                .is_some_and(|d| d.borrow().GetDocument().IsActive())
            {
                task();
            }
        }
    }
    // LocalFrameView::GetIntersectionObservationFlags, local_frame_view.cc:4850-4862.
    // The target's origin controls implicit root bounds and observer margins.
    fn IntersectionObservationFlags(&self, frame: u64, doc: &dom::Document) -> u32 {
        let mut flags = compute_flags::IMPLICIT_ROOT_NEEDS_UPDATE
            | compute_flags::EXPLICIT_ROOT_NEEDS_UPDATE;
        if frame == self.state.Identity() || self.Document(self.state.Identity()).is_some_and(|root| {
            doc.SecurityContext().Origin().CanAccess(
                root.borrow().GetDocument().SecurityContext().Origin(),
            )
        }) {
            flags |= compute_flags::REPORT_IMPLICIT_ROOT_BOUNDS;
        }
        flags
    }

    pub(super) fn UpdateIntersections(&self) -> io::Result<()> {
        let mut frames = VecDeque::from([self.state.Identity()]);
        let mut controllers = Vec::new();
        while let Some(frame) = frames.pop_front() {
            frames.extend(
                self.ChildrenOf(frame)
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
                controllers.push((controller, self.IntersectionObservationFlags(frame, doc)));
            }
        }
        let Some(page) = self.Page() else { return Ok(()) };
        page.intersection_deadline.set(None);
        for (controller, flags) in &controllers {
            controller.UpdateIntersectionObserverStatus();
            let mut context =
                ComputeIntersectionsContext::new(controller.Environment().MonotonicTime());
            controller
                .ComputeIntersections(
                    *flags | compute_flags::UPDATE_TRACKING,
                    [0.0; 2],
                    &mut context,
                )
                .map_err(|error| {
                    io::Error::other(format!("native intersection geometry required: {error:?}"))
                })?;
        }
        for (controller, _) in controllers {
            controller.DeliverNotifications(DeliveryBehavior::PostLifecycle);
        }
        if !page.intersection_tasks.borrow().is_empty() {
            page.intersection_deadline.set(Some(Instant::now()));
        }
        if let Some(error) = page.intersection_error.borrow_mut().take() {
            return Err(io::Error::other(format!(
                "lazy frame navigation required: {error:?}"
            )));
        }
        Ok(())
    }

    /// The local root's non-throttled frames with their current Documents
    /// (ForAllNonThrottledLocalFrameViews), in tree order.
    fn NonThrottledFrameDocuments(self: &Rc<Self>) -> Vec<(Rc<LocalFrame>, DocumentEngines)> {
        self.FramesInTreeOrder()
            .into_iter()
            .filter_map(|frame| {
                let doc = frame.CurrentDocument()?;
                if !frame.IsLocalRoot() && frame.ShouldSkipLifecycle(&doc) {
                    return None;
                }
                Some((frame, doc))
            })
            .collect()
    }

    /// LocalFrameView::UpdateLifecyclePhases(kPaintClean)'s start
    /// (local_frame_view.cc:2374-2396): every non-throttled view's lifecycle
    /// observers get WillStartLifecycleUpdate (the Document's
    /// DisplayLockContexts registered for lifecycle notifications), then
    /// each view runs its start-of-lifecycle tasks.
    pub(super) fn WillStartLifecycleUpdate(self: &Rc<Self>) {
        let frames = self.NonThrottledFrameDocuments();
        for (_, doc) in &frames {
            doc.document.Apply(document::DocumentInput::WillStartLifecycle);
        }
        for (frame, doc) in &frames {
            if !frame.IsCurrentRuntime(doc) {
                continue;
            }
            for task in frame.TakeStartOfLifecycleTasks() {
                task();
            }
        }
    }

    /// LocalFrameView::RunPostLayoutIntersectionObserverSteps
    /// (local_frame_view.cc:1584-1608) over ComputePostLayoutIntersections
    /// (1610-1634): computes the kDeliverDuringPostLayoutSteps observations
    /// of every non-throttled frame, delivers them, and returns whether a
    /// delivery dirtied style or layout so the lifecycle runs again.
    ///
    /// Chromium runs it at kPrePaintClean; Rechrom's PrePaint runs inside
    /// the Paint update, and the native geometry reads the resident layout
    /// (UpdateIntersections reads it at kLayoutClean too), so it runs once
    /// layout is clean, before PrePaint.
    pub(super) fn RunPostLayoutIntersectionObserverSteps(self: &Rc<Self>) -> io::Result<bool> {
        let frames = self
            .NonThrottledFrameDocuments()
            .into_iter()
            .filter(|(_, doc)| {
                let state = doc.document.borrow().GetDocument().Lifecycle().GetState();
                state >= dom::document_lifecycle::LifecycleState::LayoutClean
                    && state < dom::document_lifecycle::LifecycleState::Stopping
            })
            .collect::<Vec<_>>();
        let mut controllers = Vec::new();
        for (frame, doc) in &frames {
            self.ApplyDisplayLockActivationObservations(frame.state.Identity(), doc)?;
            let dom = doc.document.borrow();
            let document = dom.GetDocument();
            if let Some(controller) = document.IntersectionController(document.RootHandle()) {
                let flags = self.IntersectionObservationFlags(frame.state.Identity(), document);
                controllers.push((controller, flags));
            }
        }
        for (controller, flags) in &controllers {
            let mut context =
                ComputeIntersectionsContext::new(controller.Environment().MonotonicTime());
            // GetIntersectionObservationFlags(0) | kPostLayoutDeliveryOnly.
            controller
                .ComputeIntersections(
                    *flags | compute_flags::POST_LAYOUT_ONLY,
                    [0.0; 2],
                    &mut context,
                )
                .map_err(|error| {
                    io::Error::other(format!("native intersection geometry required: {error:?}"))
                })?;
        }
        for (controller, _) in &controllers {
            controller.DeliverNotifications(DeliveryBehavior::PostLayout);
        }
        let mut needs_more_lifecycle_steps = false;
        for (frame, doc) in &frames {
            if frame.IsCurrentRuntime(doc) {
                needs_more_lifecycle_steps |= frame.post_layout_display_lock_changed.replace(false);
            }
        }
        Ok(needs_more_lifecycle_steps)
    }

    /// The DisplayLockDocumentState's Register/Unregister
    /// DisplayLockActivationObservation calls (display_lock_document_state.cc:
    /// 100-108) on its EnsureIntersectionObserver (110-138), for the frame
    /// `frame`'s Document `doc`.
    fn ApplyDisplayLockActivationObservations(
        self: &Rc<Self>,
        frame: u64,
        doc: &DocumentEngines,
    ) -> io::Result<()> {
        let changes = doc.document.TakeDisplayLockObservations();
        if changes.is_empty() {
            return Ok(());
        }
        let observer = self.EnsureDisplayLockActivationObserver(frame, doc)?;
        for (node_id, observe) in changes {
            let target = {
                let dom = doc.document.borrow();
                let document = dom.GetDocument();
                let Some(index) = document.FindNodeById(node_id) else {
                    continue;
                };
                if observe {
                    if !document.IsConnectedToDocument(index) {
                        continue;
                    }
                    let owner = document.NodeHandle(index);
                    Some(
                        self.EnsureIntersectionTarget(frame, &doc.document, document, owner)
                            .map_err(|error| {
                                io::Error::other(format!(
                                    "display-lock activation observation: {error:?}"
                                ))
                            })?,
                    )
                } else {
                    document.IntersectionObserverTarget(index)
                }
            };
            let Some(target) = target else {
                continue;
            };
            if observe {
                observer.Observe(target);
            } else {
                observer.Unobserve(&*target);
            }
        }
        Ok(())
    }

    /// DisplayLockDocumentState::EnsureIntersectionObserver
    /// (display_lock_document_state.cc:110-138): 150% viewport margin applied
    /// to the target, the minimum threshold, post-layout delivery and the
    /// overflow clip edge (paint containment).
    fn EnsureDisplayLockActivationObserver(
        self: &Rc<Self>,
        frame: u64,
        doc: &DocumentEngines,
    ) -> io::Result<Rc<IntersectionObserver>> {
        if let Some(observer) = doc.document.borrow().GetDocument().DisplayLockActivationObserver() {
            return Ok(observer);
        }
        let controller = {
            let dom = doc.document.borrow();
            self.EnsureIntersectionController(frame, &doc.document, dom.GetDocument())
        }
        .map_err(|error| io::Error::other(format!("display-lock intersection controller: {error:?}")))?;
        let environment = controller.Environment();
        // display_lock_document_state.h:190 kViewportMarginPercentage.
        const VIEWPORT_MARGIN_PERCENTAGE: f64 = 150.0;
        let observer = IntersectionObserver::Create(
            environment.clone(),
            Rc::new(DisplayLockActivationDelegate {
                document_engines: doc.downgrade(),
                environment,
            }),
            None,
            IntersectionObserverParams {
                margin: vec![foundation::Length::Percent(VIEWPORT_MARGIN_PERCENTAGE)],
                margin_target: MarginTarget::Target,
                thresholds: vec![MINIMUM_THRESHOLD],
                behavior: DeliveryBehavior::PostLayout,
                use_overflow_clip_edge: true,
                ..Default::default()
            },
        )
        .map_err(|error| io::Error::other(format!("display-lock intersection observer: {error:?}")))?;
        doc.document
            .borrow()
            .GetDocument()
            .SetDisplayLockActivationObserver(observer.clone());
        Ok(observer)
    }
}

/// The observer targets door of one frame's Window bindings
/// (`webapi::dom_bindings::ObserverTargets`): Element::
/// EnsureIntersectionObserverData / EnsureResizeObserverData's canonical
/// targets over this frame's Document and resident Layout, and Document::
/// EnsureIntersectionObserverController's environment.
pub(super) struct FrameObserverTargets {
    pub(super) domain: Weak<LocalFrame>,
    pub(super) frame: u64,
}
impl FrameObserverTargets {
    /// The frame's live Document and `node`'s arena index there, when the
    /// node is an Element (or, with `document_root`, the Document).
    fn Node(
        &self,
        node: dom::Node,
        document_root: bool,
    ) -> Option<(Rc<LocalFrame>, Rc<dyn document::engine::IDocumentEngine>, usize)> {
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
    document: Weak<dyn document::engine::IDocumentEngine>,
    domain: Weak<LocalFrame>,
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
            // LocalFrameView::ScheduleAnimation through the main frame.
            domain.ScheduleAnimation();
        }
    }
    fn NodeId(&self) -> u64 {
        self.owner.Id()
    }
}
